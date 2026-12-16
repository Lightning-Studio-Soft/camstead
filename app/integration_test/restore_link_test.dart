import 'dart:async';

import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'homes_support.dart';
import 'support.dart';

/// Restore, part 1 (contracts/homes.md §1): pair a fresh hub as its owner,
/// sign in to the account, and link the hub to it from Settings → Hub.
/// With `CAMERA_HOST` (or `CAMERA_MAIN_URL`), also add that camera, so the
/// account claims it. `flutter test` uninstalls the app afterwards: part 2
/// (restore_rejoin_test.dart) starts from a fresh install.
///
///   --dart-define=CLOUD_URL=http://HOST:PORT (the host's LAN address)
///   --dart-define=ACCOUNT_EMAIL=owner-N@e2e.camstead.test
///   --dart-define=E2E_EMAIL_CODE=424242
///   --dart-define=PAIR_URI='camstead://pair?…'
///   [--dart-define=CAMERA_HOST=… CAMERA_USER=… CAMERA_PASS=… CAMERA_NAME=…]
///   [--dart-define=CAMERA_MAIN_URL=rtsp://…]
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('pair, sign in, link the hub', (tester) async {
    HomesQa.check();
    await launchApp(tester, env: Env.fromDefines());
    final sessions = GetIt.I<HubSessions>();
    final router = GetIt.I<GoRouter>();

    await pairWithLink(tester);
    await shot(tester, 'restore_01_paired');
    await tester.tap(find.byKey(const Key('pair.open')));
    await finishAwaySetup(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    await signInFromSettings(tester);
    await shot(tester, 'restore_02_signed_in');

    router.go(AppRoutes.settings);
    await pumpFor(tester, const Duration(seconds: 1));
    unawaited(router.push(SettingsPaths.hub));
    await tapOn(tester, find.byKey(const Key('hub.account')));
    await tapOn(tester, find.byKey(const Key('hub.accountConfirm')));
    await waitFor(
      tester,
      find.textContaining('***@'),
      timeout: const Duration(seconds: 30),
    );
    result('hub ${sessions.activeHub?.id} linked to the account');
    await shot(tester, 'restore_03_linked');

    if (HomesQa.cameraHost.isNotEmpty || HomesQa.cameraMainUrl.isNotEmpty) {
      await addCameraByHand(tester);
      await waitFor(
        tester,
        find.byKey(const Key('add.done')),
        timeout: const Duration(seconds: 60),
      );
      await tester.tap(find.byKey(const Key('add.done')));
      await waitFor(tester, find.textContaining(HomesQa.cameraName));
      await pumpFor(tester, const Duration(seconds: 3));
      result('camera "${HomesQa.cameraName}" added (claimed by the account)');
      await shot(tester, 'restore_03b_camera');
    }
  });
}
