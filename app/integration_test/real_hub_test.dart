import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:camstead/features/history/presentation/screens/clip_player_screen.dart';
import 'package:camstead/features/live/data/webrtc_live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Against a real hub on the LAN: pair with the link in PAIR_URI (from
/// `cd hub && make pair`), see the cameras, open live video (WebRTC), switch
/// to HD, nudge PTZ and back, then History: play a clip, save and unsave it,
/// trim a copy (deleted again). Never the siren.
///
/// `make pair` pairs only a hub's first device: on a hub that has an owner,
/// PAIR_URI is an invite (the owner's Share, or `POST /v1/pairing-codes`
/// with the owner's token: a member).
///
/// ```sh
/// tool/capture_shots.sh emulator-5556 build/real integration_test/real_hub_test.dart \
///   --dart-define=PAIR_URI='camstead://pair?...'
/// ```
const pairUri = String.fromEnvironment('PAIR_URI');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('real hub: pair, live, HD, PTZ, history, clip', (tester) async {
    expect(
      pairUri,
      startsWith('camstead://pair?'),
      reason: 'pass --dart-define=PAIR_URI',
    );
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final router = GetIt.I<GoRouter>();
    if (sessions.isDemo) await sessions.leaveDemo();
    router.go(AppRoutes.pair);
    await waitFor(tester, find.byKey(const Key('pair.paste')));

    await tester.tap(find.byKey(const Key('pair.paste')));
    await waitFor(tester, find.byKey(const Key('pair.link')));
    await tester.enterText(find.byKey(const Key('pair.link')), pairUri);
    final pairStart = DateTime.now();
    await tester.tap(find.byKey(const Key('pair.submit')));
    await waitFor(
      tester,
      find.byKey(const Key('pair.open')),
      timeout: const Duration(seconds: 30),
    );
    debugPrint(
      'CAMSTEAD_RESULT paired in ${DateTime.now().difference(pairStart).inMilliseconds} ms',
    );
    expect(sessions.active, isA<RealHubRepository>());
    await shot(tester, 'real_01_paired');

    await tester.tap(find.byKey(const Key('pair.open')));
    await finishAwaySetup(tester);
    await waitFor(tester, find.textContaining('Living Room'));
    await pumpFor(tester, const Duration(seconds: 4));
    await shot(tester, 'real_02_cameras');

    final cams = (await sessions.require.cameras()).valueOrNull ?? const [];
    debugPrint(
      'CAMSTEAD_RESULT cameras: '
      '${cams.map((c) => '${c.name} ${c.status.name}').join(', ')}',
    );
    final online = cams.any((c) => c.isOnline);
    if (const bool.fromEnvironment('REQUIRE_VIDEO')) {
      expect(online, isTrue, reason: 'Real video must not be skipped');
    }
    if (online) {
      await tester.tap(find.textContaining('Living Room').first);
      final liveStart = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 20),
      );
      debugPrint(
        'CAMSTEAD_RESULT first frame (sub) in ${DateTime.now().difference(liveStart).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, 'real_03_live_sub');
      if (const bool.fromEnvironment('REQUIRE_AUDIO')) {
        final live = tester
            .element(find.byKey(const Key('live.sound')))
            .read<LiveCubit>();
        final connection = live.state.view! as WebRtcConnection;
        final packets = await connection.receivedAudioPackets();
        expect(
          packets,
          greaterThan(20),
          reason: 'Opus must reach the native receiver',
        );
        expect(live.state.muted, isTrue);
        debugPrint(
          'CAMSTEAD_RESULT camera audio: $packets Opus packets received, muted by default',
        );
        await tester.tap(find.byKey(const Key('live.sound')));
        await pumpFor(tester, const Duration(milliseconds: 500));
        expect(live.state.muted, isFalse);
        await tester.tap(find.byKey(const Key('live.sound')));
        expect(live.state.muted, isTrue);

        await tester.tap(find.byKey(const Key('live.fullscreen')));
        await pumpFor(tester, const Duration(seconds: 2));
        expect(find.byKey(const Key('live.sound')), findsOneWidget);
        await shot(tester, 'real_03b_fullscreen');
        await tester.tap(find.byKey(const Key('live.fullscreen')));
        await pumpFor(tester, const Duration(seconds: 2));
        debugPrint('CAMSTEAD_RESULT sound toggle and fullscreen passed');
      }

      final hdStart = DateTime.now();
      await tester.tap(find.byKey(const Key('live.hd')));
      await waitFor(
        tester,
        find.text('Live · HD'),
        timeout: const Duration(seconds: 20),
      );
      debugPrint(
        'CAMSTEAD_RESULT HD swap in ${DateTime.now().difference(hdStart).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, 'real_04_live_hd');

      // A short pan right and back left (the test camera ends where it was).
      await openControls(tester);
      final joystick = find.byKey(const Key('live.joystick'));
      if (joystick.evaluate().isNotEmpty) {
        await tester.ensureVisible(joystick);
        final center = tester.getCenter(joystick);
        for (final dx in [60.0, -60.0]) {
          final g = await tester.startGesture(center);
          await g.moveBy(Offset(dx, 0));
          await pumpFor(tester, const Duration(milliseconds: 1500));
          await g.up();
          await pumpFor(tester, const Duration(seconds: 1));
        }
        debugPrint('CAMSTEAD_RESULT ptz right+left sent');
      }

      await tester.ensureVisible(find.byKey(const Key('live.back')));
      await pumpFor(tester, const Duration(milliseconds: 300));
      await tester.tap(find.byKey(const Key('live.back')).hitTestable());
      await pumpFor(tester, const Duration(seconds: 1));
    } else {
      debugPrint('CAMSTEAD_RESULT live skipped: the camera is offline');
    }
    // History: the newest clip (make a fresh one first with the hub's
    // loopback dev endpoint: .../dev/cameras/<id>/simulate/person).
    await tester.tap(find.byKey(const Key('tab.history')));
    await waitFor(tester, find.byKey(const Key('history.list')));
    final card = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          RegExp(r'^clip\.[0-9a-f-]{36}$')
              .hasMatch((w.key! as ValueKey<String>).value),
    );
    await waitFor(tester, card, timeout: const Duration(seconds: 20));
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'real_05_history');

    final playStart = DateTime.now();
    await tester.tap(card.first);
    await waitFor(
      tester,
      find.bySemanticsLabel('Pause'),
      timeout: const Duration(seconds: 60),
    );
    final player = tester
        .element(find.byType(ClipPlayerView))
        .read<ClipPlayerCubit>();
    final clip = player.state.clip;
    debugPrint(
      'CAMSTEAD_RESULT clip playing in '
      '${DateTime.now().difference(playStart).inMilliseconds} ms '
      '(${clip.durationMs} ms, ${clip.sizeBytes} B, ${player.state.source})',
    );
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'real_06_clip_player');

    // Save, then unsave (leave the owner's clip as it was).
    final wasKept = clip.kept;
    for (var i = 0; i < 2; i++) {
      await tester.tap(find.byKey(const Key('clip.save')));
      await pumpFor(tester, const Duration(seconds: 2));
    }
    debugPrint(
      'CAMSTEAD_RESULT save toggled twice: kept ${player.state.clip.kept} '
      '(was $wasKept)',
    );

    // Trim as a new clip (the hub snaps to keyframes), then delete the copy.
    if (!player.state.clip.recording && player.role == HubRole.owner) {
      await tester.tap(find.byKey(const Key('clip.trim')));
      await pumpFor(tester, const Duration(seconds: 2));
      final range = tester.getRect(find.byKey(const Key('trim.range')));
      await tester.dragFrom(
        Offset(range.right - 10, range.center.dy),
        Offset(-range.width * 0.4, 0),
      );
      await pumpFor(tester, const Duration(seconds: 1));
      await tester.tap(find.byKey(const Key('trim.save')));
      await waitFor(
        tester,
        find.byKey(const Key('clip.openTrimmed')),
        timeout: const Duration(seconds: 30),
      );
      final made = player.state.trimmed!;
      debugPrint(
        'CAMSTEAD_RESULT trimmed as new: ${made.durationMs} ms of '
        '${clip.durationMs} ms, kept ${made.kept}',
      );
      await shot(tester, 'real_07_trimmed');
      final removed = await sessions.require.deleteClip(made.id);
      debugPrint('CAMSTEAD_RESULT trimmed copy deleted: ${removed is Ok}');
    }
  });
}

/// The camera view's status line (under the camera name).
String statusText(WidgetTester tester) {
  final name = find.byKey(const Key('live.name'));
  if (name.evaluate().isEmpty) return 'no camera view';
  final texts = find.descendant(
    of: find.ancestor(of: name, matching: find.byType(Column)).first,
    matching: find.byType(Text),
  );
  return texts.evaluate().map((e) => (e.widget as Text).data).join(' | ');
}
