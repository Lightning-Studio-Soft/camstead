import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Access requests against a real hub (ADR 0107): the hub already has an
/// owner, and this phone scans its console code (PAIR_URI, from
/// `camstead-hub pair`). It waits for approval; the host
/// (`docs/qa/2026-10-26-pair-requests/pair_request_qa.sh`) denies the
/// first request and approves the second as a viewer, with curl as the
/// owner. Between the two the app is started again: the waiting request
/// comes back by itself.
///
/// ```sh
/// tool/capture_shots.sh emulator-5640 <out> integration_test/pair_request_test.dart \
///   --dart-define=PAIR_URI='camstead://pair?...'
/// ```
const pairUri = String.fromEnvironment('PAIR_URI');

void step(String s) => debugPrint('CAMSTEAD_STEP $s');

Future<void> pasteLink(WidgetTester tester) async {
  await waitFor(tester, find.byKey(const Key('pair.paste')));
  // Scan again cross-fades the screen: wait for it to settle.
  await pumpFor(tester, const Duration(seconds: 1));
  await tester.tap(find.byKey(const Key('pair.paste')));
  await waitFor(tester, find.byKey(const Key('pair.link')));
  // The sheet slides in: tap its button once it's there.
  await pumpFor(tester, const Duration(seconds: 1));
  await tester.enterText(find.byKey(const Key('pair.link')), pairUri);
  await pumpFor(tester, const Duration(milliseconds: 500));
  await tester.tap(find.byKey(const Key('pair.submit')));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'a phone asks, is declined, asks again and is let in',
    timeout: const Timeout(Duration(minutes: 10)),
    (tester) async {
      expect(
        pairUri,
        startsWith('camstead://pair?'),
        reason: 'pass --dart-define=PAIR_URI',
      );
      await launchApp(tester);
      final sessions = GetIt.I<HubSessions>();
      if (sessions.isDemo) await sessions.leaveDemo();
      expect(sessions.hasHub, isFalse, reason: 'a fresh install');
      GetIt.I<GoRouter>().go(AppRoutes.pair);

      // 1. It asks; the owner says no.
      await pasteLink(tester);
      await waitFor(tester, find.byKey(const Key('pair.waiting')));
      step('waiting 1');
      await shot(tester, '01_waiting');
      await waitFor(
        tester,
        find.text('Request declined'),
        timeout: const Duration(minutes: 2),
      );
      await shot(tester, '02_declined');
      expect(find.byKey(const Key('pair.retry')), findsNothing);
      expect(await GetIt.I<PairingRepository>().pending(), isNull);

      // 2. It asks again, and the app is closed while it waits.
      await tester.tap(find.byKey(const Key('pair.scanAgain')));
      await pasteLink(tester);
      await waitFor(tester, find.byKey(const Key('pair.waiting')));
      final pending = await GetIt.I<PairingRepository>().pending();
      expect(pending, isNotNull, reason: 'kept for the next launch');
      debugPrint('CAMSTEAD_RESULT request ${pending!.requestId}');

      // A new launch with no hub opens the pair screen, waiting again.
      await launchApp(tester);
      await waitFor(tester, find.byKey(const Key('pair.waiting')));
      step('waiting 2');
      await shot(tester, '03_waiting_again');

      // 3. The owner lets it in as a viewer: paired with its own token.
      await waitFor(
        tester,
        find.byKey(const Key('pair.open')),
        timeout: const Duration(minutes: 2),
      );
      await shot(tester, '04_approved');
      final hub = GetIt.I<HubSessions>().activeHub!;
      expect(hub.role, HubRole.viewer);
      final me =
          (await GetIt.I<HubSessions>().require.currentDevice()).valueOrNull;
      expect(me?.role, HubRole.viewer, reason: 'its token works');
      debugPrint('CAMSTEAD_RESULT approved as ${me?.role.name} (${me?.id})');
      expect(await GetIt.I<PairingRepository>().pending(), isNull);

      // A viewer's Settings → Hub.
      GetIt.I<GoRouter>().go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 2));
      GetIt.I<GoRouter>().push<void>(SettingsPaths.hub).ignore();
      await waitFor(tester, find.text('Viewer'));
      await shot(tester, '05_viewer');
    },
  );
}
