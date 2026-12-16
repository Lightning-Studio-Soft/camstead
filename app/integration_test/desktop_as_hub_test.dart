import 'dart:async';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/settings/presentation/cubit/pair_phone_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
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

/// The desktop app as the hub (ADR 0109), on a computer with no hub:
/// Welcome's This computer starts the hub inside the app and makes it the
/// home's (the tray, opening at login); it adds the fake ONVIF camera
/// (CAMERA_HOST, a test pattern); Pair a phone's link goes to LINK_FILE for
/// a second app; its request is approved in People; the window closes and
/// the hub keeps running (the tray); the tray's Open brings it back. The
/// host (`docs/qa/2026-10-26-desktop-hub/linux/as_hub.sh`) runs the second
/// app and clicks the tray. No real camera.
const linkFile = String.fromEnvironment('LINK_FILE');
const cameraHost = String.fromEnvironment('CAMERA_HOST');
const camera = String.fromEnvironment('CAMERA', defaultValue: 'QA pattern');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'this computer becomes the hub, lets a phone in, and keeps running in the tray',
    timeout: const Timeout(Duration(minutes: 20)),
    (tester) async {
      expect(linkFile, isNotEmpty);
      expect(cameraHost, isNotEmpty);
      await launchApp(tester);
      final caps = PlatformCaps.current;
      final phone = GetIt.I<PhoneHub>();
      debugPrint(
        'CAMSTEAD_RESULT platform ${caps.os.name}, hub library '
        '${phone.available ? 'loads' : 'missing'}, can be the hub ${phone.canBeHome}',
      );
      expect(phone.canBeHome, isTrue);

      // Welcome: This computer.
      await waitFor(tester, find.byKey(const Key('welcome.start')));
      await shot(tester, '01_welcome');
      final sessions = GetIt.I<HubSessions>();
      final started = DateTime.now();
      debugPrint(
        'CAMSTEAD_RESULT explained first: ${await startThisComputer(tester)}',
      );
      await waitUntil(
        tester,
        'this computer is the hub',
        () => phone.home && sessions.activeHub?.id == phone.hubId,
        timeout: const Duration(seconds: 60),
      );
      final info = await phone.start();
      debugPrint(
        'CAMSTEAD_RESULT the hub after ${DateTime.now().difference(started).inMilliseconds} ms: '
        '${info.address}, home ${info.home}, home network ${info.lan.join(' ')}, '
        'sealed ${info.sealed}',
      );
      final status = await GetIt.I<HubKeepAlive>().status();
      debugPrint(
        'CAMSTEAD_RESULT keep-alive: running ${status.running}, '
        'login item ${status.loginItem?.name}, tray ${status.tray}',
      );

      // The test pattern, added the way Add camera does.
      GetIt.I<GoRouter>().go(AppRoutes.cameras);
      final added = await sessions.require.addCamera(
        const AddCameraRequest(
          brand: 'onvif',
          host: cameraHost,
          username: 'camstead',
          password: 'fake-camera-pw',
          name: camera,
        ),
      );
      debugPrint(
        'CAMSTEAD_RESULT camera added: ${added.valueOrNull?.name} '
        '${added.valueOrNull?.status.name}',
      );
      await waitFor(
        tester,
        find.textContaining(camera),
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 4));
      await shot(tester, '02_cameras');

      // Settings → Hub: its status as the home's hub.
      unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
      await waitFor(tester, find.byKey(const Key('hub.openAtLogin')));
      await pumpFor(tester, const Duration(seconds: 1));
      final asHub = BlocProvider.of<UseAsHubCubit>(
        tester.element(find.byType(HubSettingsView)),
      ).state;
      debugPrint(
        'CAMSTEAD_RESULT Settings → Hub: use as hub ${asHub.on}, '
        'open at login ${asHub.loginItem?.name}, tray ${asHub.tray}, '
        'keep awake ${asHub.keepAwake}, ${asHub.lan.join(' ')}',
      );
      await shot(tester, '03_hub_settings');

      // Pair a phone: its link for the other app.
      await tester.tap(find.byKey(const Key('hub.pairPhone')));
      await waitFor(tester, find.byKey(const Key('pairPhone.qr')));
      final link = BlocProvider.of<PairPhoneCubit>(
        tester.element(find.byType(PairPhoneView)),
      ).state.link!;
      File(linkFile).writeAsStringSync(link);
      debugPrint('CAMSTEAD_STEP link written');
      await shot(tester, '04_pair_a_phone');

      // The other app asks; the request shows on this page, then People.
      await waitFor(
        tester,
        find.byKey(const Key('pairPhone.requests')),
        timeout: const Duration(minutes: 8),
      );
      final asked = (await sessions.require.pairRequests()).valueOrNull!;
      debugPrint(
        'CAMSTEAD_RESULT asked to join: '
        '${asked.map((r) => '${r.deviceName} (${r.platform})').join(', ')}',
      );
      await shot(tester, '05_asked');
      await tester.tap(find.byKey(const Key('pairPhone.requests')));
      await waitFor(tester, find.byKey(Key('pairRequests.${asked.first.id}')));
      await tester.tap(find.byKey(Key('pairRequests.${asked.first.id}')));
      await waitFor(tester, find.byKey(const Key('pairRequests.approve')));
      await shot(tester, '06_approve');
      await tester.ensureVisible(find.byKey(const Key('pairRequests.approve')));
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tester.tap(find.byKey(const Key('pairRequests.approve')));
      await waitUntil(
        tester,
        'the request answered',
        () => find
            .byKey(Key('pairRequests.${asked.first.id}'))
            .evaluate()
            .isEmpty,
      );
      debugPrint('CAMSTEAD_RESULT approved in People');
      GetIt.I<GoRouter>().go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));

      // The window closes: the app, and the hub inside it, keep running.
      // The app leaves window_manager alone on a Mac (DesktopWindow.setUp):
      // without this its close() finds no window and the app stops.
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
      debugPrint('CAMSTEAD_RESULT window closed: hidden, still running');
      debugPrint('CAMSTEAD_STEP hidden');

      // The host runs the other app's live view meanwhile, then clicks the
      // tray's Open.
      var back = false;
      final waiting = DateTime.now().add(const Duration(minutes: 10));
      while (!back && DateTime.now().isBefore(waiting)) {
        await Future<void>.delayed(const Duration(milliseconds: 500));
        back = await windowManager.isVisible();
      }
      expect(back, isTrue, reason: "the tray's Open shows the window again");
      debugPrint('CAMSTEAD_RESULT the tray opened the window again');
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '07_back_from_the_tray');

      final devices =
          (await sessions.require.devices()).valueOrNull ?? const [];
      debugPrint(
        'CAMSTEAD_RESULT devices: '
        '${devices.map((d) => '${d.name} ${d.platform} ${d.role.name}').join(', ')}',
      );
    },
  );
}
