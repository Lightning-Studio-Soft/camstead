import 'dart:async';
import 'dart:io';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Away from home without Camstead's servers (phase 2b), with the real app
/// against a real hub and the self-hosted helper. Driven by
/// `docs/qa/2026-10-09-away-access/away_qa.sh`, which blocks the hub inside
/// this emulator with iptables (the app has no test switches):
///
/// 1. **VPN.** The hub's API answers only on VPN_HOST (10.0.2.2 stands in for
///    a Tailscale address the hub advertises). The app pairs, connects
///    directly, learns the hub's helper and TURN credentials, and says "Your
///    VPN".
/// 2. **Helper.** At `CAMSTEAD_STEP block_vpn` the script blocks VPN_HOST and
///    the hub's video port too. The app reconnects through the helper the
///    hub named (none is built in), and live video can only flow through
///    TURN.
///
/// Live frames of the test camera are never captured; only Settings
/// screens are.
const pairUri = String.fromEnvironment('PAIR_URI');
const vpnHost = String.fromEnvironment('VPN_HOST', defaultValue: '10.0.2.2');
const camera = String.fromEnvironment('CAMERA', defaultValue: 'Living Room');

void step(String s) => debugPrint('CAMSTEAD_STEP $s');
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

Future<void> until(
  WidgetTester tester,
  String what,
  bool Function() done, {
  Duration timeout = const Duration(seconds: 60),
}) async {
  final end = DateTime.now().add(timeout);
  while (!done()) {
    if (DateTime.now().isAfter(end)) fail('timed out: $what');
    await pumpFor(tester, const Duration(milliseconds: 300));
  }
}

String rowValue(WidgetTester tester, String key) =>
    tester.widget<CsRow>(find.byKey(Key(key))).value ?? '';

String rowTitle(WidgetTester tester, String key) =>
    tester.widget<CsRow>(find.byKey(Key(key))).title;

/// Opens the camera and waits for its first frame; returns milliseconds.
Future<int> firstFrame(WidgetTester tester) async {
  GetIt.I<GoRouter>().go(AppRoutes.cameras);
  await waitFor(tester, find.textContaining(camera));
  await pumpFor(tester, const Duration(seconds: 2));
  await tester.tap(find.textContaining(camera).first);
  final start = DateTime.now();
  await waitFor(
    tester,
    find.text('Live · Standard'),
    timeout: const Duration(seconds: 45),
  );
  final ms = DateTime.now().difference(start).inMilliseconds;
  await pumpFor(tester, const Duration(seconds: 3));
  await tester.tap(find.byKey(const Key('live.back')).hitTestable());
  await pumpFor(tester, const Duration(seconds: 1));
  return ms;
}

Future<void> hubSettings(WidgetTester tester, String shotName) async {
  final router = GetIt.I<GoRouter>()..go(AppRoutes.settings);
  await pumpFor(tester, const Duration(milliseconds: 500));
  unawaited(router.push(SettingsPaths.hub));
  await waitFor(tester, find.byKey(const Key('hub.status')));
  await shot(tester, shotName);
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'away from home: the VPN, then the self-hosted helper',
    timeout: const Timeout(Duration(minutes: 10)),
    (tester) async {
      expect(pairUri, contains('&x='), reason: 'the hub must advertise a VPN');
      await launchApp(tester);
      final sessions = GetIt.I<HubSessions>();
      if (sessions.isDemo) await sessions.leaveDemo();
      GetIt.I<GoRouter>().go(AppRoutes.pair);
      await waitFor(tester, find.byKey(const Key('pair.paste')));
      await tester.tap(find.byKey(const Key('pair.paste')));
      await waitFor(tester, find.byKey(const Key('pair.link')));
      await tester.enterText(find.byKey(const Key('pair.link')), pairUri);
      final pairStart = DateTime.now();
      await tester.tap(find.byKey(const Key('pair.submit')));
      await waitFor(
        tester,
        find.byKey(const Key('pair.open')),
        timeout: const Duration(seconds: 40),
      );
      result(
        'paired over the VPN in '
        '${DateTime.now().difference(pairStart).inMilliseconds} ms',
      );
      final repo = sessions.require as RealHubRepository;
      addTearDown(() async {
        // Only the device this run paired; through whatever route works.
        final id = sessions.activeHub?.deviceId;
        if (id != null) await sessions.require.removeDevice(id);
      });
      await tester.tap(find.byKey(const Key('pair.open')));
      await finishAwaySetup(tester);

      // 1. The VPN.
      await until(tester, 'online over the VPN', () {
        return repo.link == HubLink.online && repo.route == HubRoute.vpn;
      });
      expect(repo.address.host, vpnHost);
      await until(
        tester,
        'helper learned from the hub',
        () => repo.pairedHub.helperUrl != null,
      );
      await until(
        tester,
        'TURN credentials fetched',
        () => repo.remoteIceServers.any(
          (s) => s['username'] != null && s['credential'] != null,
        ),
      );
      result(
        'vpn: ${repo.address}, helper ${Uri.parse(repo.pairedHub.helperUrl!).host}, '
        'TURN ${repo.remoteIceServers.where((s) => s['username'] != null).length} server(s)',
      );
      await hubSettings(tester, 'away_01_hub_vpn');
      expect(rowTitle(tester, 'hub.status'), 'Connected through VPN');
      expect(rowValue(tester, 'hub.away'), 'VPN + helper');
      final cams = (await repo.cameras()).valueOrNull ?? const [];
      final online = cams.any((c) => c.isOnline && c.name.contains(camera));
      result(
        'cameras: ${cams.map((c) => '${c.name} ${c.status.name}').join(', ')}',
      );
      if (const bool.fromEnvironment('REQUIRE_VIDEO')) {
        expect(online, isTrue, reason: 'live video must not be skipped');
      }
      if (online) {
        result('vpn live: first frame in ${await firstFrame(tester)} ms');
      }

      // 2. The helper: the script blocks the VPN address and the video port.
      step('block_vpn');
      final blocked = DateTime.now().add(const Duration(minutes: 2));
      while (true) {
        try {
          final s = await Socket.connect(
            vpnHost,
            repo.address.port,
            timeout: const Duration(seconds: 2),
          );
          s.destroy();
        } on SocketException {
          break;
        } on OSError {
          break;
        }
        if (DateTime.now().isAfter(blocked)) fail('the VPN was never blocked');
        await pumpFor(tester, const Duration(seconds: 1));
      }
      final helperStart = DateTime.now();
      repo.nudge();
      await until(
        tester,
        'online through the helper',
        () => repo.link == HubLink.online && repo.route == HubRoute.relay,
        timeout: const Duration(seconds: 90),
      );
      result(
        'helper: online in '
        '${DateTime.now().difference(helperStart).inMilliseconds} ms '
        'through ${repo.rendezvous?.host}:${repo.rendezvous?.port}',
      );
      await hubSettings(tester, 'away_02_hub_helper');
      expect(rowTitle(tester, 'hub.status'), 'Connected away from home');
      if (online) {
        result(
          'helper live (TURN): first frame in ${await firstFrame(tester)} ms',
        );
      }
      step('done');
    },
  );
}
