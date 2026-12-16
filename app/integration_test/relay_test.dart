import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Phase 2f (ADR 0015): a phone whose network blocks P2P gets live video
/// through the relay; past the free allowance it gets "Relay limit
/// reached" (not a spinner) and can still switch Home/Away from away;
/// back home, live video works again. Driven by
/// `docs/qa/2026-10-09-relay/relay_qa.sh`: the cloud is the local server
/// with coturn as its TURN provider, and the script blocks the hub's API and
/// media ports inside the emulator (`CAMSTEAD_STEP block`), pushes the home
/// past 1 GB (`limit`) and unblocks (`home`).
const pairUri = String.fromEnvironment('PAIR_URI');

void step(String s) => debugPrint('CAMSTEAD_STEP $s');
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

Future<Duration> until(
  WidgetTester tester,
  String what,
  bool Function() done, {
  Duration timeout = const Duration(seconds: 60),
}) async {
  final start = DateTime.now();
  while (!done()) {
    if (DateTime.now().difference(start) > timeout) fail('timed out: $what');
    await pumpFor(tester, const Duration(milliseconds: 250));
  }
  return DateTime.now().difference(start);
}

/// Asks the script (the owner, the network) to do [what], then gives it
/// time.
Future<void> afterScript(WidgetTester tester, String what) async {
  step(what);
  await pumpFor(tester, const Duration(seconds: 6));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'relay when P2P is blocked; the limit message past 1 GB',
    timeout: const Timeout(Duration(minutes: 10)),
    (tester) async {
      await launchApp(tester);
      final sessions = GetIt.I<HubSessions>();
      final router = GetIt.I<GoRouter>();
      if (sessions.isDemo) await sessions.leaveDemo();
      router.go(AppRoutes.pair);
      await waitFor(tester, find.byKey(const Key('pair.paste')));
      await tester.tap(find.byKey(const Key('pair.paste')));
      await waitFor(tester, find.byKey(const Key('pair.link')));
      await tester.enterText(find.byKey(const Key('pair.link')), pairUri);
      await tester.tap(find.byKey(const Key('pair.submit')));
      await waitFor(
        tester,
        find.byKey(const Key('pair.open')),
        timeout: const Duration(seconds: 40),
      );
      final repo = sessions.require as RealHubRepository;
      addTearDown(() async {
        final id = sessions.activeHub?.deviceId;
        if (id != null) await sessions.require.removeDevice(id);
      });
      await tester.tap(find.byKey(const Key('pair.open')));
      // A member: no away setup (owners only), straight to the cameras.
      await finishAwaySetup(tester);
      await waitFor(
        tester,
        find.textContaining('Test pattern'),
        timeout: const Duration(seconds: 30),
      );

      // 1. Away, on a network that blocks P2P: live video through the relay.
      await afterScript(tester, 'block');
      final away = DateTime.now();
      repo.nudge();
      await until(tester, 'online through the helper', () {
        return repo.link == HubLink.online && repo.route == HubRoute.relay;
      }, timeout: const Duration(seconds: 90));
      expect(repo.relay?.state, RelayState.ok);
      result(
        'away: online through the helper in '
        '${DateTime.now().difference(away).inMilliseconds} ms; relay '
        '${repo.relay?.state.name}',
      );
      await tester.tap(find.textContaining('Test pattern').first);
      final liveAt = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 60),
      );
      result(
        'live through the relay (P2P blocked): first frame in '
        '${DateTime.now().difference(liveAt).inMilliseconds} ms',
      );
      await shot(tester, 'relay_01_live');
      await tester.tap(find.byKey(const Key('live.back')).hitTestable());
      await pumpFor(tester, const Duration(seconds: 1));

      // 2. Past the free allowance: the limit message, controls still work.
      await afterScript(tester, 'limit');
      await tester.tap(find.textContaining('Test pattern').first);
      final limited = await until(
        tester,
        'the limit message',
        () => find.text('Relay limit reached').evaluate().isNotEmpty,
      );
      expect(find.byKey(const Key('live.relayResets')), findsOneWidget);
      expect(find.text('Live · Standard'), findsNothing);
      result('limit: "Relay limit reached" in ${limited.inMilliseconds} ms');
      await shot(tester, 'relay_02_limit');
      await tester.tap(find.byKey(const Key('live.back')).hitTestable());
      await pumpFor(tester, const Duration(seconds: 1));
      final before = (await repo.mode()).valueOrNull?.mode;
      final next = before == HubMode.away ? HubMode.home : HubMode.away;
      final switched = await repo.setMode(next);
      expect(switched.valueOrNull?.mode, next, reason: 'controls still work');
      result('limit: Home/Away still switches from away (${next.name})');
      expect(repo.relay?.state, RelayState.limited);

      // 3. Home again: live video works whatever the relay says.
      await afterScript(tester, 'home');
      repo.nudge();
      await until(tester, 'back on the home network', () {
        return repo.link == HubLink.online && repo.route == HubRoute.lan;
      }, timeout: const Duration(seconds: 90));
      await tester.tap(find.textContaining('Test pattern').first);
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 45),
      );
      result('home: live video while the relay is limited');
      await shot(tester, 'relay_03_home');
      await tester.tap(find.byKey(const Key('live.back')).hitTestable());
      await pumpFor(tester, const Duration(seconds: 1));
      step('done');
    },
  );
}
