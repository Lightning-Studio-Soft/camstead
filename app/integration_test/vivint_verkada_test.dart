import 'package:camstead/core/hub/demo_verkada.dart';
import 'package:camstead/core/hub/demo_vivint.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Vivint (ADR 0072) and Verkada (ADR 0073), in demo mode. Vivint: Add
/// camera → Other camera → Vivint → the sign-in with Vivint's opt-in (off,
/// and refused while off; then on) → Vivint's code → the account's
/// cameras → a camera's live view plays from the home network, no
/// question. Verkada: Other camera → Verkada → the organization's id and
/// API key → its cameras → a camera's first live view asks once with
/// Verkada's line, Turn on plays it. Demo data only: no Vivint account,
/// no Verkada organization, no camera.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

Future<void> toBrand(WidgetTester tester, String search, String brand) async {
  await scrollToTop(tester);
  await tapOn(tester, find.byKey(const Key('cameras.add')));
  await waitFor(
    tester,
    find.byKey(const Key('add.address')),
    timeout: const Duration(seconds: 30),
  );
  await reveal(tester, find.byKey(const Key('add.other')));
  await tapOn(tester, find.byKey(const Key('add.other')));
  await waitFor(tester, find.byKey(const Key('add.brandSearch')));
  await tester.enterText(find.byKey(const Key('add.brandSearch')), search);
  await waitFor(tester, find.byKey(Key(brandKey(brand))));
  await tapOn(tester, find.byKey(Key(brandKey(brand))));
  await readyUp(tester);
}

Future<void> addAll(WidgetTester tester) async {
  await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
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

  testWidgets("add Vivint's cameras with its opt-in, then Verkada's with "
      'its key; the first view asks only for Verkada', (tester) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Vivint: the sign-in, the opt-in off
    await toBrand(tester, 'vivint', 'Vivint');
    await waitFor(tester, find.byKey(const Key('add.signInEmail')));
    expect(find.text('Video stays on your home network'), findsOneWidget);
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
    await shot(tester, 'app_01_vivint_sign_in');
    result("Vivint's sign-in: the line, email, password, the opt-in off");
    await reveal(tester, find.byKey(const Key('add.signInSubmit')));
    await tapOn(tester, find.byKey(const Key('add.signInSubmit')));
    await waitFor(tester, find.byKey(const Key('add.makerCloudOff')));
    await reveal(tester, find.byKey(const Key('add.makerCloudOff')));
    await shot(tester, 'app_02_vivint_opt_in_off');
    result('with the opt-in off: nothing sent, the switch says so');

    // ---- the opt-in on, Vivint's code
    await tapOn(tester, find.byKey(const Key('add.makerCloud')));
    await reveal(tester, find.byKey(const Key('add.signInSubmit')));
    await tapOn(tester, find.byKey(const Key('add.signInSubmit')));
    await waitFor(tester, find.byKey(const Key('add.code')));
    await tester.enterText(find.byKey(const Key('add.code')), '246810');
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_03_vivint_code');
    result("Vivint's code asked for: sent to your phone or email");
    await tapOn(tester, find.byKey(const Key('add.codeSubmit')));
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, 'app_04_vivint_account');
    result(
      "the account's cameras: a doorbell and two cameras, with their system",
    );
    await addAll(tester);

    // ---- a Vivint camera plays from the LAN: no question
    final door = find.byKey(const Key('camera.${DemoVivint.doorId}'));
    await pumpFor(tester, const Duration(seconds: 2));
    await reveal(tester, door);
    await tapOn(tester, door);
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    expect(find.byKey(const Key('live.cloudVideoNote')), findsNothing);
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_05_vivint_live');
    result("a Vivint doorbell's live view plays, no first-view question");
    await tapOn(tester, find.byKey(const Key('live.back')));
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Verkada: the organization's id and API key
    await toBrand(tester, 'verkada', 'Verkada');
    await waitFor(tester, find.byKey(const Key('add.verkadaOrgId')));
    await tester.enterText(
      find.byKey(const Key('add.verkadaOrgId')),
      DemoVerkada.orgId,
    );
    await tester.enterText(
      find.byKey(const Key('add.verkadaKey')),
      'demo-verkada-key',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    expect(find.text('Kept on your hub, sent only to Verkada'), findsOneWidget);
    await shot(tester, 'app_06_verkada_key');
    result("Verkada's form: the Organization ID and the API key");
    await tapOn(tester, find.byKey(const Key('add.verkadaSubmit')));
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, 'app_07_verkada_cameras');
    result("the organization's cameras: Lobby, Loading Dock, Front Desk");
    await addAll(tester);

    // ---- a Verkada camera's first live view asks once
    final lobby = find.byKey(const Key('camera.${DemoVerkada.lobbyId}'));
    await pumpFor(tester, const Duration(seconds: 2));
    await reveal(tester, lobby);
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_08_cameras');
    await tapOn(tester, lobby);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoNote')));
    expect(find.text('Video through Verkada'), findsOneWidget);
    expect(find.text("Needs the key's Streaming access"), findsOneWidget);
    await shot(tester, 'app_09_verkada_first_view');
    result('the first live view asked: Video through Verkada, with its line');
    await tapOn(tester, find.byKey(const Key('live.cloudVideoOn')));
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_10_verkada_live');
    result('Turn on: the video plays');
  });
}
