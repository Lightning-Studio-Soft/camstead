import 'package:camstead/core/hub/demo_xprotect.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Milestone XProtect (ADR 0098), in demo mode: Add camera → Other camera
/// → Milestone → the server's form (the XProtect user and its Windows
/// hint) → a wrong password refused → a Windows user's cameras (the
/// disabled one out of reach) → Front door added; a basic user's add then
/// shows it added and offers Driveway; then the cameras and Front door's
/// live view. Demo data only: no XProtect server.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

String _id(int n) =>
    '0192a8f0-0000-7000-8000-${(DemoXprotect.firstId + n).toRadixString(16).padLeft(12, '0')}';

Future<void> toMilestone(WidgetTester tester) async {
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
  await tester.enterText(find.byKey(const Key('add.brandSearch')), 'xprot');
  // Its alias's row: XProtect opens Milestone's lines.
  await waitFor(tester, find.byKey(Key(brandKey('XProtect'))));
  await tapOn(tester, find.byKey(Key(brandKey('XProtect'))));
  await readyUp(tester);
  await waitFor(tester, find.byKey(const Key('add.presetSubmit')));
}

Future<void> fill(WidgetTester tester, String user, String password) async {
  await tester.enterText(
    find.byKey(const Key('add.presetAddress')),
    '192.168.1.20',
  );
  await tester.enterText(find.byKey(const Key('add.presetUser')), user);
  await tester.enterText(find.byKey(const Key('add.presetPassword')), password);
  FocusManager.instance.primaryFocus?.unfocus();
  await pumpFor(tester, const Duration(milliseconds: 500));
}

Future<void> submit(WidgetTester tester) async {
  await reveal(tester, find.byKey(const Key('add.presetSubmit')));
  await tapOn(tester, find.byKey(const Key('add.presetSubmit')));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets("an XProtect system's cameras through Other camera", (
    tester,
  ) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- the server's form, in its own words
    await toMilestone(tester);
    expect(find.text('Server address'), findsOneWidget);
    expect(find.text('XProtect user'), findsOneWidget);
    expect(find.text(r'A Windows user as DOMAIN\name'), findsOneWidget);
    await fill(tester, 'viewer', 'wrong');
    await shot(tester, '01_xprotect_form');
    result("XProtect's form: the server, an XProtect user, a Windows hint");
    await submit(tester);
    await waitFor(tester, find.byKey(const Key('add.presetPassword')));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, '02_xprotect_refused');
    result('a wrong password refused under the password field');

    // ---- a Windows user: its cameras; Front door alone
    await fill(tester, r'CORP\anna', 'demo-windows');
    await submit(tester);
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await tapOn(tester, find.byKey(const Key('add.channel.1')));
    await shot(tester, '03_xprotect_cameras');
    result(
      r"a Windows user (CORP\anna): XProtect's cameras as channels, the "
      'disabled Back yard out of reach; Front door chosen',
    );
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await shot(tester, '04_xprotect_added');
    result('Front door added');
    await tapOn(tester, find.byKey(const Key('add.done')));
    await pumpFor(tester, const Duration(seconds: 1));

    // ---- a basic user on the same server: Front door already there
    await toMilestone(tester);
    await fill(tester, 'viewer', 'demo-xprotect');
    await submit(tester);
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, '05_xprotect_basic_user');
    result('a basic user: Front door shown as added, Driveway offered');
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.done')));
    await pumpFor(tester, const Duration(seconds: 1));
    result('Driveway added');

    // ---- the cameras, then Front door's live view
    await scrollToTop(tester);
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, '06_cameras');
    final door = find.byKey(Key('camera.${_id(0)}'));
    await reveal(tester, door);
    await tapOn(tester, door);
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, '07_front_door_live');
    result("Front door's live view plays");
    await tapOn(tester, find.byKey(const Key('live.back')));
  });
}
