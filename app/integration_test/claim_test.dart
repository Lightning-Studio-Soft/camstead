import 'dart:async';

import 'package:camstead/core/env/env.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'homes_support.dart';
import 'support.dart';

/// Camera claims (contracts/homes.md §3): a second account's hub tries to
/// add a camera the first account claimed. The add flow stops with
/// "Belongs to another home"; Ask owner sends a join request, listed under
/// Settings → Account → Requests.
///
///   --dart-define=CLOUD_URL=… E2E_EMAIL_CODE=…
///   --dart-define=ACCOUNT_EMAIL=second-N@e2e.camstead.test
///   --dart-define=PAIR_URI='camstead://pair?…' (the second hub)
///   --dart-define=CAMERA_HOST=… CAMERA_USER=… CAMERA_PASS=…
///   [--dart-define=CAMERA_MAIN_URL=rtsp://… CAMERA_BRAND=…]
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('a claimed camera: belongs to another home, ask owner', (
    tester,
  ) async {
    HomesQa.check();
    expect(
      HomesQa.cameraHost.isNotEmpty || HomesQa.cameraMainUrl.isNotEmpty,
      isTrue,
      reason: 'CAMERA_HOST',
    );
    await launchApp(tester, env: Env.fromDefines());
    await pairWithLink(tester);
    await tester.tap(find.byKey(const Key('pair.open')));
    await finishAwaySetup(tester);
    await pumpFor(tester, const Duration(seconds: 2));
    await signInFromSettings(tester);

    await addCameraByHand(tester);
    await waitFor(
      tester,
      find.byKey(const Key('claim.title')),
      timeout: const Duration(seconds: 60),
    );
    result('the hub refused the camera: it belongs to another home');
    expect(find.byKey(const Key('add.done')), findsNothing);
    await shot(tester, 'claim_01_belongs');

    await tester.tap(find.byKey(const Key('claim.ask')));
    await waitUntil(
      tester,
      'the request sent',
      () => find.byKey(const Key('claim.title')).evaluate().isEmpty,
      timeout: const Duration(seconds: 30),
    );
    result('asked the owner to join');
    unawaited(GetIt.I<GoRouter>().push(HomesPaths.requests));
    await waitFor(tester, find.text('Waiting'));
    await shot(tester, 'claim_02_requested');
  });
}
