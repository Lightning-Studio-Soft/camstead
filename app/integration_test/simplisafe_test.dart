import 'package:camstead/core/hub/demo_simplisafe.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// SimpliSafe through its cloud (ADR 0068), in demo mode: Add camera →
/// Other camera → SimpliSafe → the account's email → SimpliSafe's page
/// (Copy link: it's opened on a computer) → the address it ended on
/// pasted → the account's cameras; then the Outdoor Camera's first live
/// view asks once ("Video through SimpliSafe", no plan needed), and Turn
/// on plays it. Demo data only: no SimpliSafe account, no real camera, no
/// SimpliSafe page opened.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets("add SimpliSafe's cameras through its own page, then the "
      'first view asks once', (tester) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Add camera → Other camera → SimpliSafe
    await tapOn(tester, find.byKey(const Key('cameras.add')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 30),
    );
    await reveal(tester, find.byKey(const Key('add.other')));
    await tapOn(tester, find.byKey(const Key('add.other')));
    await waitFor(tester, find.byKey(const Key('add.brandSearch')));
    await tester.enterText(
      find.byKey(const Key('add.brandSearch')),
      'simplisafe',
    );
    await waitFor(tester, find.byKey(Key(brandKey('SimpliSafe'))));
    await tapOn(tester, find.byKey(Key(brandKey('SimpliSafe'))));
    await readyUp(tester);
    await waitFor(tester, find.byKey(const Key('add.signInEmail')));
    expect(find.byKey(const Key('add.signInPassword')), findsNothing);
    await tester.enterText(
      find.byKey(const Key('add.signInEmail')),
      DemoSimplisafe.email,
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_01_email');
    result('the sign-in asks for the email alone (no password field)');
    await tapOn(tester, find.byKey(const Key('add.signInSubmit')));

    // ---- SimpliSafe's page: copied for a computer, the address pasted
    await waitFor(tester, find.byKey(const Key('add.consentCopy')));
    await shot(tester, 'app_02_page');
    await tapOn(tester, find.byKey(const Key('add.consentCopy')));
    await pumpFor(tester, const Duration(milliseconds: 500));
    final copied = await Clipboard.getData(Clipboard.kTextPlain);
    result(
      'the email answered maker_consent_needed: Copy link copied '
      '${Uri.parse(copied?.text ?? '').host}${Uri.parse(copied?.text ?? '').path}',
    );
    // What the owner copies from the computer's browser.
    await Clipboard.setData(
      const ClipboardData(text: DemoSimplisafe.consentBack),
    );
    await tapOn(tester, find.byKey(const Key('add.consentPaste')));
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_03_pasted');
    await tapOn(tester, find.byKey(const Key('add.consentSubmit')));

    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, 'app_04_cameras');
    result("the account's cameras listed (kind account)");
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.done')));

    // ---- the Outdoor Camera's first live view
    final tile = find.byKey(const Key('camera.${DemoSimplisafe.outdoorId}'));
    await waitFor(tester, tile, timeout: const Duration(seconds: 30));
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_05_cameras');
    await tapOn(tester, tile);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoOn')));
    expect(find.byKey(const Key('live.cloudVideoNote')), findsOneWidget);
    await shot(tester, 'app_06_first_view');
    result('the first live view asked: Video through SimpliSafe, no plan');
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
