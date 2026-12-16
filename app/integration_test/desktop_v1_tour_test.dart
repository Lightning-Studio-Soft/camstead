import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/local_ai/local_ai_paths.dart';
import 'package:camstead/features/onboarding/presentation/widgets/alerts_sheet.dart';
import 'package:camstead/features/onboarding/presentation/widgets/os_prompts.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// The v1 features on a computer that is the hub (v1 final QA,
/// docs/qa/2026-12-05-v1-final/mac), each with a picture (SHOT_DIR):
/// macOS' Local Network explained before the system asks, and the "Local
/// network is off" sheet with its System Settings link; the setup guide's
/// three steps; Add camera's Popular list and "Get it ready" sheets; the
/// status line, the alerts sheet and its test alert; Home and Away as two
/// cards; live view's tiles and Controls; "AI on this hub" turned on, its
/// detection on the camera's stream (CAMERA_HOST, the fake ONVIF camera
/// playing CC0 photos), events as sentences and History search; the hub's
/// motion zone, sound alerts; Plans without a Cloud AI tab while the
/// cloud's AI is off. MEMORY_SECRETS and CLEAN_UP as in
/// desktop_journey_test.dart.
///
/// Every step runs even when an earlier one failed; each prints
/// `CAMSTEAD_RESULT <step>: ok|FAIL …` and the test fails at the end if any
/// did. No real camera, no real home.
const cameraHost = String.fromEnvironment('CAMERA_HOST');
const cleanUp = bool.fromEnvironment('CLEAN_UP');
const memorySecrets = bool.fromEnvironment('MEMORY_SECRETS');

/// How long the hub may take to download a model and see something.
const aiWait = Duration(minutes: 6);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'the v1 features on a computer that is the hub',
    timeout: const Timeout(Duration(minutes: 40)),
    (tester) async {
      expect(cameraHost, isNotEmpty, reason: 'pass CAMERA_HOST');
      await launchApp(
        tester,
        secrets: memorySecrets ? MemorySecretStore() : null,
        hubKeyVault: memorySecrets ? MemoryHubKeyVault() : null,
      );
      final phone = GetIt.I<PhoneHub>();
      final sessions = GetIt.I<HubSessions>();
      final router = GetIt.I<GoRouter>();
      final failed = <String>[];
      void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
      Future<void> step(String name, Future<void> Function() body) async {
        try {
          await body();
          result('$name: ok');
        } on Object catch (e) {
          failed.add(name);
          result('$name: FAIL $e'.split('\n').take(6).join(' | '));
          await shot(tester, 'fail_${name.replaceAll(' ', '_')}');
        }
      }

      Future<void> closeSheet(Finder inside) async {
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
      // macOS explains Local Network once per computer: show it again.
      await GetIt.I<LocalPrefs>().setBool(kLocalNetworkExplained, value: false);
      final caps = PlatformCaps.current;

      await step('local network explained, then the hub', () async {
        router.go(AppRoutes.welcome);
        await waitFor(tester, find.byKey(const Key('welcome.start')));
        await shot(tester, '01_welcome');
        final explained = await startThisComputer(
          tester,
          shotName: '02_local_network_explained',
        );
        result('the sheet before the system asks: $explained');
        if (caps.isMacOS) expect(explained, isTrue);
        await waitUntil(
          tester,
          'this computer is the hub',
          () => phone.home && sessions.activeHub?.id == phone.hubId,
          timeout: const Duration(seconds: 60),
        );
        await finishAwaySetup(tester);
      });

      await step('empty home: guide and local network off', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 8));
        await shot(tester, '03_empty_home');
        final guide = find.byKey(const Key('guide.card'));
        result(
          'guide: ${guide.evaluate().isNotEmpty}, steps '
          '${find.byWidgetPredicate((w) => w.key is ValueKey<String> && (w.key! as ValueKey<String>).value.startsWith('guide.step.')).evaluate().length}',
        );
        final help = find.byKey(const Key('cameras.localNetwork'));
        result('"Mac blocking it?" shown: ${help.evaluate().isNotEmpty}');
        if (help.evaluate().isNotEmpty) {
          await tapOn(tester, help);
        } else {
          unawaited(
            showLocalNetworkOff(
              tester.element(find.byKey(const Key('cameras.list')).first),
            ),
          );
        }
        await waitFor(tester, find.byKey(const Key('localNetwork.off')));
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(tester, '04_local_network_off');
        final opened = <Uri>[];
        final real = Links.externalOpener;
        Links.externalOpener = (uri) async {
          opened.add(uri);
          return true;
        };
        try {
          await tapOn(tester, find.byKey(const Key('localNetwork.open')));
        } finally {
          Links.externalOpener = real;
        }
        result('Open Settings opens ${opened.join(' ')}');
        expect(opened, [LocalNetworkOffSheet.settingsPage]);
        await closeSheet(find.byKey(const Key('localNetwork.off')));
      });

      await step('add camera: popular and get it ready', () async {
        unawaited(router.push(AppRoutes.addCamera));
        await waitFor(tester, find.byKey(const Key('add.address')));
        await pumpFor(tester, const Duration(seconds: 2));
        final other = find.byKey(const Key('add.other'));
        if (find.byKey(const Key('add.brandsPopular')).evaluate().isEmpty &&
            other.evaluate().isNotEmpty) {
          await tapOn(tester, other);
        }
        await waitFor(tester, find.byKey(const Key('add.brandsPopular')));
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(tester, '05_add_popular');
        var n = 6;
        for (final brand in ['tp-link-tapo', 'eufy', 'wyze']) {
          final row = find.byKey(Key('add.brand.$brand'));
          if (row.evaluate().isEmpty) {
            result('no $brand row');
            continue;
          }
          await tapOn(tester, row);
          await waitFor(tester, find.byKey(const Key('add.ready.brand')));
          await pumpFor(tester, const Duration(seconds: 1));
          await shot(
            tester,
            '${(n++).toString().padLeft(2, '0')}_ready_$brand',
          );
          await closeSheet(find.byKey(const Key('add.ready.brand')));
        }
      });

      String? cameraId;
      await step('camera added (ONVIF, the CC0 scene)', () async {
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
        router.go(AppRoutes.cameras);
        await waitFor(tester, find.byKey(Key('camera.$cameraId')));
        await pumpFor(tester, const Duration(seconds: 5));
        await shot(tester, '09_home_status_guide');
        result(
          'status line ${find.byKey(const Key('cameras.status')).evaluate().isNotEmpty}, '
          'Home/Away cards ${find.byKey(const Key('mode.home')).evaluate().isNotEmpty}/'
          '${find.byKey(const Key('mode.away')).evaluate().isNotEmpty}',
        );
      });

      await step('alerts sheet and test alert', () async {
        final turnOn = find.byKey(const Key('cameras.status.turnOn'));
        if (turnOn.evaluate().isNotEmpty) {
          await tapOn(tester, turnOn);
        } else {
          router.go(AppRoutes.settings);
          await pumpFor(tester, const Duration(seconds: 1));
          await tapOn(tester, find.byKey(const Key('settings.alerts')));
          await pumpFor(tester, const Duration(seconds: 2));
          await shot(tester, '10_notifications');
          result('no Turn on in the status line: Settings → Alerts');
          return;
        }
        await waitFor(tester, find.byKey(const Key('alerts.sheet')));
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(tester, '10_alerts_sheet');
        final access = await GetIt.I<AlertPermission>().status();
        result('this Mac lets the app alert: ${access.name}');
        final sendTest = find.byKey(const Key('alerts.sendTest'));
        final on = find.byKey(const Key('alerts.turnOn'));
        if (sendTest.evaluate().isEmpty && on.evaluate().isNotEmpty) {
          // Turn on asks macOS (a prompt on the console when never asked).
          await tapOn(tester, on);
          for (var i = 0; i < 150 && sendTest.evaluate().isEmpty; i++) {
            await pumpFor(tester, const Duration(milliseconds: 100));
          }
          await shot(tester, '11_alerts_after_turn_on');
        }
        final stage = find
            .byWidgetPredicate(
              (w) =>
                  w.key is ValueKey<String> &&
                  (w.key! as ValueKey<String>).value.startsWith('alerts.') &&
                  ![
                    'alerts.sheet',
                    'alerts.close',
                    'alerts.turnOn',
                    'alerts.openSettings',
                    'alerts.sendTest',
                  ].contains((w.key! as ValueKey<String>).value),
            )
            .evaluate()
            .map((e) => (e.widget.key! as ValueKey<String>).value)
            .toSet();
        result('alerts sheet stage: ${stage.join(' ')}');
        await closeSheet(find.byKey(const Key('alerts.sheet')));
        final r = await sessions.require.sendTestAlert();
        result('test alert from the hub: ${r.valueOrNull ?? r.failureOrNull}');
        // Allowed (macOS refuses an app started over SSH): the sheet's
        // last stage and its Send test, with this Mac's answer stood in.
        if (access != AlertAccess.on) {
          GetIt.I.unregister<AlertPermission>();
          GetIt.I.registerSingleton<AlertPermission>(_Allowed());
        }
        unawaited(
          showAlertsSheet(
            tester.element(find.byKey(const Key('cameras.list')).first),
            hub: sessions.require,
          ),
        );
        await waitFor(tester, find.byKey(const Key('alerts.on')));
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(tester, '12_alerts_on');
        // A computer has no Send test (alerts_sheet.dart): its alerts go to
        // the phones, whose step is "Alerts on your phone".
        result('Send test on this computer: ${sendTest.evaluate().isNotEmpty}');
        await closeSheet(find.byKey(const Key('alerts.sheet')));
      });

      await step('home and away cards', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 2));
        await tapOn(tester, find.byKey(const Key('mode.home')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '13_home');
        await tapOn(tester, find.byKey(const Key('mode.away')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '14_away');
        final mode = (await sessions.require.mode()).valueOrNull;
        result('mode now ${mode?.mode.name}');
      });

      await step('AI on this hub', () async {
        unawaited(router.push(LocalAiPaths.settings));
        await waitFor(tester, find.byKey(const Key('localAi.list')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '15_ai_on_this_hub');
        for (final task in [
          AiTaskName.detection,
          AiTaskName.search,
          AiTaskName.captions,
        ]) {
          final row = find.byKey(Key('localAi.$task'));
          if (row.evaluate().isEmpty) {
            result('no $task switch');
            continue;
          }
          await tapOn(tester, row);
          await pumpFor(tester, const Duration(seconds: 1));
        }
        final end = DateTime.now().add(aiWait);
        AiStatus? status;
        while (DateTime.now().isBefore(end)) {
          status = (await sessions.require.ai()).valueOrNull;
          final tasks = status?.tasks ?? const [];
          if (tasks.isNotEmpty &&
              tasks.every(
                (t) =>
                    !t.allowed ||
                    !t.on ||
                    t.state == AiModelState.ready ||
                    t.state == AiModelState.failed,
              )) {
            break;
          }
          await pumpFor(tester, const Duration(seconds: 5));
        }
        result(
          'tasks: ${status?.tasks.map((t) => '${t.task} on ${t.on} ${t.state} ${t.error ?? ""}').join(', ')}',
        );
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '16_ai_on');
        expect(
          status?.task(AiTaskName.detection)?.state,
          AiModelState.ready,
          reason: 'detection ready',
        );
      });

      await step('detection on the stream', () async {
        final end = DateTime.now().add(const Duration(minutes: 3));
        var seen = <String>{};
        while (DateTime.now().isBefore(end)) {
          final events =
              (await sessions.require.events(cameraId: cameraId))
                  .valueOrNull
                  ?.events ??
              const <HubEvent>[];
          seen = {
            for (final e in events)
              if (e.ai case final ai?) ...ai.labels,
          };
          if (seen.length >= 2) break;
          await pumpFor(tester, const Duration(seconds: 5));
        }
        result('labels from the hub AI: ${seen.join(', ')}');
        expect(seen, isNotEmpty);
      });

      await step('live tiles and controls', () async {
        router.go(AppRoutes.cameras);
        await tapOn(tester, find.byKey(Key('camera.$cameraId')));
        await waitFor(
          tester,
          find.text('Live · Standard'),
          timeout: const Duration(seconds: 30),
        );
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '17_live_tiles');
        final controls = find.byKey(const Key('live.tile.controls'));
        result(
          'tiles ${find.byKey(const Key('live.tiles')).evaluate().isNotEmpty}, '
          'Controls tile ${controls.evaluate().isNotEmpty}, side column '
          '${find.byKey(const Key('live.controlsColumn')).evaluate().isNotEmpty}',
        );
        if (controls.evaluate().isNotEmpty) {
          await tapOn(tester, controls);
          await pumpFor(tester, const Duration(seconds: 2));
          await shot(tester, '18_controls');
          result(
            'Controls open the joystick in place: '
            '${find.byKey(const Key('live.joystick')).evaluate().isNotEmpty}',
          );
        }
        final detection = find.byKey(const Key('live.tile.detection'));
        if (detection.evaluate().isNotEmpty) {
          await tapOn(tester, detection);
          await pumpFor(tester, const Duration(seconds: 2));
          await shot(tester, '19_detection_from_tile');
        }
      });

      await step('events as sentences and search', () async {
        router.go(AppRoutes.history);
        await pumpFor(tester, const Duration(seconds: 4));
        await shot(tester, '20_history_sentences');
        final search = find.byKey(const Key('history.search'));
        await tapOn(tester, search);
        await tester.enterText(search, 'a dog on a beach');
        await tester.testTextInput.receiveAction(TextInputAction.search);
        await waitFor(
          tester,
          find.byWidgetPredicate(
            (w) =>
                w.key == const Key('history.search.results') ||
                w.key == const Key('history.search.none') ||
                w.key == const Key('history.search.failed'),
          ),
          timeout: const Duration(seconds: 30),
        );
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '21_history_search');
        result(
          'search: results ${find.byKey(const Key('history.search.results')).evaluate().isNotEmpty}, '
          'none ${find.byKey(const Key('history.search.none')).evaluate().isNotEmpty}',
        );
        final r = await sessions.require.searchEvents('a dog on a beach');
        result(
          'search API: ${r.valueOrNull?.results.take(3).map((h) => '${h.event.kind} ${h.score.toStringAsFixed(2)} ${h.event.ai?.caption}').join('; ')}',
        );
        await tapOn(tester, find.byKey(const Key('history.search.clear')));
      });

      await step('motion zone and sound alerts', () async {
        // The hub's own motion detection (ADR 0112): on, then its zone.
        unawaited(router.push(DetectionPaths.hubMotion(cameraId!)));
        await tapOn(tester, find.byKey(const Key('detection.motion.enabled')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '22_hub_motion_on');
        await tapOn(tester, find.byKey(const Key('detection.motion.zone')));
        await waitFor(tester, find.byKey(const Key('zone.canvas')));
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '22b_motion_zone');
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        unawaited(router.push('/camera/$cameraId/sound-alerts'));
        await pumpFor(tester, const Duration(seconds: 4));
        await shot(tester, '23_sound_alerts');
        result(
          'sound alerts: list ${find.byKey(const Key('soundAlerts.list')).evaluate().isNotEmpty}, '
          'loud ${find.byKey(const Key('soundAlerts.loud')).evaluate().isNotEmpty}',
        );
      });

      await step('plans: no Cloud AI tab', () async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        unawaited(router.push(AppRoutes.plus));
        await pumpFor(tester, const Duration(seconds: 5));
        await shot(tester, '24_plans');
        final ai = find.byKey(const Key('plans.tab.ai'));
        result('Cloud AI tab shown: ${ai.evaluate().isNotEmpty}');
        expect(ai, findsNothing);
      });

      if (cleanUp) {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        if (cameraId case final id?) await sessions.require.removeCamera(id);
        if (phone.hubId case final id?) {
          if (sessions.hubs.any((h) => h.id == id)) await sessions.forget(id);
        }
        await phone.erase();
        result('clean up: hub erased');
      }
      result('failed steps: ${failed.isEmpty ? 'none' : failed.join(', ')}');
      expect(failed, isEmpty);
    },
  );
}

/// This Mac's "Allow notifications" answered yes.
class _Allowed implements AlertPermission {
  @override
  Future<AlertAccess> status() async => AlertAccess.on;
  @override
  Future<AlertAccess> request() async => AlertAccess.on;
  @override
  Future<void> openSettings() async {}
}
