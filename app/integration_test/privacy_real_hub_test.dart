import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Against a real hub with a privacy-capable camera: pair with PAIR_URI, open
/// live video, switch privacy mode on (the hub closes the viewer), then off
/// from the panel and wait for video again. Leaves privacy off and unpairs
/// itself. No screenshots: these are real frames.
///
/// ```sh
/// tool/capture_shots.sh emulator-5556 build/privacy-real \
///   integration_test/privacy_real_hub_test.dart --dart-define=PAIR_URI='camstead://pair?...'
/// ```
const pairUri = String.fromEnvironment('PAIR_URI');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('real hub: privacy mode on and off from live view', (
    tester,
  ) async {
    expect(pairUri, startsWith('camstead://pair?'), reason: 'pass PAIR_URI');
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
      timeout: const Duration(seconds: 30),
    );
    final hub = sessions.require;
    addTearDown(() async {
      final devices = (await hub.devices()).valueOrNull ?? const [];
      for (final d in devices.where((d) => d.current)) {
        await hub.removeDevice(d.id);
      }
    });

    await tester.tap(find.byKey(const Key('pair.open')));
    await finishAwaySetup(tester);
    final cams = (await hub.cameras()).valueOrNull ?? const [];
    final camera = cams.firstWhere(
      (c) => c.capabilities.privacy && c.isOnline,
      orElse: () => fail('no online camera with privacy mode'),
    );
    addTearDown(() async {
      if ((await hub.camera(camera.id)).valueOrNull?.isPrivate ?? false) {
        await hub.setPrivacy(camera.id, on: false);
      }
    });
    final tile = find.byKey(Key('camera.${camera.id}'));
    await waitFor(tester, tile);
    await tester.tap(tile);
    var start = DateTime.now();
    await waitFor(
      tester,
      find.text('Live · Standard'),
      timeout: const Duration(seconds: 30),
    );
    debugPrint(
      'CAMSTEAD_RESULT first frame ${DateTime.now().difference(start).inMilliseconds} ms',
    );

    final privacy = find.byKey(const Key('live.privacy'));
    await tester.ensureVisible(privacy);
    start = DateTime.now();
    await tester.tap(privacy);
    final panel = find.byKey(const Key('live.privacyPanel'));
    await waitFor(tester, panel);
    debugPrint(
      'CAMSTEAD_RESULT privacy on, panel after ${DateTime.now().difference(start).inMilliseconds} ms',
    );
    expect(
      (await hub.snapshot(camera.id)).failureOrNull?.code,
      'privacy',
      reason: 'no pictures while the camera sleeps',
    );
    await pumpFor(tester, const Duration(seconds: 3));

    await tester.ensureVisible(panel);
    start = DateTime.now();
    await tester.tap(find.byKey(const Key('live.privacyOff')));
    await waitFor(
      tester,
      find.text('Live · Standard'),
      timeout: const Duration(seconds: 30),
    );
    debugPrint(
      'CAMSTEAD_RESULT privacy off, video after ${DateTime.now().difference(start).inMilliseconds} ms',
    );
  });
}
