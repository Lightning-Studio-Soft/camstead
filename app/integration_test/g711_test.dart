import 'dart:io';

import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:video_player/video_player.dart';

import 'support.dart';

/// G.711 sound on the phone (ADR 0050). A test-pattern camera whose sound is
/// G.711 (docs/qa/2026-10-18-g711/device_qa.sh camera start: sub 640x360
/// with A-law at 8 kHz, main 1280x720 with µ-law at 16 kHz; a 440 Hz bed, a
/// 100 ms 1 kHz beep every 2 s), added in Phone only as an Other camera:
/// the Sound button, live view unmuted in Standard and HD, an HD recording
/// played in the app's clip player. Then the hub's own files from
/// g711_qa.sh (`FILES`, served from the host at `FILES_URL`): played with
/// the app's player (video_player: ExoPlayer here, AVPlayer on iOS). Each
/// `span` result has the wall-clock milliseconds of what played, for
/// device_qa.sh to cut the emulator's own sound by. Test patterns only.
const _main = String.fromEnvironment(
  'RTSP_MAIN',
  defaultValue: 'rtsp://10.0.2.2:19464/g711_main',
);
const _sub = String.fromEnvironment(
  'RTSP_SUB',
  defaultValue: 'rtsp://10.0.2.2:19464/g711_sub',
);
const _files = String.fromEnvironment('FILES');
const _filesUrl = String.fromEnvironment(
  'FILES_URL',
  defaultValue: 'http://10.0.2.2:19470',
);
const _seconds = int.fromEnvironment('PLAY_SECONDS', defaultValue: 8);

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

int _now() => DateTime.now().millisecondsSinceEpoch;

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('a G.711 camera: live sound, an HD recording, the hub files', (
    tester,
  ) async {
    await launchApp(tester);
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester);
    }
    await tapOn(tester, find.byKey(const Key('welcome.start')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.other')));
    await waitFor(tester, find.byKey(const Key('add.rtspMain')));
    await tester.enterText(find.byKey(const Key('add.rtspMain')), _main);
    await tester.enterText(find.byKey(const Key('add.rtspSub')), _sub);
    await tester.enterText(find.byKey(const Key('add.rtspName')), 'Porch');
    await tapOn(tester, find.byKey(const Key('add.rtspSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    await tapOn(tester, find.byKey(const Key('add.done')));

    final tile = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('camera.'),
    );
    await waitFor(tester, tile, timeout: const Duration(seconds: 30));
    await pumpFor(tester, const Duration(seconds: 2));
    LiveCubit cubit() =>
        tester.element(find.byType(CameraView)).read<LiveCubit>();

    await tester.tap(tile.first);
    await waitFor(
      tester,
      find.byWidgetPredicate(
        (w) => w is Text && (w.data?.startsWith('Live · ') ?? false),
      ),
      timeout: const Duration(seconds: 30),
    );
    final camera = cubit().state.camera;
    result('capabilities.audio ${camera?.capabilities.audio}');
    final sound = find.byKey(const Key('live.sound'));
    await waitFor(tester, sound, timeout: const Duration(seconds: 15));
    result('the Sound button shows; muted ${cubit().state.muted}');
    await shot(tester, 'g711_01_live_muted');
    await tester.tap(sound);
    await pumpFor(tester, const Duration(milliseconds: 500));
    expect(cubit().state.muted, isFalse, reason: 'unmuted');

    /// Live view's video so far: frames decoded, freezes, fps, size.
    Future<String> video() async {
      final s = await cubit().state.view?.stats();
      return 'frames ${s?.framesDecoded} freezes ${s?.freezes} '
          '(${s?.freezeSeconds.toStringAsFixed(1)} s) fps ${s?.fps} '
          '${s?.width}x${s?.height}';
    }

    /// Live view heard for [_seconds], as one span, with its video's
    /// numbers before and after.
    Future<void> listen(String name) async {
      final before = await video();
      final from = _now();
      await pumpFor(tester, const Duration(seconds: _seconds ~/ 2));
      await shot(tester, '${name}_mid', before: Duration.zero);
      await pumpFor(tester, const Duration(seconds: _seconds ~/ 2));
      result(
        'span $name $from ${_now()} stream ${cubit().state.view?.stream} '
        'muted ${cubit().state.muted}; video before: $before; after: ${await video()}',
      );
    }

    result('just unmuted, video: ${await video()}');

    await listen('live_standard');
    await shot(tester, 'g711_02_live_standard_sound');

    final hdChip = find.byKey(const Key('live.hd'));
    await tapOn(tester, hdChip);
    await waitFor(
      tester,
      find.text('Live · HD'),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 1));
    await listen('live_hd');
    await shot(tester, 'g711_03_live_hd_sound');

    // An HD recording, played in the app's clip player.
    final c = cubit();
    await tapOn(tester, find.byKey(const Key('live.record')));
    for (var i = 0; i < 80 && !c.state.recording.capturing; i++) {
      await pumpFor(tester, const Duration(milliseconds: 150));
    }
    expect(c.state.recording.capturing, isTrue, reason: 'capturing');
    await pumpFor(tester, const Duration(seconds: 10));
    await scrollToTop(tester);
    await tapOn(tester, find.byKey(const Key('live.record')));
    await waitFor(
      tester,
      find.byKey(const Key('live.openRecording')).hitTestable(),
      timeout: const Duration(seconds: 30),
    );
    final id = c.state.recording.clip?.id;
    final clip = id == null
        ? null
        : (await GetIt.I<HubSessions>().require.clip(id)).valueOrNull;
    result('recording: ${clip?.durationMs} ms, ${clip?.sizeBytes} bytes');
    // Live view goes on under the recording's player, sound too (heard
    // on 2026-10-18): muted first, so the player's sound is heard alone.
    await tapOn(tester, sound);
    await pumpFor(tester, const Duration(milliseconds: 500));
    result('live view muted ${cubit().state.muted}');
    await tester.tap(find.byKey(const Key('live.openRecording')).hitTestable());
    await waitFor(
      tester,
      find.byType(VideoPlayer),
      timeout: const Duration(seconds: 60),
    );
    final player = tester.widget<VideoPlayer>(find.byType(VideoPlayer).first);
    await waitUntil(
      tester,
      'the clip player',
      () =>
          player.controller.value.isPlaying ||
          player.controller.value.hasError,
      timeout: const Duration(seconds: 30),
    );
    final from = _now();
    await pumpFor(tester, const Duration(seconds: _seconds));
    final v = player.controller.value;
    result(
      'span clip_player_hd $from ${_now()} initialized ${v.isInitialized} '
      'error ${v.errorDescription} size ${v.size.width.toInt()}x${v.size.height.toInt()} '
      'duration ${v.duration.inMilliseconds} position ${v.position.inMilliseconds} '
      'volume ${v.volume}',
    );
    await shot(tester, 'g711_04_clip_player');
    expect(v.isInitialized && !v.hasError, isTrue, reason: 'the clip plays');
    GetIt.I<GoRouter>().go(AppRoutes.cameras);
    await pumpFor(tester, const Duration(seconds: 2));

    // The hub's files (24/7 minutes, event clips, manual recordings,
    // exports), fetched from the host and played as the clip player plays
    // a download: VideoPlayerController.file.
    final dir = await getTemporaryDirectory();
    for (final name in _files.split(',').where((n) => n.isNotEmpty)) {
      final file = File('${dir.path}/$name');
      final http = HttpClient();
      final res = await (await http.getUrl(
        Uri.parse('$_filesUrl/$name'),
      )).close();
      await res.pipe(file.openWrite());
      http.close();
      final player = VideoPlayerController.file(file);
      await player.initialize();
      await tester.pumpWidget(
        MaterialApp(
          home: Center(
            child: AspectRatio(
              aspectRatio: player.value.aspectRatio,
              child: VideoPlayer(player),
            ),
          ),
        ),
      );
      await player.play();
      final from = _now();
      await pumpFor(tester, const Duration(seconds: _seconds));
      final v = player.value;
      result(
        'span file_$name $from ${_now()} bytes ${file.lengthSync()} '
        'initialized ${v.isInitialized} error ${v.errorDescription} '
        'duration ${v.duration.inMilliseconds} position ${v.position.inMilliseconds}',
      );
      await player.dispose();
      await pumpFor(tester, const Duration(seconds: 1));
      expect(v.isInitialized && !v.hasError, isTrue, reason: name);
    }
  });
}
