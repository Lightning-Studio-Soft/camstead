import 'package:camstead/core/hub/demo_nest.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Google Nest through Google's SDM API (ADR 0064), in demo mode: Add
/// camera → Other camera → Google Nest → the owner's project, client and
/// subscription → Google's consent page (Open Google; the test keeps the
/// browser closed and records the page) → the address pasted → the shared
/// devices; then the doorbell's first live view asks once ("Video through
/// Google"), and Turn on plays it. Demo data only: no Google account, no
/// real camera, no Google page opened.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets("add a Nest doorbell through Google's consent, then the "
      'first view asks once', (tester) async {
    final opened = <Uri>[];
    Links.externalOpener = (uri) async {
      opened.add(uri);
      return true;
    };
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Add camera → Other camera → Google Nest
    await tapOn(tester, find.byKey(const Key('cameras.add')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 30),
    );
    await reveal(tester, find.byKey(const Key('add.other')));
    await tapOn(tester, find.byKey(const Key('add.other')));
    await waitFor(tester, find.byKey(const Key('add.brandSearch')));
    await tester.enterText(find.byKey(const Key('add.brandSearch')), 'nest');
    await waitFor(tester, find.byKey(Key(brandKey('Google Nest'))));
    await tapOn(tester, find.byKey(Key(brandKey('Google Nest'))));
    await readyUp(tester);
    await waitFor(tester, find.byKey(const Key('add.oauthProject')));
    await tester.enterText(
      find.byKey(const Key('add.oauthProject')),
      DemoNest.project,
    );
    await tester.enterText(
      find.byKey(const Key('add.oauthClientId')),
      '100000000001-demo.apps.googleusercontent.com',
    );
    await tester.enterText(
      find.byKey(const Key('add.oauthSecret')),
      'demo-client-secret',
    );
    await tester.enterText(
      find.byKey(const Key('add.oauthSubscription')),
      'projects/demo-cloud/subscriptions/camstead',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_01_form');
    await tapOn(tester, find.byKey(const Key('add.oauthSubmit')));

    // ---- Google's consent page, then the address pasted
    await waitFor(tester, find.byKey(const Key('add.consentOpen')));
    await shot(tester, 'app_02_consent');
    await tapOn(tester, find.byKey(const Key('add.consentOpen')));
    result(
      'the form answered maker_consent_needed: Open Google opened '
      '${opened.single.host}${opened.single.path} in the browser',
    );
    // What the owner copies from the browser's address bar.
    await Clipboard.setData(const ClipboardData(text: DemoNest.consentBack));
    await tapOn(tester, find.byKey(const Key('add.consentPaste')));
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_03_pasted');
    await tapOn(tester, find.byKey(const Key('add.consentSubmit')));

    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, 'app_04_nest_devices');
    result('the shared devices listed (kind account)');
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.done')));

    // ---- the doorbell's first live view
    final tile = find.byKey(const Key('camera.${DemoNest.doorId}'));
    await waitFor(tester, tile, timeout: const Duration(seconds: 30));
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_05_cameras');
    await tapOn(tester, tile);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoOn')));
    await shot(tester, 'app_06_first_view_sheet');
    result('the first live view asked: Video through Google');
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
