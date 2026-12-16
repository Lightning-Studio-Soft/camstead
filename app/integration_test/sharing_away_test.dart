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

/// Phase 2c, an invite opened away from home (ADR 0009, signaling.md →
/// "Pairing away from home"): the hub's API port is blocked inside the
/// emulator, so the invite can only pair through the rendezvous of the
/// owner's own helper. Then the viewer watches its one camera through it.
/// Driven by `docs/qa/2026-10-09-sharing/sharing_qa.sh` with `AWAY=1`.
const pairUri = String.fromEnvironment('PAIR_URI');

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('an invite opened away from home pairs through the helper', (
    tester,
  ) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final router = GetIt.I<GoRouter>();
    if (sessions.isDemo) await sessions.leaveDemo();
    router.go(AppRoutes.pair);
    await waitFor(tester, find.byKey(const Key('pair.paste')));
    await tester.tap(find.byKey(const Key('pair.paste')));
    await waitFor(tester, find.byKey(const Key('pair.link')));
    await tester.enterText(find.byKey(const Key('pair.link')), pairUri);
    final start = DateTime.now();
    await tester.tap(find.byKey(const Key('pair.submit')));
    await waitFor(
      tester,
      find.byKey(const Key('pair.open')),
      timeout: const Duration(seconds: 60),
    );
    final repo = sessions.require as RealHubRepository;
    expect(repo.role, HubRole.viewer);
    result(
      'paired through the rendezvous as ${repo.role.name} in '
      '${DateTime.now().difference(start).inMilliseconds} ms',
    );
    await shot(tester, 'sharing_away_01_paired');

    await tester.tap(find.byKey(const Key('pair.open')));
    await waitFor(
      tester,
      find.textContaining('Front'),
      timeout: const Duration(seconds: 60),
    );
    expect(find.textContaining('Garage'), findsNothing);
    expect(repo.route, HubRoute.relay);
    result('the viewer sees Front only, through the helper');
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'sharing_away_02_grid');

    await tester.tap(find.textContaining('Front').first);
    final live = DateTime.now();
    await waitFor(
      tester,
      find.text('Live · Standard'),
      timeout: const Duration(seconds: 60),
    );
    result(
      'live through the helper: first frame in '
      '${DateTime.now().difference(live).inMilliseconds} ms',
    );
    await shot(tester, 'sharing_away_03_live');
    await tester.tap(find.byKey(const Key('live.back')).hitTestable());
    await pumpFor(tester, const Duration(seconds: 1));
    // Leave the hub as the test found it.
    final id = sessions.activeHub?.deviceId;
    if (id != null) await sessions.require.removeDevice(id);
  });
}
