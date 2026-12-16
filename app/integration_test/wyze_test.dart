import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Wyze through its cloud (ADR 0070), in demo mode: Add camera → Other
/// camera → Wyze → its lines (its cloud first, then the RTSP firmware's) →
/// sign in with the account and the developer key (the RTSP note, the
/// key's helper) → Wyze's code → the account's cameras; then a camera's
/// first live view asks once with Wyze's line ("Wyze's plans may limit
/// this"), Turn on plays it. Demo data only: no Wyze account, key or
/// camera.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('add Wyze cameras with the developer key, then the first view '
      'asks once', (tester) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Wyze: its lines
    await tapOn(tester, find.byKey(const Key('cameras.add')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 30),
    );
    await reveal(tester, find.byKey(const Key('add.other')));
    await tapOn(tester, find.byKey(const Key('add.other')));
    await waitFor(tester, find.byKey(const Key('add.brandSearch')));
    await tester.enterText(find.byKey(const Key('add.brandSearch')), 'wyze');
    await waitFor(tester, find.byKey(Key(brandKey('Wyze'))));
    await tapOn(tester, find.byKey(Key(brandKey('Wyze'))));
    await readyUp(tester);
    await waitFor(tester, find.byKey(const Key('add.line.wyze-cloud')));
    expect(find.byKey(const Key('add.line.wyze')), findsOneWidget);
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_01_lines');
    result("Wyze's lines: Cameras through Wyze's cloud, then RTSP firmware");

    // ---- the sign-in: the account, the developer key
    await tapOn(tester, find.byKey(const Key('add.line.wyze-cloud')));
    await waitFor(tester, find.byKey(const Key('add.signInNote')));
    expect(
      find.text("RTSP firmware works without Wyze's cloud"),
      findsOneWidget,
    );
    await tester.enterText(
      find.byKey(const Key('add.signInEmail')),
      'you@example.com',
    );
    await tester.enterText(
      find.byKey(const Key('add.signInPassword')),
      'demo-password',
    );
    await tester.enterText(
      find.byKey(const Key('add.makerKeyId')),
      'demo-key-id',
    );
    await tester.enterText(
      find.byKey(const Key('add.makerApiKey')),
      'demo-api-key',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    expect(find.text('Sent only to Wyze, never kept'), findsOneWidget);
    await shot(tester, 'app_02_sign_in');
    result('the sign-in: the RTSP note, the key ID and API key fields');
    await tapOn(tester, find.byKey(const Key('add.signInSubmit')));

    // ---- Wyze's code
    await waitFor(tester, find.byKey(const Key('add.code')));
    await tester.enterText(find.byKey(const Key('add.code')), '424242');
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_03_code');
    result('Wyze asked for its code: the code step');
    await tapOn(tester, find.byKey(const Key('add.codeSubmit')));

    // ---- the account's cameras
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, 'app_04_account');
    result("Wyze's account listed a Battery Cam Pro, a doorbell, a Cam v3");
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.done')));

    // ---- a camera's first live view asks once
    final tile = find.byKey(const Key('camera.${DemoHub.wyzePorchId}'));
    await pumpFor(tester, const Duration(seconds: 2));
    await reveal(tester, tile);
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_05_cameras');
    await tapOn(tester, tile);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoNote')));
    expect(find.text('Video through Wyze'), findsOneWidget);
    expect(find.text("Wyze's plans may limit this"), findsOneWidget);
    await shot(tester, 'app_06_first_view');
    result('the first live view asked: Video through Wyze, with its line');
    await tapOn(tester, find.byKey(const Key('live.cloudVideoOn')));
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_07_live');
    result('Turn on: the video plays');
  });
}
