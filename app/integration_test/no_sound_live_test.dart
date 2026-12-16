import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/linux_sound.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/live/data/webrtc_live_engine.dart';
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

/// Live view on a Linux with or without a sound server
/// (docs/qa/2026-12-05-v1-final/linux-audio, run by its live.sh), against
/// the fake ONVIF camera's test pattern and tone (CAMERA_HOST):
/// - first run: Welcome → This computer, the camera added by its address,
///   its live view;
/// - RESTARTED=true: the same home started again: the cameras page opens
///   the last camera's live view by itself.
/// SOUND=false (no server): the video plays, "No sound on this computer"
/// where Sound and Talk would be. SOUND=true: Sound, unmuted, the camera's
/// sound arrives.
const cameraHost = String.fromEnvironment('CAMERA_HOST');
const restarted = bool.fromEnvironment('RESTARTED');
const sound = bool.fromEnvironment('SOUND', defaultValue: true);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'live view, sound ${sound ? 'on' : 'off'}',
    timeout: const Timeout(Duration(minutes: 10)),
    (tester) async {
      void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
      await launchApp(tester);
      final phone = GetIt.I<PhoneHub>();
      final sessions = GetIt.I<HubSessions>();
      final router = GetIt.I<GoRouter>();
      result('sound on this computer: ${GetIt.I<ComputerSound>().available}');
      expect(GetIt.I<ComputerSound>().available, sound);

      if (!restarted) {
        expect(cameraHost, isNotEmpty, reason: 'pass CAMERA_HOST');
        if (sessions.isDemo) await sessions.leaveDemo();
        router.go(AppRoutes.welcome);
        await waitFor(tester, find.byKey(const Key('welcome.start')));
        await tester.tap(find.byKey(const Key('welcome.start')));
        await waitUntil(
          tester,
          'this computer is the hub',
          () => phone.home && sessions.activeHub?.id == phone.hubId,
          timeout: const Duration(seconds: 60),
        );
        result('this computer is the hub');
        final added = await sessions.require.addCamera(
          const AddCameraRequest(
            brand: 'onvif',
            host: cameraHost,
            username: 'camstead',
            password: 'fake-camera-pw',
          ),
        );
        result('camera added: ${added.valueOrNull?.status.name}');
        router.go(AppRoutes.cameras);
        await pumpFor(tester, const Duration(seconds: 2));
        final camera = (await sessions.require.cameras()).valueOrNull!.single;
        await waitFor(tester, find.byKey(Key('camera.${camera.id}')));
        await tapOn(tester, find.byKey(Key('camera.${camera.id}')));
      } else {
        result('started again: the hub ${phone.home ? 'is' : 'is not'} here');
      }

      // The live view, opened by the tap or (restarted) by itself.
      await waitFor(
        tester,
        find.byType(CameraView),
        timeout: const Duration(seconds: 30),
      );
      final live = tester.element(find.byType(CameraView)).read<LiveCubit>();
      await waitUntil(
        tester,
        'live plays',
        () => live.state.phase == LivePhase.playing,
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 4));
      final stats = await live.state.view?.stats();
      result(
        'live plays: ${live.state.camera?.name}, '
        '${stats?.framesDecoded ?? '?'} frames decoded, '
        'camera has sound ${live.state.camera?.capabilities.audio}',
      );
      expect(stats?.framesDecoded ?? 0, greaterThan(0));
      expect(live.state.camera?.capabilities.audio, isTrue);
      final conn = live.state.view! as WebRtcConnection;
      final note = find.byKey(const Key('live.noSound'));
      final button = find.byKey(const Key('live.sound'));
      if (sound) {
        expect(note, findsNothing);
        expect(button, findsOneWidget);
        await tapOn(tester, button);
        await pumpFor(tester, const Duration(seconds: 4));
        final packets = await conn.receivedAudioPackets();
        result('Sound on (muted ${live.state.muted}): $packets audio packets');
        expect(packets, greaterThan(0));
      } else {
        expect(note, findsOneWidget);
        expect(find.text('No sound on this computer'), findsOneWidget);
        expect(button, findsNothing);
        expect(find.byKey(const Key('live.talk')), findsNothing);
        expect(conn.audio, isFalse, reason: 'video only');
        result('the note shows; no Sound or Talk; the offer asked video only');
      }
      await shot(
        tester,
        '${restarted ? 'restarted' : 'first'}_sound_${sound ? 'on' : 'off'}',
      );
      // Long enough to see it keeps playing.
      await pumpFor(tester, const Duration(seconds: 10));
      final later = await live.state.view?.stats();
      result('10 s later: ${later?.framesDecoded ?? '?'} frames decoded');
      expect(later?.framesDecoded ?? 0, greaterThan(stats?.framesDecoded ?? 0));
    },
  );
}
