import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// An isolated owner QA hub connected to the real camera. Saves a short
/// manual clip through the UI, plays it, then removes only that QA clip.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('manual recording saves a playable kept clip', (tester) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final previous = sessions.active?.hubId;
    final pair = await GetIt.I<PairingRepository>().pair(
      PairLink.parse(const String.fromEnvironment('PAIR_URI')),
    );
    expect(pair.isOk, isTrue);
    final hub = sessions.require;
    expect(hub.role, HubRole.owner);
    final router = GetIt.I<GoRouter>();
    final camera = (await hub.cameras()).valueOrNull!.first;
    String? clipId;
    try {
      router.go(AppRoutes.camera(camera.id));
      await waitFor(tester, find.text('Live · Standard'));
      final cubit = tester.element(find.byType(CameraView)).read<LiveCubit>();
      await tester.ensureVisible(find.byKey(const Key('live.record')));
      await tester.tap(find.byKey(const Key('live.record')));
      for (var i = 0; i < 80 && !cubit.state.recording.active; i++) {
        await pumpFor(tester, const Duration(milliseconds: 150));
      }
      expect(cubit.state.recording.active, isTrue);
      expect(cubit.state.recording.canStop, isTrue);
      clipId = cubit.state.recording.clip!.id;
      // "Starting…" until the camera's next keyframe (1 s on the E1 Pro's
      // sub stream), then the time from that frame.
      final pressed = DateTime.now();
      for (var i = 0; i < 80 && !cubit.state.recording.capturing; i++) {
        await pumpFor(tester, const Duration(milliseconds: 100));
      }
      expect(cubit.state.recording.capturing, isTrue);
      debugPrint(
        'CAMSTEAD_RESULT capturing after ${DateTime.now().difference(pressed).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 6));
      await shot(tester, 'manual_01_recording');
      await tester.tap(find.byKey(const Key('live.record')));
      await waitFor(
        tester,
        find.byKey(const Key('live.openRecording')).hitTestable(),
      );
      final saved = (await hub.clip(clipId)).valueOrNull!;
      expect(saved.recording, isFalse);
      expect(saved.kept, isTrue);
      expect(saved.manual, isTrue);
      expect(saved.durationMs, greaterThan(5000), reason: 'all 6 s captured');
      expect(saved.sizeBytes, greaterThan(10000));
      debugPrint(
        'CAMSTEAD_RESULT manual clip: ${saved.durationMs} ms, ${saved.sizeBytes} bytes, kept',
      );
      await tester.tap(
        find.byKey(const Key('live.openRecording')).hitTestable(),
      );
      await waitFor(
        tester,
        find.bySemanticsLabel('Pause'),
        timeout: const Duration(seconds: 30),
      );
      await shot(tester, 'manual_02_playback');
      debugPrint('CAMSTEAD_RESULT manual clip plays on this device');
    } finally {
      if (clipId != null) {
        await hub.stopRecording(camera.id, clipId);
        await hub.deleteClip(clipId);
      }
      await sessions.forget(hub.hubId);
      if (previous != null) await sessions.switchTo(previous);
      router.go(AppRoutes.cameras);
    }
  });
}
