import 'dart:async';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/settings/presentation/cubit/pair_phone_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/pair_phone_screen.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';
import 'package:window_manager/window_manager.dart';

import 'support.dart';

/// A computer's whole first day as the hub (ADR 0109), through the screens,
/// against the fake ONVIF camera and its test pattern (no real camera):
/// Welcome → This computer; Add camera by its address (CAMERA_HOST) and
/// login; live view, Standard then HD; PTZ (the joystick, a preset);
/// a manual recording, played back; History with the fake's events;
/// Home/Away; Settings and a dark theme; Pair a phone, whose link goes to
/// LINK_FILE for the host to play a phone on the network (it asks to
/// join, approved here); the camera removed; the window closed (the hub
/// keeps running) until the host opens the app again (Finder, the Dock:
/// `open`). Every step saves a picture with SHOT_DIR (support.dart).
/// MEMORY_SECRETS and CLEAN_UP as in desktop_hub_smoke_test.dart. Run by
/// docs/qa/2026-12-04-v1/mac/journey.sh on the Mac.
const linkFile = String.fromEnvironment('LINK_FILE');
const cameraHost = String.fromEnvironment('CAMERA_HOST');
const cleanUp = bool.fromEnvironment('CLEAN_UP');
const memorySecrets = bool.fromEnvironment('MEMORY_SECRETS');

/// KEEP_CAMERA=true skips the removal, leaving this computer the hub of
/// the test pattern for a relaunch (journey.sh checks it after the test).
const keepCamera = bool.fromEnvironment('KEEP_CAMERA');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    "a computer's first day as the hub, through its screens",
    timeout: const Timeout(Duration(minutes: 30)),
    (tester) async {
      expect(cameraHost, isNotEmpty, reason: 'pass CAMERA_HOST');
      expect(linkFile, isNotEmpty, reason: 'pass LINK_FILE');
      await launchApp(
        tester,
        secrets: memorySecrets ? MemorySecretStore() : null,
        hubKeyVault: memorySecrets ? MemoryHubKeyVault() : null,
      );
      final caps = PlatformCaps.current;
      final phone = GetIt.I<PhoneHub>();
      final sessions = GetIt.I<HubSessions>();
      final router = GetIt.I<GoRouter>();
      void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
      result(
        'platform ${caps.os.name}, hub library '
        '${phone.available ? 'loads' : 'missing'}, can be the hub ${phone.canBeHome}',
      );
      expect(phone.canBeHome, isTrue);
      if (sessions.isDemo) await sessions.leaveDemo();
      if (phone.hubId case final id?) {
        if (sessions.hubs.any((h) => h.id == id)) await sessions.forget(id);
        await phone.erase();
        result('erased the hub an earlier run left');
      }

      // 1. First run: Welcome, then This computer.
      router.go(AppRoutes.welcome);
      await waitFor(tester, find.byKey(const Key('welcome.start')));
      final size = tester.view.physicalSize / tester.view.devicePixelRatio;
      result('window ${size.width.round()}×${size.height.round()}');
      await shot(tester, '01_welcome');
      final started = DateTime.now();
      result('explained first: ${await startThisComputer(tester)}');
      await waitUntil(
        tester,
        'this computer is the hub',
        () => phone.home && sessions.activeHub?.id == phone.hubId,
        timeout: const Duration(seconds: 60),
      );
      final info = await phone.start();
      result(
        'the hub after ${DateTime.now().difference(started).inMilliseconds} ms: '
        '${info.address}, home ${info.home}, home network ${info.lan.join(' ')}, '
        'sealed ${info.sealed}',
      );
      final status = await GetIt.I<HubKeepAlive>().status();
      result(
        'keep-alive: running ${status.running}, login item '
        '${status.loginItem?.name}, tray ${status.tray}',
      );

      // 2. Add camera, by its address and login, as a person would.
      final address = find.byKey(const Key('add.address'));
      // First run pushes Add camera over Cameras (its Done pops back).
      for (var i = 0; i < 100 && address.evaluate().isEmpty; i++) {
        await pumpFor(tester, const Duration(milliseconds: 100));
      }
      if (address.evaluate().isEmpty) {
        router.go(AppRoutes.cameras);
        unawaited(router.push(AppRoutes.addCamera));
      }
      await waitFor(tester, address);
      await shot(tester, '02_add_camera');
      await tester.enterText(address, cameraHost);
      await tapOn(tester, find.byKey(const Key('add.useAddress')));
      final adding = DateTime.now();
      if (!await addedOnFactoryLogin(tester)) {
        await pumpFor(tester, const Duration(milliseconds: 500));
        await shot(tester, '03_camera_login');
        await submitCameraLogin(
          tester,
          user: 'camstead',
          password: 'fake-camera-pw',
        );
      }
      // A typed port goes to the hub since b84002f1, but the hub's DVRIP
      // probe claims any open port before ONVIF looks (Next in the QA
      // README): the camera is then added by its brand, as Add camera's
      // ONVIF entry does.
      final done = find.byKey(const Key('add.done'));
      for (var i = 0; i < 300 && done.evaluate().isEmpty; i++) {
        await pumpFor(tester, const Duration(milliseconds: 100));
      }
      if (done.evaluate().isNotEmpty) {
        result(
          'camera added by its address in '
          '${DateTime.now().difference(adding).inMilliseconds} ms',
        );
        await shot(tester, '04_camera_added');
        await tapOn(tester, done);
      } else {
        await shot(tester, '04_camera_not_added');
        result('by its address: not added (the error under the password)');
        final added = await sessions.require.addCamera(
          const AddCameraRequest(
            brand: 'onvif',
            host: cameraHost,
            username: 'camstead',
            password: 'fake-camera-pw',
          ),
        );
        result('added as ONVIF: ${added.valueOrNull?.status.name}');
      }
      await pumpFor(tester, const Duration(seconds: 2));
      final camera = (await sessions.require.cameras()).valueOrNull!.single;
      result('camera: ${camera.name} ${camera.status.name}');
      router.go(AppRoutes.cameras);
      await waitFor(tester, find.byKey(Key('camera.${camera.id}')));
      await pumpFor(tester, const Duration(seconds: 4));
      await shot(tester, '05_cameras');

      // 3. Live view: Standard, then HD.
      await tapOn(tester, find.byKey(Key('camera.${camera.id}')));
      final liveStart = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 30),
      );
      result(
        'live (sub) in ${DateTime.now().difference(liveStart).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, '06_live_standard');
      final live = tester.element(find.byType(CameraView)).read<LiveCubit>();
      final hdStart = DateTime.now();
      await tapOn(tester, find.byKey(const Key('live.hd')));
      for (var i = 0; i < 300 && !live.state.hd; i++) {
        await pumpFor(tester, const Duration(milliseconds: 100));
      }
      if (find.text('Live · HD', skipOffstage: false).evaluate().isEmpty) {
        final s = live.state;
        result(
          'HD: phase ${s.phase.name}, quality ${s.quality}, '
          'fullscreen ${find.byKey(const Key('live.back')).evaluate().isEmpty && find.byKey(const Key('live.close')).evaluate().isEmpty}',
        );
        await shot(tester, '07_live_hd_no_label');
      }
      expect(live.state.hd, isTrue, reason: 'HD plays');
      result('HD in ${DateTime.now().difference(hdStart).inMilliseconds} ms');
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, '07_live_hd');

      // 4. PTZ: the joystick, then the fake's first preset.
      // Behind the Controls tile unless the window has a side column.
      await openControls(tester);
      final joystick = find.byKey(const Key('live.joystick'));
      if (joystick.evaluate().isNotEmpty) {
        await tester.ensureVisible(joystick);
        final center = tester.getCenter(joystick);
        for (final dx in [60.0, -60.0]) {
          final g = await tester.startGesture(center);
          await g.moveBy(Offset(dx, 0));
          await pumpFor(tester, const Duration(milliseconds: 1200));
          await g.up();
          await pumpFor(tester, const Duration(milliseconds: 600));
        }
        result('PTZ: joystick right and left');
      } else {
        result('PTZ: no joystick on the camera view');
      }
      // The strip under the joystick: Guard, the camera's own, Add.
      final first = find.byWidgetPredicate(
        (w) =>
            w.key is ValueKey<String> &&
            RegExp(r'^live\.preset\.(?!add|guard)')
                .hasMatch((w.key! as ValueKey<String>).value),
      );
      if (find.byKey(const Key('live.presets')).evaluate().isNotEmpty &&
          first.evaluate().isNotEmpty) {
        await tapOn(tester, first.first);
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(tester, '08_preset');
        result('PTZ: went to a preset');
      } else {
        result('PTZ: no presets on the camera view');
      }
      await scrollToTop(tester);

      // 5. A manual recording, then played back.
      await tapOn(tester, find.byKey(const Key('live.record')));
      for (var i = 0; i < 80 && !live.state.recording.capturing; i++) {
        await pumpFor(tester, const Duration(milliseconds: 150));
      }
      expect(live.state.recording.capturing, isTrue);
      final clipId = live.state.recording.clip!.id;
      await pumpFor(tester, const Duration(seconds: 6));
      await shot(tester, '09_recording');
      await tapOn(tester, find.byKey(const Key('live.record')));
      await waitFor(
        tester,
        find.byKey(const Key('live.openRecording')).hitTestable(),
        timeout: const Duration(seconds: 30),
      );
      final saved = (await sessions.require.clip(clipId)).valueOrNull!;
      result(
        'manual clip: ${saved.durationMs} ms, ${saved.sizeBytes} bytes, '
        'kept ${saved.kept}',
      );
      expect(saved.durationMs, greaterThan(4000));
      await tester.tap(
        find.byKey(const Key('live.openRecording')).hitTestable(),
      );
      await waitFor(
        tester,
        find.bySemanticsLabel('Pause'),
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '10_clip_playing');
      result('the clip plays');

      // 6. History: the fake's events (a vehicle, a line crossed).
      router.go(AppRoutes.history);
      await waitFor(tester, find.byKey(const Key('history.list')));
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, '11_history');
      final events =
          (await sessions.require.events()).valueOrNull?.events ?? const [];
      result(
        'events: ${events.length} '
        '(${events.map((e) => e.kind).toSet().join(', ')})',
      );

      // 7. Home/Away.
      router.go(AppRoutes.cameras);
      await waitFor(tester, find.byKey(const Key('cameras.mode')));
      await tapOn(tester, find.byKey(const Key('mode.away')));
      await pumpFor(tester, const Duration(seconds: 2));
      await finishAwaySetup(tester);
      await shot(tester, '12_away');
      result('mode: ${(await sessions.require.hub()).valueOrNull?.mode.name}');
      await tapOn(tester, find.byKey(const Key('mode.home')));
      await pumpFor(tester, const Duration(seconds: 2));
      result('mode: ${(await sessions.require.hub()).valueOrNull?.mode.name}');

      // 8. Settings and a dark theme.
      router.go(AppRoutes.settings);
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '13_settings');
      await tapOn(tester, find.byKey(const Key('settings.appearance')));
      await pumpFor(tester, const Duration(seconds: 1));
      await tapOn(tester, find.byKey(const Key('theme.lagoon_night')));
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '14_appearance_dark');
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, '15_cameras_dark');
      await GetIt.I<ThemeCubit>().selectTheme('lagoon');
      await pumpFor(tester, const Duration(seconds: 1));

      // 9. Family: Pair a phone; the host plays a phone on the network.
      router.go(AppRoutes.cameras);
      unawaited(router.push(SettingsPaths.hub));
      await waitFor(tester, find.byKey(const Key('hub.pairPhone')));
      await pumpFor(tester, const Duration(seconds: 1));
      await shot(tester, '16_hub_settings');
      await tapOn(tester, find.byKey(const Key('hub.pairPhone')));
      await waitFor(tester, find.byKey(const Key('pairPhone.qr')));
      final link = BlocProvider.of<PairPhoneCubit>(
        tester.element(find.byType(PairPhoneView)),
      ).state.link!;
      File(linkFile).writeAsStringSync(link);
      debugPrint('CAMSTEAD_STEP link written');
      await shot(tester, '17_pair_a_phone');
      await waitFor(
        tester,
        find.byKey(const Key('pairPhone.requests')),
        timeout: const Duration(minutes: 5),
      );
      final asked = (await sessions.require.pairRequests()).valueOrNull!;
      result(
        'asked to join: '
        '${asked.map((r) => '${r.deviceName} (${r.platform})').join(', ')}',
      );
      await shot(tester, '18_asked');
      await tapOn(tester, find.byKey(const Key('pairPhone.requests')));
      await tapOn(tester, find.byKey(Key('pairRequests.${asked.first.id}')));
      await waitFor(tester, find.byKey(const Key('pairRequests.approve')));
      await shot(tester, '19_approve');
      await tapOn(tester, find.byKey(const Key('pairRequests.approve')));
      await waitUntil(
        tester,
        'the request answered',
        () => find
            .byKey(Key('pairRequests.${asked.first.id}'))
            .evaluate()
            .isEmpty,
      );
      result('approved');
      debugPrint('CAMSTEAD_STEP approved');
      // The host's phone watches a snapshot meanwhile.
      await pumpFor(tester, const Duration(seconds: 8));

      // 10. The camera removed (Camera settings, Remove).
      if (!keepCamera) await removeCamera(tester, camera.id);
      await shot(tester, '22_cameras_after');

      // 11. The window closes; the hub keeps running until it's opened.
      // The app leaves window_manager alone on a Mac: without this its
      // close() finds no window and the app stops on an assertion.
      await windowManager.ensureInitialized();
      await windowManager.close();
      var hidden = false;
      final closing = DateTime.now().add(const Duration(seconds: 10));
      while (!hidden && DateTime.now().isBefore(closing)) {
        // No frames come while the window is hidden: pumping would wait.
        await Future<void>.delayed(const Duration(milliseconds: 300));
        hidden = !await windowManager.isVisible();
      }
      expect(hidden, isTrue, reason: 'the close button hides it');
      result('window closed: hidden, still running');
      debugPrint('CAMSTEAD_STEP hidden');
      var back = false;
      final waiting = DateTime.now().add(const Duration(minutes: 5));
      while (!back && DateTime.now().isBefore(waiting)) {
        await Future<void>.delayed(const Duration(milliseconds: 500));
        back = await windowManager.isVisible();
      }
      expect(back, isTrue, reason: 'opening the app shows the window again');
      result('opened again: the window is back');
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '22_back');
      final after = await GetIt.I<HubKeepAlive>().status();
      result(
        'keep-alive: running ${after.running}, login item '
        '${after.loginItem?.name}, tray ${after.tray}',
      );

      if (cleanUp) {
        await phone.setHome(home: false);
        await sessions.forget(phone.hubId!);
        await phone.erase();
        result('cleaned up');
      }
    },
  );
}

/// Camera settings → Remove camera, confirmed, as a person does it.
Future<void> removeCamera(WidgetTester tester, String cameraId) async {
  final router = GetIt.I<GoRouter>();
  final sessions = GetIt.I<HubSessions>();
  router.go(AppRoutes.cameras);
  unawaited(router.push(AppRoutes.cameraSettings(cameraId)));
  final remove = find.byKey(const Key('cameraSettings.remove'));
  await waitFor(tester, find.byType(Scrollable));
  await reveal(tester, remove);
  await tapOn(tester, remove);
  await waitFor(tester, find.byKey(const Key('camera.confirmRemove')));
  await shot(tester, '20_remove');
  await tapOn(tester, find.byKey(const Key('camera.confirmRemove')));
  final tile = find.byKey(Key('camera.$cameraId'));
  for (var i = 0; i < 100 && tile.evaluate().isNotEmpty; i++) {
    await pumpFor(tester, const Duration(milliseconds: 100));
  }
  final where = router.routerDelegate.currentConfiguration.uri;
  debugPrint(
    'CAMSTEAD_RESULT after Remove: at $where, its tile '
    '${tile.evaluate().isEmpty ? 'gone' : 'still shown'}',
  );
  await shot(tester, '21_after_remove');
  router.go(AppRoutes.cameras);
  await pumpFor(tester, const Duration(seconds: 2));
  final left = (await sessions.require.cameras()).valueOrNull ?? const [];
  debugPrint('CAMSTEAD_RESULT cameras after Remove: ${left.length}');
  expect(left, isEmpty);
  expect(tile, findsNothing, reason: 'the list shows it no more');
}
