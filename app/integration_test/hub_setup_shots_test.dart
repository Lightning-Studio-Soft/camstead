import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/features/hub_setup/data/hub_setup_mail.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Camstead cloud's Email me, without a cloud: it answers as the cloud
/// does for the signed-in demo account (contracts/homes.md §8).
class _DemoMail implements HubSetupMail {
  int calls = 0;

  @override
  Future<Result<String>> emailMe() async {
    calls++;
    await Future<void>.delayed(const Duration(milliseconds: 600));
    return const Ok('s***@example.com');
  }
}

/// Set up a hub (ADR 0103) on a phone, no hub and no cloud: Welcome →
/// Hub setup → On a computer → Email me signed in (the cloud faked, the
/// account a demo address) and signed out (the phone's own mail draft, or
/// its share sheet without a mail app) → back to Pair hub.
/// `tool/capture_shots.sh emulator-5668 OUT integration_test/hub_setup_shots_test.dart`
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('hub setup journey', (tester) async {
    await launchApp(tester);
    final mail = _DemoMail();
    var signedIn = true;
    GetIt.I
      ..unregister<HubSetupMail>()
      ..registerSingleton<HubSetupMail>(mail)
      ..unregister<HubSetupAccount>()
      ..registerSingleton<HubSetupAccount>(
        HubSetupAccount(() => signedIn ? 'sam@example.com' : null),
      );
    final drafts = <Uri>[];
    final open = Links.externalOpener;
    Links.externalOpener = (uri) async {
      final ok = await open(uri);
      if (uri.scheme == 'mailto') drafts.add(uri);
      debugPrint('CAMSTEAD_RESULT mail draft opened: $ok');
      return ok;
    };
    addTearDown(() => Links.externalOpener = open);

    await waitFor(tester, find.byKey(const Key('welcome.start')));
    await shot(tester, '01_welcome');

    // On a phone that runs the hub, Get started is This phone: Set up a
    // hub opens from Cameras' away card instead (2026-12-04).
    unawaited(GetIt.I<GoRouter>().push(HubSetupPaths.root));
    await waitFor(tester, find.byKey(const Key('hubSetup.computer')));
    await shot(tester, '02_set_up_a_hub');

    await tapOn(tester, find.byKey(const Key('hubSetup.computer')));
    await waitFor(tester, find.byKey(const Key('hubSetup.emailMe')));
    await shot(tester, '03_guide_computer');

    await tapOn(tester, find.byKey(const Key('hubSetup.emailMe')));
    await waitFor(tester, find.text('Sent to s***@example.com'));
    expect(mail.calls, 1);
    expect(drafts, isEmpty);
    debugPrint(
      'CAMSTEAD_RESULT signed in: cloud asked ${mail.calls}x, no draft',
    );
    await shot(tester, '04_email_me_sent', before: const Duration(seconds: 1));

    // Signed out: the page opens again and says what Email me does now.
    signedIn = false;
    await tester.pageBack();
    await pumpFor(tester, const Duration(seconds: 2));
    unawaited(GetIt.I<GoRouter>().push(HubSetupPaths.root));
    await waitFor(tester, find.byKey(const Key('hubSetup.emailMe')));
    await shot(tester, '05_guide_signed_out');

    // The mail app (or the share sheet) comes over the app, and a
    // backgrounded app draws no frames: wait in real time, shoot, BACK.
    await tester.tap(find.byKey(const Key('hubSetup.emailMe')).hitTestable());
    await coveredShot('06_email_me_mail_app');
    await pumpFor(tester, const Duration(seconds: 2));
    expect(mail.calls, 1);
    expect(drafts.single.toString(), contains('Set%20up%20your%20Camstead'));
    debugPrint('CAMSTEAD_RESULT signed out: cloud asked ${mail.calls}x in all');

    // A mail app that let go at once left BACK to close this page: open it
    // again.
    if (find.byKey(const Key('hubSetup.share')).evaluate().isEmpty) {
      unawaited(GetIt.I<GoRouter>().push(HubSetupPaths.root));
      await waitFor(tester, find.byKey(const Key('hubSetup.share')));
    }

    // Share: the system share sheet, the subject for mail apps.
    if (find.byKey(const Key('hubSetup.share')).evaluate().isNotEmpty) {
      await tester.ensureVisible(find.byKey(const Key('hubSetup.share')));
      await pumpFor(tester, const Duration(milliseconds: 300));
      await tester.tap(find.byKey(const Key('hubSetup.share')).hitTestable());
      await coveredShot('07_share_sheet');
      await pumpFor(tester, const Duration(seconds: 2));
    }

    // Back to Set up a hub (BACK may have closed this page itself when
    // nothing covered the app).
    if (find.byKey(const Key('hubSetup.emailMe')).evaluate().isNotEmpty) {
      await tester.pageBack();
      await pumpFor(tester, const Duration(seconds: 2));
    }
    if (find.byKey(const Key('hubSetup.pair')).evaluate().isEmpty) {
      unawaited(GetIt.I<GoRouter>().push(HubSetupPaths.root));
      await waitFor(tester, find.byKey(const Key('hubSetup.pair')));
    }
    await tapOn(tester, find.byKey(const Key('hubSetup.pair')));
    await waitFor(tester, find.text('Pair your hub'));
    await shot(tester, '08_pair_hub');
  });
}

/// Another app's screen over this one (a mail app, the share sheet): the
/// app draws no frames meanwhile, so no pumping. Shoots it, presses BACK
/// (tool/capture_shots.sh), and waits for the app to come back.
Future<void> coveredShot(String name) async {
  await Future<void>.delayed(const Duration(seconds: 5));
  debugPrint('CAMSTEAD_SHOT $name');
  await Future<void>.delayed(const Duration(seconds: 3));
  debugPrint('CAMSTEAD_KEY 4');
  await Future<void>.delayed(const Duration(seconds: 3));
}
