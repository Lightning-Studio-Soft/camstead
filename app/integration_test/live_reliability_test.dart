import 'dart:convert';

import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Live video and PTZ reliability against a real camera, on a real
/// phone (docs/qa/2026-10-10-live-reliability). Pairs with PAIR_URI, then:
///
/// 1. Standard for SOAK_SECONDS, then HD for SOAK_SECONDS, logging the
///    receiver's counters every second (`CAMSTEAD_STATS {json}`) and a
///    summary (`CAMSTEAD_RESULT`): frame rate, freezes, gaps, loss, NACKs,
///    PLIs, jitter buffer, round trip, and the app's own stall recoveries;
/// 2. the joystick, as a thumb would: holds, a quick tap, a direction change,
///    a hold past the hub's 2 s renewal, and leaving the screen mid-hold.
///    Each gesture prints `CAMSTEAD_PTZ <name> <phase> <epoch ms>`; the QA
///    script compares those with the camera's motor positions;
/// 3. after the HD soak, the joystick again in HD (`hd_…`), then 30 s more
///    of HD.
///
/// Never the siren.
const pairUri = String.fromEnvironment('PAIR_URI');
const soakSeconds = int.fromEnvironment('SOAK_SECONDS', defaultValue: 120);

/// HD only, this many rounds (0: the full journey).
const hdRounds = int.fromEnvironment('HD_ROUNDS');

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
void ptzMark(String name, String phase) => debugPrint(
  'CAMSTEAD_PTZ $name $phase ${DateTime.now().millisecondsSinceEpoch}',
);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'live video and PTZ hold up on the real camera',
    timeout: const Timeout(Duration(minutes: 30)),
    (tester) async {
      expect(pairUri, startsWith('camstead://pair?'));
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
        timeout: const Duration(seconds: 60),
      );
      final repo = sessions.require as RealHubRepository;
      result(
        'paired in ${DateTime.now().difference(pairStart).inMilliseconds} ms '
        '(route ${repo.route.name})',
      );
      addTearDown(() async {
        final id = sessions.activeHub?.deviceId;
        if (id != null) await sessions.require.removeDevice(id);
      });
      await tester.tap(find.byKey(const Key('pair.open')));
      await finishAwaySetup(tester);
      await waitFor(
        tester,
        find.textContaining('Living Room'),
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 2));

      await tester.tap(find.textContaining('Living Room').first);
      final liveStart = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 30),
      );
      result(
        'first frame (sub) in '
        '${DateTime.now().difference(liveStart).inMilliseconds} ms '
        '(route ${repo.route.name})',
      );
      // The screen itself: the joystick scrolls the top bar out of the list.
      LiveCubit cubit() =>
          tester.element(find.byType(CameraView)).read<LiveCubit>();

      if (hdRounds > 0) {
        // HD only: HD_ROUNDS rounds of SOAK_SECONDS, back to Standard and a
        // 20 s rest between them (the camera's HD stalls, README).
        for (var round = 1; round <= hdRounds; round++) {
          await _toggleHd(tester, cubit, hd: true);
          result('HD round $round: playing');
          await _soak(tester, cubit, 'main');
          final s = cubit().state;
          result(
            'HD round $round ended ${s.phase.name}, '
            '${s.hd ? 'HD' : 'Standard'}'
            '${s.failure == null ? '' : ' (${s.failure!.code})'}',
          );
          if (s.phase == LivePhase.failed) {
            await tester.tap(find.byKey(const Key('live.retry')));
            await pumpFor(tester, const Duration(seconds: 20));
          } else if (s.hd) {
            await _toggleHd(tester, cubit, hd: false);
          }
          await pumpFor(tester, const Duration(seconds: 20));
        }
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 1));
        return;
      }

      await _soak(tester, cubit, 'sub');

      // The joystick while the camera is well (HD below can knock it out).
      await _joystick(tester);

      final hdStart = DateTime.now();
      // The joystick scrolled the HD chip off the top.
      await tester.ensureVisible(find.byKey(const Key('live.hd')));
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tester.tap(find.byKey(const Key('live.hd')).hitTestable());
      // The state, not the "Live · HD" label: the joystick scrolled the top
      // bar out of the (lazily built) list.
      final hdBy = DateTime.now().add(const Duration(seconds: 30));
      while (!(cubit().state.hd &&
          cubit().state.phase == LivePhase.playing &&
          !cubit().state.switching)) {
        if (DateTime.now().isAfter(hdBy)) fail('HD never played');
        await pumpFor(tester, const Duration(milliseconds: 200));
      }
      result(
        'HD swap in ${DateTime.now().difference(hdStart).inMilliseconds} ms',
      );
      await _soak(tester, cubit, 'main');
      final end = cubit().state;
      result(
        'after the HD soak: ${end.phase.name}, ${end.hd ? 'HD' : 'Standard'}'
        '${end.failure == null ? '' : ' (${end.failure!.code})'}',
      );

      // The joystick again in HD: with both of its streams open the E1 Pro
      // froze on pans and kept turning (the hub now keeps one open).
      if (end.hd && end.phase == LivePhase.playing) {
        await _joystick(tester, prefix: 'hd_', leave: false);
        await _soak(tester, cubit, 'main', seconds: 30);
        final after = cubit().state;
        result(
          'after the HD joystick: ${after.phase.name}, '
          '${after.hd ? 'HD' : 'Standard'}'
          '${after.failure == null ? '' : ' (${after.failure!.code})'}',
        );
      }

      // Leave (the back button may be scrolled out of the list).
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));
    },
  );
}

/// SOAK_SECONDS (or [seconds]) of live video, sampled every second.
Future<void> _soak(
  WidgetTester tester,
  LiveCubit Function() cubit,
  String stream, {
  int seconds = soakSeconds,
}) async {
  LiveStats? prev;
  var prevAt = DateTime.now();
  var gaps = 0; // seconds with no new frame
  var longestGap = 0;
  var gapRun = 0;
  final fpsSamples = <double>[];
  final jitterMs = <double>[];
  var stalls = 0;
  var wasStalled = false;
  LiveStats? first;
  LiveStats? last;
  for (var i = 0; i < seconds; i++) {
    await pumpFor(tester, const Duration(seconds: 1));
    final c = cubit();
    if (c.state.stalled && !wasStalled) stalls++;
    wasStalled = c.state.stalled;
    final s = await c.state.view?.stats();
    final now = DateTime.now();
    if (s == null) continue;
    first ??= s;
    if (prev != null && s.framesDecoded >= prev.framesDecoded) {
      final dt = now.difference(prevAt).inMilliseconds / 1000;
      final frames = s.framesDecoded - prev.framesDecoded;
      final fps = frames / dt;
      fpsSamples.add(fps);
      if (frames == 0) {
        gaps++;
        gapRun++;
        if (gapRun > longestGap) longestGap = gapRun;
      } else {
        gapRun = 0;
      }
      final emitted = s.jitterBufferEmitted - prev.jitterBufferEmitted;
      final jb = emitted > 0
          ? (s.jitterBufferSeconds - prev.jitterBufferSeconds) / emitted * 1000
          : null;
      if (jb != null) jitterMs.add(jb);
      debugPrint(
        'CAMSTEAD_STATS ${jsonEncode({'stream': stream, 't': i, 'fps': double.parse(fps.toStringAsFixed(1)), 'kbps': ((s.bytesReceived - prev.bytesReceived) * 8 / dt / 1000).round(), 'lost': s.packetsLost - prev.packetsLost, 'nack': s.nacks - prev.nacks, 'pli': s.plis - prev.plis, 'freezes': s.freezes - prev.freezes, 'jbMs': jb?.round(), 'rttMs': s.rttMs?.round(), 'dropped': s.framesDropped - prev.framesDropped, 'received': s.framesReceived - prev.framesReceived, 'stalled': c.state.stalled, 'size': '${s.width}x${s.height}'})}',
      );
    }
    if (prev != null && s.framesDecoded < prev.framesDecoded) {
      // A fresh session took over (stall recovery): its counters restart.
      first = s;
    }
    prev = s;
    prevAt = now;
    last = s;
  }
  fpsSamples.sort();
  jitterMs.sort();
  double pct(List<double> xs, double p) =>
      xs.isEmpty ? 0 : xs[((xs.length - 1) * p).round()];
  final f = first;
  final l = last;
  result(
    '$stream soak ${seconds}s: fps p5 ${pct(fpsSamples, 0.05).toStringAsFixed(1)} '
    'median ${pct(fpsSamples, 0.5).toStringAsFixed(1)}; '
    'seconds without a frame $gaps (longest ${longestGap}s); '
    'app stall recoveries $stalls; '
    'freezes ${(l?.freezes ?? 0) - (f?.freezes ?? 0)} '
    '(${((l?.freezeSeconds ?? 0) - (f?.freezeSeconds ?? 0)).toStringAsFixed(1)} s); '
    'lost ${(l?.packetsLost ?? 0) - (f?.packetsLost ?? 0)} of '
    '${(l?.packetsReceived ?? 0) - (f?.packetsReceived ?? 0)} packets; '
    'nacks ${(l?.nacks ?? 0) - (f?.nacks ?? 0)}, '
    'plis ${(l?.plis ?? 0) - (f?.plis ?? 0)}; '
    'jitter buffer median ${pct(jitterMs, 0.5).round()} ms, '
    'p95 ${pct(jitterMs, 0.95).round()} ms; rtt ${l?.rttMs?.round()} ms',
  );
}

/// The joystick as a thumb would use it. The camera starts near its right
/// end; the gestures add up to about zero, so it ends where it started.
/// [prefix] names the gestures; [leave] adds leaving the screen mid-hold.
Future<void> _joystick(
  WidgetTester tester, {
  String prefix = '',
  bool leave = true,
}) async {
  await openControls(tester);
  final joystick = find.byKey(const Key('live.joystick'));
  await tester.ensureVisible(joystick);
  await pumpFor(tester, const Duration(milliseconds: 500));
  final center = tester.getCenter(joystick);

  Future<void> hold(String gesture, List<(Offset, Duration)> path) async {
    final name = '$prefix$gesture';
    // Shown only while the camera is online: a gesture without it tests
    // nothing.
    expect(joystick, findsOneWidget, reason: '$name: camera offline?');
    ptzMark(name, 'down');
    final g = await tester.startGesture(center);
    for (final (offset, d) in path) {
      await g.moveTo(center + offset);
      await pumpFor(tester, d);
    }
    ptzMark(name, 'up');
    await g.up();
    await pumpFor(tester, const Duration(seconds: 4));
    ptzMark(name, 'settled');
  }

  await hold('hold_left_1500ms', [
    (const Offset(-60, 0), const Duration(milliseconds: 1500)),
  ]);
  await hold('tap_right_150ms', [
    (const Offset(60, 0), const Duration(milliseconds: 150)),
  ]);
  await hold('left_then_up_then_right', [
    (const Offset(-60, 0), const Duration(milliseconds: 700)),
    (const Offset(0, -60), const Duration(milliseconds: 500)),
    (const Offset(60, 0), const Duration(milliseconds: 900)),
  ]);
  await hold('down_500ms', [
    (const Offset(0, 60), const Duration(milliseconds: 500)),
  ]);
  await hold('hold_right_3500ms_renewed', [
    (const Offset(60, 0), const Duration(milliseconds: 3500)),
  ]);
  await hold('hold_left_2000ms', [
    (const Offset(-60, 0), const Duration(milliseconds: 2000)),
  ]);
  for (var i = 0; i < 5; i++) {
    await hold('flick_${i.isEven ? 'left' : 'right'}_$i', [
      (Offset(i.isEven ? -60 : 60, 0), const Duration(milliseconds: 250)),
    ]);
  }
  if (!leave) return;

  // Leave the screen with the joystick held: the camera must stop anyway.
  ptzMark('leave_mid_hold', 'down');
  final g = await tester.startGesture(center);
  await g.moveTo(center + const Offset(-60, 0));
  await pumpFor(tester, const Duration(milliseconds: 800));
  ptzMark('leave_mid_hold', 'up');
  GetIt.I<GoRouter>().go(AppRoutes.cameras);
  await pumpFor(tester, const Duration(milliseconds: 300));
  await g.up();
  await pumpFor(tester, const Duration(seconds: 4));
  ptzMark('leave_mid_hold', 'settled');
  // Back to the camera, and turn it right for as long as the hold above.
  await tester.tap(find.textContaining('Living Room').first);
  await waitFor(
    tester,
    find.text('Live · Standard'),
    timeout: const Duration(seconds: 30),
  );
  await tester.ensureVisible(joystick);
  await pumpFor(tester, const Duration(milliseconds: 500));
  await hold('return_right_800ms', [
    (const Offset(60, 0), const Duration(milliseconds: 800)),
  ]);
}

/// Switches to HD (or back) and waits until that stream plays.
Future<void> _toggleHd(
  WidgetTester tester,
  LiveCubit Function() cubit, {
  required bool hd,
}) async {
  if (cubit().state.hd == hd) return;
  await tester.ensureVisible(find.byKey(const Key('live.hd')));
  await pumpFor(tester, const Duration(milliseconds: 300));
  final started = DateTime.now();
  await tester.tap(find.byKey(const Key('live.hd')).hitTestable());
  final by = started.add(const Duration(seconds: 40));
  while (!(cubit().state.hd == hd &&
      cubit().state.phase == LivePhase.playing &&
      !cubit().state.switching)) {
    if (DateTime.now().isAfter(by)) {
      result('${hd ? 'HD' : 'Standard'} never played');
      return;
    }
    await pumpFor(tester, const Duration(milliseconds: 200));
  }
  result(
    '${hd ? 'HD' : 'Standard'} in '
    '${DateTime.now().difference(started).inMilliseconds} ms',
  );
}
