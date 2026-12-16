import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// A user's journeys through the desktop app as the hub (ADR 0109), by
/// tapping, on a computer with no hub (v1 QA, docs/qa/2026-12-04-v1/linux):
/// This computer, Add camera by its address (the fake ONVIF camera,
/// CAMERA_HOST, a test pattern), live Standard and HD, the joystick and a
/// preset, the camera's recordings, History's events and a clip, Away and
/// Home, Settings in three themes, an invite link, Notifications. With
/// REMOVE=true it ends by removing the camera (the run after a restart:
/// RESTARTED=true checks the camera and the hub came back first).
///
/// Every step runs even when an earlier one failed; each prints
/// `CAMSTEAD_RESULT <step>: ok|FAIL …` and the test fails at the end if any
/// did. No real camera, no real home.
const cameraHost = String.fromEnvironment('CAMERA_HOST');
const camera = String.fromEnvironment('CAMERA', defaultValue: 'QA pattern');
const restarted = bool.fromEnvironment('RESTARTED');
const remove = bool.fromEnvironment('REMOVE');

/// MEMORY_SECRETS: secrets in memory (a Mac's login Keychain is locked over
/// SSH). CLEAN_UP: Use as hub off and the hub erased at the end (with
/// REMOVE), so no login item stays behind.
const memorySecrets = bool.fromEnvironment('MEMORY_SECRETS');
const cleanUp = bool.fromEnvironment('CLEAN_UP');

/// The camera's name: CAMERA, or after a restart the one camera the hub
/// kept (desktop_journey_test.dart adds it unnamed).
String cameraName = camera;

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'the desktop app as the hub, as a user walks it',
    timeout: const Timeout(Duration(minutes: 25)),
    (tester) async {
      final failed = <String>[];
      Future<void> step(String name, Future<void> Function() body) async {
        final started = DateTime.now();
        try {
          await body();
          debugPrint(
            'CAMSTEAD_RESULT $name: ok '
            '(${DateTime.now().difference(started).inMilliseconds} ms)',
          );
        } on Object catch (e) {
          failed.add(name);
          final why = '$e'.split('\n').first;
          debugPrint('CAMSTEAD_RESULT $name: FAIL $why');
          await shot(tester, 'fail_${name.replaceAll(' ', '_')}');
        }
      }

      await launchApp(
        tester,
        secrets: memorySecrets ? MemorySecretStore() : null,
        hubKeyVault: memorySecrets ? MemoryHubKeyVault() : null,
      );
      final sessions = GetIt.I<HubSessions>();
      final phone = GetIt.I<PhoneHub>();
      final router = GetIt.I<GoRouter>();

      if (!restarted) {
        await step('welcome', () async {
          await waitFor(tester, find.byKey(const Key('welcome.start')));
          await shot(tester, '01_welcome');
        });

        await step('this computer becomes the hub', () async {
          debugPrint(
            'CAMSTEAD_RESULT explained first: ${await startThisComputer(tester)}',
          );
          await waitUntil(
            tester,
            'this computer is the hub',
            () => phone.home && sessions.activeHub?.id == phone.hubId,
            timeout: const Duration(seconds: 60),
          );
          await finishAwaySetup(tester);
          await pumpFor(tester, const Duration(seconds: 2));
          await shot(tester, '02_home_empty');
        });

        await step('add camera by address', () async {
          expect(cameraHost, isNotEmpty);
          // A first run opens Add camera itself (welcome_screen.dart).
          final empty = find.byKey(const Key('cameras.emptyAdd'));
          if (find.byKey(const Key('add.address')).evaluate().isNotEmpty) {
            // Already there.
          } else if (empty.evaluate().isNotEmpty) {
            await tapOn(tester, empty);
          } else {
            await tapOn(tester, find.byKey(const Key('cameras.add')));
          }
          await waitFor(tester, find.byKey(const Key('add.address')));
          await shot(tester, '03_add_camera');
          await tester.enterText(
            find.byKey(const Key('add.address')),
            cameraHost,
          );
          await tapOn(tester, find.byKey(const Key('add.useAddress')));
          if (!await addedOnFactoryLogin(tester)) {
            await tester.enterText(
              find.byKey(const Key('add.username')),
              'camstead',
            );
            await tester.enterText(
              find.byKey(const Key('add.password')),
              'fake-camera-pw',
            );
            await tester.enterText(find.byKey(const Key('add.name')), camera);
            await shot(tester, '04_add_login');
            await tapOn(tester, find.byKey(const Key('add.submit')));
          }
          await waitFor(
            tester,
            find.byKey(const Key('add.done')),
            timeout: const Duration(seconds: 60),
          );
          await pumpFor(tester, const Duration(seconds: 1));
          await shot(tester, '05_added');
          await tapOn(tester, find.byKey(const Key('add.done')));
          await waitFor(tester, find.textContaining(cameraName));
          await pumpFor(tester, const Duration(seconds: 4));
          await shot(tester, '06_cameras');
        });
      } else {
        await step(
          'after a restart: the hub and the camera are back',
          () async {
            await waitUntil(
              tester,
              'this computer is the hub again',
              () => phone.home && sessions.activeHub?.id == phone.hubId,
              timeout: const Duration(seconds: 60),
            );
            final cams =
                (await sessions.require.cameras()).valueOrNull ?? const [];
            if (cams.length == 1) cameraName = cams.single.name;
            await waitFor(
              tester,
              find.textContaining(cameraName),
              timeout: const Duration(seconds: 30),
            );
            debugPrint(
              'CAMSTEAD_RESULT cameras after the restart: '
              '${cams.map((c) => '${c.name} ${c.status.name}').join(', ')}',
            );
            await pumpFor(tester, const Duration(seconds: 4));
            await shot(tester, '20_restarted');
          },
        );
      }

      Future<Camera?> theCamera() async {
        final cams = (await sessions.require.cameras()).valueOrNull ?? const [];
        for (final c in cams) {
          if (c.name == cameraName) return c;
        }
        return null;
      }

      Future<void> openLive() async {
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        await tapOn(tester, find.textContaining(cameraName));
        await waitFor(
          tester,
          find.text('Live · Standard', skipOffstage: false),
          timeout: const Duration(seconds: 30),
        );
      }

      await step('live standard', () async {
        final started = DateTime.now();
        await openLive();
        debugPrint(
          'CAMSTEAD_RESULT first frame (sub) in '
          '${DateTime.now().difference(started).inMilliseconds} ms',
        );
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '07_live_sub');
      });

      await step('live HD', () async {
        await tapOn(tester, find.byKey(const Key('live.hd')));
        await waitFor(
          tester,
          // Tapping HD scrolls it to the top, the status line past the edge.
          find.text('Live · HD', skipOffstage: false),
          timeout: const Duration(seconds: 30),
        );
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '08_live_hd');
      });

      await step('joystick', () async {
        // Behind the Controls tile unless the window has a side column.
        await openControls(tester);
        final joystick = find.byKey(const Key('live.joystick'));
        await waitFor(tester, joystick);
        await tester.ensureVisible(joystick);
        final center = tester.getCenter(joystick);
        for (final d in [const Offset(50, 0), const Offset(0, -50)]) {
          final g = await tester.startGesture(center);
          await g.moveBy(d);
          await pumpFor(tester, const Duration(milliseconds: 1200));
          await g.up();
          await pumpFor(tester, const Duration(milliseconds: 600));
        }
        await shot(tester, '09_joystick');
      });

      await step('save a preset', () async {
        await tapOn(tester, find.byKey(const Key('live.preset.add')));
        await waitFor(tester, find.byKey(const Key('ptz.presetName')));
        await tester.enterText(find.byKey(const Key('ptz.presetName')), 'Gate');
        await shot(tester, '10_preset_name');
        await tapOn(tester, find.byKey(const Key('ptz.presetName.save')));
        await waitFor(
          tester,
          find.text('Gate'),
          timeout: const Duration(seconds: 20),
        );
        await pumpFor(tester, const Duration(seconds: 1));
        await tapOn(tester, find.text('Gate'));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '11_preset_saved');
      });

      await step('snapshot and record from live', () async {
        final record = find.byKey(const Key('live.record'));
        await tapOn(tester, record);
        await pumpFor(tester, const Duration(seconds: 6));
        await shot(tester, '12_recording');
        await tapOn(tester, record);
        await pumpFor(tester, const Duration(seconds: 3));
      });

      await step('the camera recordings', () async {
        // The camera's own card (live.recordings) shows only with an SD card;
        // the hub's recordings are in History (the next step).
        final card = find.byKey(
          const Key('live.recordings'),
          skipOffstage: false,
        );
        if (card.evaluate().isEmpty) {
          debugPrint(
            'CAMSTEAD_RESULT the camera has no SD card: no Recordings row',
          );
          return;
        }
        await reveal(tester, card);
        await tapOn(tester, card);
        await waitFor(
          tester,
          find.byKey(const Key('recordings.list')),
          timeout: const Duration(seconds: 30),
        );
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '13_recordings');
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
      });

      await step('history: an event clip plays', () async {
        await tapOn(tester, find.byKey(const Key('tab.history')));
        await waitFor(tester, find.byKey(const Key('history.list')));
        final card = find.byWidgetPredicate(
          (w) =>
              w.key is ValueKey<String> &&
              RegExp(r'^(clip|event)\.[0-9a-f-]{36}$')
                  .hasMatch((w.key! as ValueKey<String>).value),
        );
        await waitFor(tester, card, timeout: const Duration(seconds: 90));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '14_history');
        await tester.tap(card.first);
        await waitFor(
          tester,
          find.bySemanticsLabel('Pause'),
          timeout: const Duration(seconds: 60),
        );
        await pumpFor(tester, const Duration(seconds: 3));
        await shot(tester, '15_clip_playing');
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
      });

      await step('away and home', () async {
        router.go(AppRoutes.cameras);
        await tapOn(tester, find.byKey(const Key('mode.away')));
        await pumpFor(tester, const Duration(seconds: 2));
        final away = (await sessions.require.mode()).valueOrNull;
        debugPrint('CAMSTEAD_RESULT mode after Away: ${away?.mode.name}');
        expect(away?.mode, HubMode.away);
        await shot(tester, '16_away');
        await tapOn(tester, find.byKey(const Key('mode.home')));
        await pumpFor(tester, const Duration(seconds: 2));
        final home = (await sessions.require.mode()).valueOrNull;
        expect(home?.mode, HubMode.home);
      });

      for (final (i, theme) in [
        (17, 'lagoon_night'),
        (18, 'sunrise'),
        (19, 'lagoon'),
      ]) {
        await step('theme $theme', () async {
          router.go(AppRoutes.settings);
          await pumpFor(tester, const Duration(seconds: 1));
          unawaited(router.push(SettingsPaths.appearance));
          await tapOn(tester, find.byKey(Key('theme.$theme')));
          await pumpFor(tester, const Duration(seconds: 1));
          await shot(tester, '${i}a_appearance_$theme');
          router.go(AppRoutes.cameras);
          await pumpFor(tester, const Duration(seconds: 3));
          await shot(tester, '${i}b_cameras_$theme');
        });
      }

      await step('an invite link', () async {
        router.go(AppRoutes.settings);
        await pumpFor(tester, const Duration(seconds: 1));
        unawaited(router.push(SettingsPaths.hub));
        // Under People, below the first screen.
        await waitFor(tester, find.byKey(const Key('hub.name')));
        await reveal(tester, find.byKey(const Key('hub.invite')));
        await tapOn(tester, find.byKey(const Key('hub.invite')));
        await tapOn(tester, find.byKey(const Key('invite.create')));
        await waitFor(
          tester,
          find.byKey(const Key('invite.copy')),
          timeout: const Duration(seconds: 20),
        );
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(tester, '21_invite');
      });

      await step('notifications', () async {
        router.go(AppRoutes.settings);
        await pumpFor(tester, const Duration(seconds: 1));
        await tapOn(tester, find.byKey(const Key('settings.alerts')));
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, '22_notifications');
      });

      if (remove) {
        await step('remove the camera', () async {
          final cam = (await theCamera())!;
          router.go(AppRoutes.cameras);
          await pumpFor(tester, const Duration(seconds: 1));
          unawaited(router.push(AppRoutes.cameraSettings(cam.id)));
          // The page loads first: on a tall window it doesn't scroll at all.
          final removeRow = find.byKey(const Key('cameraSettings.remove'));
          for (
            var i = 0;
            i < 150 &&
                removeRow.evaluate().isEmpty &&
                find.byType(Scrollable).hitTestable().evaluate().isEmpty;
            i++
          ) {
            await pumpFor(tester, const Duration(milliseconds: 100));
          }
          await reveal(tester, find.byKey(const Key('cameraSettings.remove')));
          await tapOn(tester, find.byKey(const Key('cameraSettings.remove')));
          await shot(tester, '23_remove_confirm');
          await tapOn(tester, find.byKey(const Key('camera.confirmRemove')));
          await waitUntil(
            tester,
            'the camera gone',
            () => find.textContaining(cameraName).evaluate().isEmpty,
            timeout: const Duration(seconds: 30),
          );
          expect(await theCamera(), isNull);
          await pumpFor(tester, const Duration(seconds: 2));
          await shot(tester, '24_removed');
        });
      }

      if (cleanUp && phone.hubId != null) {
        await phone.setHome(home: false);
        await sessions.forget(phone.hubId!);
        await phone.erase();
        debugPrint('CAMSTEAD_RESULT cleaned up');
      }

      debugPrint(
        'CAMSTEAD_RESULT steps failed: '
        '${failed.isEmpty ? 'none' : failed.join(', ')}',
      );
      expect(failed, isEmpty);
    },
  );
}
