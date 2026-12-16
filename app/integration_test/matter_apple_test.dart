import 'dart:convert';

import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/cameras/data/apple_matter.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Add camera → Matter on the iOS Simulator (ADR 0102), no camera and no
/// Matter device anywhere:
/// 1. Phone only: the hub inside the iPhone app has no Matter, so Matter
///    is still listed and says, in one line, that it needs a hub.
/// 2. Apple's sheet for a paired hub: the channel's `pair` with a hub at
///    a TEST-NET address (nothing there) runs
///    `MatterAddDeviceRequest.perform()` for real; the run records what
///    the Simulator does with it (Apple's sheet, or an error) without
///    touching the sheet.
/// 3. Demo mode: "Pair with Apple"; the demo stands in for Apple's sheet
///    and the demo hub adds its Matter doorbell.
/// `tool/capture_shots.sh <simulator> <out> integration_test/matter_apple_test.dart`.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

Future<void> _toMatter(WidgetTester tester) async {
  await tapOn(tester, find.byKey(const Key('add.other')));
  await waitFor(tester, find.byKey(const Key('add.brandSearch')));
  await tester.enterText(find.byKey(const Key('add.brandSearch')), 'matter');
  await tapOn(tester, find.byKey(Key(brandKey('Matter'))));
  await readyUp(tester);
  await waitFor(tester, find.byKey(const Key('add.matterAppleTitle')));
  await pumpFor(tester, const Duration(seconds: 1));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel(PlatformAppleMatter.channelName);

  testWidgets("Phone only on iPhone: Matter needs a hub; then Apple's "
      'sheet for a paired hub', (tester) async {
    await launchApp(tester);
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester);
    }
    result('support=${await channel.invokeMethod<String>('support')}');
    await tapOn(tester, find.byKey(const Key('welcome.start')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 60),
    );
    await _toMatter(tester);
    expect(find.byKey(const Key('add.matterCode')), findsNothing);
    await shot(tester, '01_phone_only_needs_hub');
    final line = find.byKey(const Key('add.matterAppleUnsupported'));
    result(
      line.evaluate().isNotEmpty
          ? 'phone only=${tester.widget<Text>(line).data}'
          : 'phone only=a pair button (the hub library still has Matter?)',
    );
    expect(find.byKey(const Key('add.matterApplePair')), findsNothing);

    // Apple's sheet for a paired hub that isn't there (TEST-NET): made-up
    // values, nothing reachable, so nothing could be commissioned.
    const target = MatterHandoffTarget(
      hubId: 'qa-hub',
      home: 'QA',
      urls: ['https://192.0.2.1:8443'],
      pin: 'qa-pin',
      token: 'qa-token',
      phoneOnly: false,
    );
    final answer = await channel.invokeMethod<String>('pair', {
      'target': jsonEncode(target.toJson()),
    });
    await shot(tester, '02_after_apple_sheet');
    result('pair=${ApplePairing.parse(answer)}');
  });

  testWidgets('demo: the step, and the demo hub adds its doorbell', (
    tester,
  ) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    if (sessions.hasHub) {
      if (sessions.isDemo) await sessions.leaveDemo();
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester);
    }
    await tapOn(tester, find.byKey(const Key('welcome.demo')));
    await waitFor(tester, find.byKey(const Key('camera.${DemoHub.livingId}')));
    await tapOn(tester, find.byKey(const Key('cameras.add')));
    // The demo's network scan lists cameras first: Other camera is further
    // down, not built until it's scrolled to.
    final other = find.byKey(const Key('add.other'));
    for (var i = 0; i < 20 && other.evaluate().isEmpty; i++) {
      await pumpFor(tester, const Duration(milliseconds: 500));
      final list = find.byType(Scrollable);
      if (list.evaluate().isNotEmpty) {
        await tester.drag(list.first, const Offset(0, -300));
      }
    }
    await waitFor(tester, other);
    await _toMatter(tester);
    await shot(tester, '03_demo_pair_with_apple');
    final pair = find.byKey(const Key('add.matterApplePair'));
    if (pair.evaluate().isEmpty) {
      result('demo pair=no button');
      return;
    }
    await tapOn(tester, pair);
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await shot(tester, '04_demo_added');
    result('demo=added');
  });
}
