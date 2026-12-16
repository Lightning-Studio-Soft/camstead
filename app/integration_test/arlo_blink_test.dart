import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Arlo and Blink through their clouds (ADR 0065, 0066), in demo mode:
/// Add camera → Other camera → Arlo → its two lines (the sign-in and the
/// base station by HomeKit) → sign in (the HomeKit line, where the
/// password is kept) → Arlo's code → the account's cameras; then Blink →
/// sign in → its PIN → its cameras; then a Blink camera's first live view
/// asks once with Blink's line ("No Blink plan needed; 5 minutes a view"),
/// Turn on plays it; an Arlo camera's first view asks with Arlo's name,
/// Not now leaves the calm state. Demo data only: no Arlo or Blink
/// account, no real camera.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

Future<void> openBrand(WidgetTester tester, String query, String name) async {
  await tapOn(tester, find.byKey(const Key('cameras.add')));
  await waitFor(
    tester,
    find.byKey(const Key('add.address')),
    timeout: const Duration(seconds: 30),
  );
  await reveal(tester, find.byKey(const Key('add.other')));
  await tapOn(tester, find.byKey(const Key('add.other')));
  await waitFor(tester, find.byKey(const Key('add.brandSearch')));
  await tester.enterText(find.byKey(const Key('add.brandSearch')), query);
  await waitFor(tester, find.byKey(Key(brandKey(name))));
  await tapOn(tester, find.byKey(Key(brandKey(name))));
  await readyUp(tester);
}

Future<void> signIn(WidgetTester tester, String shotName) async {
  await waitFor(tester, find.byKey(const Key('add.signInEmail')));
  await tester.enterText(
    find.byKey(const Key('add.signInEmail')),
    'you@example.com',
  );
  await tester.enterText(
    find.byKey(const Key('add.signInPassword')),
    'demo-password',
  );
  FocusManager.instance.primaryFocus?.unfocus();
  await pumpFor(tester, const Duration(milliseconds: 500));
  await shot(tester, shotName);
  await tapOn(tester, find.byKey(const Key('add.signInSubmit')));
}

Future<void> enterCode(WidgetTester tester, String shotName) async {
  await waitFor(tester, find.byKey(const Key('add.code')));
  await tester.enterText(find.byKey(const Key('add.code')), '424242');
  FocusManager.instance.primaryFocus?.unfocus();
  await pumpFor(tester, const Duration(milliseconds: 500));
  await shot(tester, shotName);
  await tapOn(tester, find.byKey(const Key('add.codeSubmit')));
}

Future<void> addAll(WidgetTester tester, String shotName) async {
  await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
  await shot(tester, shotName);
  await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
  await waitFor(
    tester,
    find.byKey(const Key('add.done')),
    timeout: const Duration(seconds: 30),
  );
  await tapOn(tester, find.byKey(const Key('add.done')));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('add Arlo and Blink cameras, then their first views ask once', (
    tester,
  ) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Arlo: its two lines, the sign-in, the code, the account
    await openBrand(tester, 'arlo', 'Arlo');
    await waitFor(tester, find.byKey(const Key('add.line.arlo')));
    expect(find.byKey(const Key('add.line.arlo-homekit')), findsOneWidget);
    await shot(tester, 'app_01_arlo_lines');
    result(
      'Arlo has two lines: Cameras and doorbells, Base station by HomeKit',
    );
    await tapOn(tester, find.byKey(const Key('add.line.arlo')));
    await waitFor(tester, find.byKey(const Key('add.signInNote')));
    expect(
      find.text("Works without Arlo's cloud through HomeKit"),
      findsOneWidget,
    );
    expect(find.text('Kept on your hub, sent only to Arlo'), findsOneWidget);
    await signIn(tester, 'app_02_arlo_sign_in');
    result("Arlo's sign-in: the HomeKit line and where the password is kept");
    await enterCode(tester, 'app_03_arlo_code');
    result('Arlo asked for its code: the code step');
    await addAll(tester, 'app_04_arlo_cameras');
    result("Arlo's account listed a base station's two cameras and a doorbell");

    // ---- Blink: one line, the sign-in, the PIN, the account
    await openBrand(tester, 'blink', 'Blink');
    await waitFor(tester, find.byKey(const Key('add.signInEmail')));
    expect(find.byKey(const Key('add.signInNote')), findsNothing);
    expect(find.text('Kept on your hub, sent only to Blink'), findsNothing);
    await signIn(tester, 'app_05_blink_sign_in');
    result("Blink's sign-in: no note, its password isn't kept");
    await enterCode(tester, 'app_06_blink_code');
    await addAll(tester, 'app_07_blink_cameras');
    result(
      "Blink's account listed a Sync Module's two cameras, a Mini, a doorbell",
    );

    // ---- the cameras, then Blink's first live view asks once
    final blinkTile = find.byKey(const Key('camera.${DemoHub.blinkYardId}'));
    // The list is long now (the demo's, Arlo's and Blink's): scroll to it.
    await pumpFor(tester, const Duration(seconds: 2));
    await reveal(tester, blinkTile);
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_08_cameras');
    await tapOn(tester, blinkTile);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoNote')));
    expect(find.text('Video through Blink'), findsOneWidget);
    expect(find.text('No Blink plan needed; 5 minutes a view'), findsOneWidget);
    await shot(tester, 'app_09_blink_first_view');
    result('the first live view asked: Video through Blink, with its line');
    await tapOn(tester, find.byKey(const Key('live.cloudVideoOn')));
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_10_blink_live');
    result('Turn on: the video plays');
    await tapOn(tester, find.byTooltip('Back'));

    // ---- Arlo's first view: Not now
    final arloTile = find.byKey(const Key('camera.${DemoHub.arloYardId}'));
    await pumpFor(tester, const Duration(seconds: 1));
    await scrollToTop(tester);
    await reveal(tester, arloTile);
    await tapOn(tester, arloTile);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoOn')));
    expect(find.text('Video through Arlo'), findsOneWidget);
    expect(find.byKey(const Key('live.cloudVideoNote')), findsNothing);
    await shot(tester, 'app_11_arlo_first_view');
    result('the first live view asked: Video through Arlo');
    await tapOn(tester, find.byKey(const Key('live.cloudVideoNotNow')));
    await waitFor(tester, find.byKey(const Key('live.cloudVideoPanel')));
    await shot(tester, 'app_12_arlo_not_now');
    result('Not now: the calm state, no video');
  });
}
