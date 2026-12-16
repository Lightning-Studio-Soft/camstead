import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/links/incoming_links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// The desktop app against a real hub (ADR 0109): the hub already has an
/// owner; its `camstead-hub pair` link (PAIR_URI) arrives as a camstead://
/// link does and is prefilled on Pair, which waits for a click (never sent
/// by itself, since the 2026-11 security hardening); the test clicks Pair,
/// the app asks to join and waits, the host
/// (`docs/qa/2026-10-26-desktop-clients/linux/real_hub.sh`) approves it as
/// a member with curl as the owner, then the app watches CAMERA live (a
/// test pattern behind the fake ONVIF camera). No real camera.
const pairUri = String.fromEnvironment('PAIR_URI');
const camera = String.fromEnvironment('CAMERA', defaultValue: 'QA pattern');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'a computer asks to join, is let in and watches live',
    timeout: const Timeout(Duration(minutes: 8)),
    (tester) async {
      expect(pairUri, startsWith('camstead://pair?'));
      await launchApp(tester);
      final caps = PlatformCaps.current;
      debugPrint('CAMSTEAD_RESULT platform ${caps.os.name} ${caps.deviceKind}');
      final sessions = GetIt.I<HubSessions>();
      if (sessions.isDemo) await sessions.leaveDemo();

      // The link as the browser hands it over (IncomingLinks' route).
      final route = IncomingLinks.routeFor(Uri.parse(pairUri))!;
      GetIt.I<GoRouter>().go(route);
      await waitFor(tester, find.byKey(const Key('pair.submit')));
      await tester.tap(find.byKey(const Key('pair.submit')).first);
      await waitFor(
        tester,
        find.byKey(const Key('pair.waiting')),
        timeout: const Duration(seconds: 30),
      );
      debugPrint('CAMSTEAD_STEP waiting');
      await shot(tester, '01_waiting');

      final asked = DateTime.now();
      await waitFor(
        tester,
        find.byKey(const Key('pair.open')),
        timeout: const Duration(minutes: 3),
      );
      debugPrint(
        'CAMSTEAD_RESULT let in after '
        '${DateTime.now().difference(asked).inSeconds} s',
      );
      expect(sessions.active, isA<RealHubRepository>());
      final me = (await sessions.require.currentDevice()).valueOrNull;
      debugPrint(
        'CAMSTEAD_RESULT this device: ${me?.name} · ${me?.platform} · '
        '${me?.role.name}',
      );
      await shot(tester, '02_approved');

      await tester.tap(find.byKey(const Key('pair.open')));
      await finishAwaySetup(tester);
      await waitFor(
        tester,
        find.textContaining(camera),
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 4));
      await shot(tester, '03_cameras');

      final cams = (await sessions.require.cameras()).valueOrNull ?? const [];
      debugPrint(
        'CAMSTEAD_RESULT cameras: '
        '${cams.map((c) => '${c.name} ${c.status.name}').join(', ')}',
      );
      await tester.tap(find.textContaining(camera).first);
      final liveStart = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 30),
      );
      debugPrint(
        'CAMSTEAD_RESULT first frame (sub) in '
        '${DateTime.now().difference(liveStart).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 5));
      await shot(tester, '04_live');
      expect(find.text('Live · Standard'), findsOneWidget);
      debugPrint('CAMSTEAD_RESULT still live after 5 s');
    },
  );
}
