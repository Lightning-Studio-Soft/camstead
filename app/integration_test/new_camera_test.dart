import 'dart:async';

import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// A camera not on the Wi-Fi yet (ADR 0030), on a device: the real hub
/// library makes the QR code. The host
/// (docs/qa/2026-10-13-camera-qr/new_camera_qa.sh) decodes the screenshot
/// and checks its bytes. Test values only: no real network or password.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('the new-camera code, made by the hub library', (tester) async {
    await launchApp(tester, env: Env.fromDefines());
    await enterDemo(tester);
    unawaited(GetIt.I<GoRouter>().push(AppRoutes.newCamera));
    await waitFor(tester, find.byKey(const Key('newCamera.typed')));
    await shot(tester, 'newcam_01_sticker');

    await tester.enterText(find.byKey(const Key('newCamera.typed')), 'id42');
    await tester.tap(find.byKey(const Key('newCamera.useTyped')));
    await waitFor(tester, find.byKey(const Key('newCamera.ssid')));
    await tester.enterText(
      find.byKey(const Key('newCamera.ssid')),
      'Café Test',
    );
    await tester.enterText(
      find.byKey(const Key('newCamera.password')),
      'test-pass-123',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 600));
    await shot(tester, 'newcam_02_wifi');
    await tester.tap(find.byKey(const Key('newCamera.submit')));
    await waitFor(tester, find.byKey(const Key('newCamera.qr')));
    expect(find.text('Camera ID42 · Café Test'), findsOneWidget);
    await shot(tester, 'newcam_03_code');
    debugPrint('CAMSTEAD_RESULT code shown for camera ID42');
  });
}
