import 'dart:async';

import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// "Use as hub" on and off again (ADR 0018), Android. On 2026-10-13 the
/// grid once stayed "Hub out of reach" for over 30 s after Turn off, with
/// the hub answering on loopback; a cold start fixed it. Each cycle here
/// turns it on (away access through the helper at `RENDEZVOUS_URL`, as an
/// owner would choose), then off, and times how long the app's own link to
/// its hub takes to come back. Run by
/// docs/qa/2026-10-13-use-as-hub-off/off_qa.sh.
const _rtsp = String.fromEnvironment('RTSP_URL');
const _cycles = int.fromEnvironment('CYCLES', defaultValue: 3);

/// Back online within this after the hub restarted, or it's the bug.
const _limit = Duration(seconds: 5);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('turning Use as hub off keeps the phone online', (tester) async {
    expect(_rtsp, isNotEmpty, reason: 'RTSP_URL');
    await launchApp(tester, env: Env.fromDefines());
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester, env: Env.fromDefines());
    }
    final phone = GetIt.I<PhoneHub>();
    final sessions = GetIt.I<HubSessions>();
    expect(phone.canBeHome, isTrue);

    // This phone only, with one camera.
    await waitFor(tester, find.byKey(const Key('welcome.start')));
    await tester.tap(find.byKey(const Key('welcome.start')));
    await waitFor(tester, find.byKey(const Key('add.address')));
    await tester.ensureVisible(find.byKey(const Key('add.other')));
    await tester.tap(find.byKey(const Key('add.other')));
    // Other camera lists brands first (ADR 0052); a link is one tap more.
    await waitFor(tester, find.byKey(const Key('add.paste')));
    await tapOn(tester, find.byKey(const Key('add.paste')));
    await waitFor(tester, find.byKey(const Key('add.rtspMain')));
    await tester.enterText(find.byKey(const Key('add.rtspMain')), _rtsp);
    await tester.enterText(find.byKey(const Key('add.rtspName')), 'Garden');
    await tester.ensureVisible(find.byKey(const Key('add.rtspSubmit')));
    await tester.tap(find.byKey(const Key('add.rtspSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    await tester.tap(find.byKey(const Key('add.done')));
    await pumpFor(tester, const Duration(seconds: 2));
    await waitUntil(
      tester,
      'the phone hub online',
      () => sessions.require.link == HubLink.online,
    );

    unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
    await waitFor(tester, find.byKey(const Key('hub.useAsHub')));
    await pumpFor(tester, const Duration(seconds: 1));

    final slow = <String>[];
    for (var cycle = 1; cycle <= _cycles; cycle++) {
      // On. The first time, the owner chooses Camstead cloud (the helper)
      // for away access, so the app learns a helper for its own hub.
      await tapOn(tester, find.byKey(const Key('hub.useAsHub')));
      await tapOn(tester, find.byKey(const Key('hub.confirmUseAsHub')));
      if (cycle == 1) {
        await waitFor(
          tester,
          find.byKey(const Key('away.save')),
          timeout: const Duration(seconds: 30),
        );
        await pumpFor(tester, const Duration(seconds: 1));
        await tester.tap(find.byKey(const Key('away.camstead')));
        await pumpFor(tester, const Duration(milliseconds: 500));
        await tester.tap(find.byKey(const Key('away.save')));
        await pumpFor(tester, const Duration(seconds: 3));
        GetIt.I<GoRouter>().pop();
      }
      await waitFor(
        tester,
        find.byKey(const Key('hub.battery')),
        timeout: const Duration(seconds: 30),
      );
      await waitUntil(
        tester,
        'online as the hub of the home',
        () => sessions.require.link == HubLink.online,
        timeout: const Duration(seconds: 60),
      );
      await pumpFor(tester, const Duration(seconds: 3));

      // Off: the same hub restarts as this phone's only.
      final hub = sessions.require;
      var dropped = false;
      final sub = hub.updates.listen((u) {
        if (u is LinkChanged && u.link != HubLink.online) dropped = true;
      });
      await tapOn(tester, find.byKey(const Key('hub.useAsHub')));
      final tapped = DateTime.now();
      await tester.tap(find.byKey(const Key('hub.confirmUseAsHub')));
      await waitUntil(
        tester,
        'the hub restarted',
        () =>
            !phone.home &&
            find.byKey(const Key('hub.battery')).evaluate().isEmpty,
        timeout: const Duration(seconds: 30),
      );
      final restarted = DateTime.now().difference(tapped);
      var back = Duration.zero;
      final online = DateTime.now();
      final end = online.add(const Duration(seconds: 90));
      while (hub.link != HubLink.online && DateTime.now().isBefore(end)) {
        await tester.pump(const Duration(milliseconds: 100));
        await Future<void>.delayed(const Duration(milliseconds: 100));
      }
      back = DateTime.now().difference(online);
      await sub.cancel();
      final line =
          'off $cycle: the hub restarted in ${restarted.inMilliseconds} ms, '
          'online ${back.inMilliseconds} ms later'
          '${dropped ? ' (the link dropped)' : ''}, route ${hub.route.name}'
          '${hub.link == HubLink.online ? '' : ', STILL ${hub.link.name}'}';
      result(line);
      if (hub.link != HubLink.online || back > _limit) slow.add(line);
      await shot(tester, 'off_${cycle}_hub');
    }

    // The camera grid, as the owner would look next.
    GetIt.I<GoRouter>().pop();
    await pumpFor(tester, const Duration(seconds: 2));
    expect(find.text('Hub out of reach'), findsNothing);
    await shot(tester, 'off_grid');
    expect(slow, isEmpty, reason: slow.join('\n'));
  });
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
