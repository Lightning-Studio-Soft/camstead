import 'dart:async';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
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

/// Phase 2e (ADR 0014) with the real app: a fresh hub, its owner's first
/// setup ("Away from home" preselects Camstead cloud), then live video from
/// "away" through the deployed cloud (the dev stack stands in for
/// mycamstead.com until the domain is registered). Driven by
/// `docs/qa/2026-10-09-cloud-default/cloud_qa.sh`: the hub runs with
/// `--hosted-cloud-url <dev ApiUrl>` and an RTSP test-pattern camera, and at
/// `CAMSTEAD_STEP block_lan` the script blocks the hub's API port inside the
/// emulator, so the app can only go through the cloud.
const pairUri = String.fromEnvironment('PAIR_URI');
const cameraUrl = String.fromEnvironment(
  'CAMERA_URL',
  defaultValue: 'rtsp://127.0.0.1:8554/qa',
);

void step(String s) => debugPrint('CAMSTEAD_STEP $s');
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

Future<T> until<T>(
  WidgetTester tester,
  String what,
  Future<T?> Function() probe, {
  Duration timeout = const Duration(seconds: 60),
}) async {
  final end = DateTime.now().add(timeout);
  while (true) {
    final v = await probe();
    if (v != null) return v;
    if (DateTime.now().isAfter(end)) fail('timed out: $what');
    await pumpFor(tester, const Duration(milliseconds: 500));
  }
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'a fresh hub: Camstead cloud in setup, then live video from away',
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
      expect(repo.role, HubRole.owner, reason: 'a fresh hub');
      addTearDown(() async {
        final id = sessions.activeHub?.deviceId;
        if (id != null) await sessions.require.removeDevice(id);
      });

      // 1. First setup: away access, Camstead cloud preselected.
      await tester.tap(find.byKey(const Key('pair.open')));
      await waitFor(tester, find.byKey(const Key('away.continue')));
      await pumpFor(tester, const Duration(seconds: 1));
      final camstead = find.descendant(
        of: find.byKey(const Key('away.camstead')),
        matching: find.byIcon(CsIconsFill.checkCircle),
      );
      expect(camstead, findsOneWidget, reason: 'preselected');
      await shot(tester, 'cloud_01_setup');
      final chose = DateTime.now();
      await tester.tap(find.byKey(const Key('away.continue')));
      await until(tester, 'cameras', () async {
        return find.byKey(const Key('away.continue')).evaluate().isEmpty
            ? true
            : null;
      });
      final online = await until(
        tester,
        'hub online through the cloud',
        () async {
          final s = (await repo.cloudSettings()).valueOrNull;
          return s?.status == CloudStatus.online ? s : null;
        },
      );
      result(
        'hub online through Camstead cloud '
        '${DateTime.now().difference(chose).inMilliseconds} ms after Continue '
        '(${Uri.parse(online.url!).host})',
      );

      // A camera (test pattern over RTSP, no real home).
      final added = await repo.addCamera(
        const AddCameraRequest(
          host: '',
          username: 'qa',
          password: 'test-pattern',
          name: 'Test pattern',
          brand: 'rtsp',
          mainUrl: cameraUrl,
          subUrl: cameraUrl,
        ),
      );
      expect(added.isOk, isTrue, reason: '${added.failureOrNull}');
      await until(tester, 'camera online', () async {
        final cams = (await repo.cameras()).valueOrNull ?? const [];
        return cams.any((c) => c.isOnline) ? true : null;
      });

      router.go(AppRoutes.settings);
      await pumpFor(tester, const Duration(milliseconds: 500));
      unawaited(router.push(SettingsPaths.hub));
      await waitFor(tester, find.byKey(const Key('hub.away')));
      expect(
        tester.widget<CsRow>(find.byKey(const Key('hub.away'))).value,
        'Camstead cloud',
      );
      await shot(tester, 'cloud_02_hub');

      // 2. Away: the hub's API port is blocked inside the emulator.
      step('block_lan');
      final port = repo.address.port;
      await until(tester, 'home network blocked', () async {
        try {
          final s = await Socket.connect(
            repo.address.host,
            port,
            timeout: const Duration(seconds: 2),
          );
          s.destroy();
          return null;
        } on Object {
          return true;
        }
      }, timeout: const Duration(minutes: 2));
      final away = DateTime.now();
      repo.nudge();
      await until(tester, 'online through the cloud', () async {
        return repo.link == HubLink.online && repo.route == HubRoute.relay
            ? true
            : null;
      }, timeout: const Duration(seconds: 90));
      result(
        'phone online through Camstead cloud in '
        '${DateTime.now().difference(away).inMilliseconds} ms '
        '(${repo.rendezvous?.host})',
      );

      router.go(AppRoutes.cameras);
      await waitFor(tester, find.textContaining('Test pattern'));
      await pumpFor(tester, const Duration(seconds: 2));
      await tester.tap(find.textContaining('Test pattern').first);
      final liveStart = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 45),
      );
      result(
        'live from away: first frame in '
        '${DateTime.now().difference(liveStart).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, 'cloud_03_live_away');
      await tester.tap(find.byKey(const Key('live.back')).hitTestable());
      await pumpFor(tester, const Duration(seconds: 1));
      step('done');
    },
  );
}
