import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/local_ai/local_ai_paths.dart';
import 'package:camstead/features/onboarding/presentation/widgets/alerts_sheet.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'desktop_hub_smoke_test.dart' show NoFirewallShell;
import 'support.dart';

/// The v1 features in the Windows app's own window (v1 final QA,
/// docs/qa/2026-12-05-v1-final/windows), a picture at each (walk.ps1 saves
/// the window). This computer becomes the hub, after the firewall sheet
/// (NO_FIREWALL: Continue asks Windows for nothing); then the empty home
/// with the setup guide and the status line, the alerts sheet and its test
/// alert, Home and Away as two cards, "AI on this hub" and Plans. Then demo
/// mode for what needs cameras: live view's tiles, events as sentences,
/// Add camera's Popular list and "Get it ready", a motion zone and sound
/// alerts. CAMERA_HOST: a camera for the guide. Every step runs even
/// when an earlier one failed; each prints
/// `CAMSTEAD_RESULT <step>: ok|FAIL …`. CLEAN_UP erases the hub at the end.
const cleanUp = bool.fromEnvironment('CLEAN_UP');

/// The fake ONVIF camera on loopback (walk.ps1 -FakeCamera), so the hub
/// has a camera: the guide and the status line show once there is one.
const cameraHost = String.fromEnvironment('CAMERA_HOST');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'the v1 features in the Windows window',
    timeout: const Timeout(Duration(minutes: 15)),
    (tester) async {
      await launchApp(
        tester,
        desktopShell: NoFirewallShell(ChannelDesktopShell()),
      );
      final phone = GetIt.I<PhoneHub>();
      final sessions = GetIt.I<HubSessions>();
      final router = GetIt.I<GoRouter>();
      final failed = <String>[];
      void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
      bool shown(String key) => find.byKey(Key(key)).evaluate().isNotEmpty;
      Future<void> step(String name, Future<void> Function() body) async {
        try {
          await body();
          result('$name: ok');
        } on Object catch (e) {
          failed.add(name);
          result('$name: FAIL $e'.split('\n').take(6).join(' | '));
          // A file name: letters, digits and _ only (Windows refuses :).
          await shot(
            tester,
            'fail_${name.replaceAll(RegExp('[^A-Za-z0-9]+'), '_')}',
          );
        }
      }

      Future<void> closeSheet(String key) async {
        final inside = find.byKey(Key(key));
        if (inside.evaluate().isEmpty) return;
        Navigator.of(tester.element(inside.first)).pop();
        await pumpFor(tester, const Duration(milliseconds: 800));
      }

      if (sessions.isDemo) await sessions.leaveDemo();
      if (phone.hubId case final id?) {
        if (sessions.hubs.any((h) => h.id == id)) await sessions.forget(id);
        await phone.erase();
        result('erased the hub an earlier run left');
      }
      // The sheet shows until the rules were allowed once.
      await GetIt.I<LocalPrefs>().setBool(
        LocalPrefs.kHubFirewall,
        value: false,
      );

      await step('firewall explained, then the hub', () async {
        router.go(AppRoutes.welcome);
        await waitFor(tester, find.byKey(const Key('welcome.start')));
        await shot(tester, '01_welcome');
        await tester.tap(find.byKey(const Key('welcome.start')));
        await waitFor(tester, find.byKey(const Key('osPrompt.firewall')));
        result(
          'firewall sheet: Camstead named '
          '${find.text('Windows asks to allow Camstead').evaluate().isNotEmpty}, '
          'Private note ${shown('osPrompt.private')}',
        );
        await shot(tester, '02_firewall_explained');
        await tester.tap(find.byKey(const Key('osPrompt.continue')));
        await waitUntil(
          tester,
          'this computer is the hub',
          () => phone.home && sessions.activeHub?.id == phone.hubId,
          timeout: const Duration(seconds: 60),
        );
        await finishAwaySetup(tester);
      });

      String? cameraId;
      await step('a camera on the hub', () async {
        expect(cameraHost, isNotEmpty, reason: 'pass CAMERA_HOST');
        final added = await sessions.require.addCamera(
          const AddCameraRequest(
            brand: 'onvif',
            host: cameraHost,
            username: 'camstead',
            password: 'fake-camera-pw',
          ),
        );
        final camera = added.valueOrNull;
        result('added: ${camera?.name} ${camera?.status.name}');
        expect(camera, isNotNull);
        cameraId = camera!.id;
      });

      await step('home with a camera, guide and status line', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '03_home_guide_status');
        result(
          'guide ${shown('guide.card')}, status line ${shown('cameras.status')}, '
          'Home/Away cards ${shown('mode.home')}/${shown('mode.away')}',
        );
        expect(find.byKey(const Key('guide.card')), findsOneWidget);
      });

      await step('alerts sheet and test alert', () async {
        final turnOn = find.byKey(const Key('cameras.status.turnOn'));
        if (turnOn.evaluate().isNotEmpty) {
          await tapOn(tester, turnOn);
        } else {
          final row = find.byWidgetPredicate(
            (w) =>
                w.key is ValueKey<String> &&
                (w.key! as ValueKey<String>).value.startsWith('guide.step.'),
          );
          result(
            'no Turn on in the status line; guide steps: '
            '${row.evaluate().map((e) => (e.widget.key! as ValueKey<String>).value).join(' ')}',
          );
          // A computer's guide pairs a phone instead; its own alerts are in
          // Settings → Alerts.
          router.go(AppRoutes.settings);
          await pumpFor(tester, const Duration(seconds: 1));
          await tapOn(tester, find.byKey(const Key('settings.alerts')));
          await waitFor(tester, find.byKey(const Key('alerts.list')));
          await shot(tester, '04a_notifications');
          final phoneRow = find.byKey(const Key('alerts.phone'));
          if (phoneRow.evaluate().isNotEmpty) {
            await tapOn(tester, phoneRow);
          } else {
            // Windows asks no permission for alerts (AlertAccess.notNeeded):
            // no row, no Turn on. The sheet itself, as a phone opens it.
            result('no alerts row: nothing to allow on this computer');
            unawaited(
              showAlertsSheet(
                tester.element(find.byKey(const Key('alerts.list'))),
                hub: sessions.require,
              ),
            );
          }
        }
        await waitFor(tester, find.byKey(const Key('alerts.sheet')));
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(tester, '04_alerts_sheet');
        final sendTest = find.byKey(const Key('alerts.sendTest'));
        final on = find.byKey(const Key('alerts.turnOn'));
        if (sendTest.evaluate().isEmpty && on.evaluate().isNotEmpty) {
          await tapOn(tester, on);
          for (var i = 0; i < 100 && sendTest.evaluate().isEmpty; i++) {
            await pumpFor(tester, const Duration(milliseconds: 100));
          }
          await shot(tester, '05_alerts_turned_on');
        }
        result(
          'alerts: Send test ${sendTest.evaluate().isNotEmpty}, '
          'Turn on ${on.evaluate().isNotEmpty}',
        );
        if (sendTest.evaluate().isNotEmpty) {
          await tapOn(tester, sendTest);
          await pumpFor(tester, const Duration(seconds: 3));
          await shot(tester, '06_test_alert');
        }
        await closeSheet('alerts.sheet');
      });

      await step('home and away cards', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 2));
        await tapOn(tester, find.byKey(const Key('mode.away')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '07_away');
        await tapOn(tester, find.byKey(const Key('mode.home')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '08_home');
        final mode = (await sessions.require.mode()).valueOrNull;
        result('mode now ${mode?.mode.name}');
      });

      await step('AI on this hub', () async {
        unawaited(router.push(LocalAiPaths.settings));
        await waitFor(tester, find.byKey(const Key('localAi.list')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '09_ai_on_this_hub');
      });

      await step('plans', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        unawaited(router.push(AppRoutes.plus));
        await pumpFor(tester, const Duration(seconds: 5));
        await shot(tester, '10_plans');
        result('plans: Cloud AI tab ${shown('plans.tab.ai')}');
      });

      // Demo mode for what needs cameras and events.
      await step('demo: camera tiles', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        await enterDemo(tester);
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '11_demo_cameras');
        await tapOn(
          tester,
          find.byKey(const Key('camera.${DemoHub.livingId}')),
        );
        await pumpFor(tester, const Duration(seconds: 4));
        await shot(tester, '12_demo_live_tiles');
        result('live tiles ${shown('live.tiles')}');
      });

      await step('demo: events as sentences', () async {
        router.go(AppRoutes.history);
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '13_demo_history_sentences');
      });

      await step('demo: popular and get it ready', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        unawaited(router.push(AppRoutes.addCamera));
        await pumpFor(tester, const Duration(seconds: 3));
        final other = find.byKey(const Key('add.other'));
        if (!shown('add.brandsPopular') && other.evaluate().isNotEmpty) {
          await tapOn(tester, other);
        }
        await waitFor(tester, find.byKey(const Key('add.brandsPopular')));
        await shot(tester, '14_add_popular');
        final row = find.byWidgetPredicate(
          (w) =>
              w.key is ValueKey<String> &&
              (w.key! as ValueKey<String>).value.startsWith('add.brand.'),
        );
        await tapOn(tester, row.first);
        await waitFor(tester, find.byKey(const Key('add.ready.brand')));
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(tester, '15_get_it_ready');
        await closeSheet('add.ready.brand');
      });

      await step('demo: motion zone', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        unawaited(router.push(DetectionPaths.hubMotion(DemoHub.livingId)));
        await waitFor(tester, find.byKey(const Key('detection.list')));
        await pumpFor(tester, const Duration(seconds: 1));
        // Off at first in the demo: on, then its zone.
        final zone = find.byKey(const Key('detection.motion.zone'));
        if (zone.evaluate().isEmpty) {
          await tapOn(
            tester,
            find.byKey(const Key('detection.motion.enabled')),
          );
          await pumpFor(tester, const Duration(seconds: 2));
        }
        await shot(tester, '16_demo_motion');
        await tapOn(tester, zone);
        await waitFor(tester, find.byKey(const Key('zone.canvas')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '16b_demo_motion_zone');
      });

      await step('demo: sound alerts', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        unawaited(router.push('/camera/${DemoHub.livingId}/sound-alerts'));
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '17_demo_sound_alerts');
        result('sound alerts list ${shown('soundAlerts.list')}');
      });

      if (cleanUp) {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        if (sessions.isDemo) await sessions.leaveDemo();
        if (cameraId case final id?) await sessions.require.removeCamera(id);
        await phone.setHome(home: false);
        if (phone.hubId case final id?) {
          if (sessions.hubs.any((h) => h.id == id)) await sessions.forget(id);
        }
        await phone.erase();
        final after = await GetIt.I<DesktopShell>().openAtLogin();
        result('clean up: hub erased, login item ${after.name}');
      }
      result('failed steps: ${failed.isEmpty ? 'none' : failed.join(', ')}');
      expect(failed, isEmpty);
    },
  );
}
