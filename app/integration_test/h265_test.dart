import 'dart:convert';

import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/live/data/demo_live_engine.dart';
import 'package:camstead/features/live/data/webrtc_live_engine.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/live_module.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_webrtc/flutter_webrtc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';
import 'package:video_player/video_player.dart';

import 'support.dart';

/// An H.265 camera in Phone only (ADR 0049): a test pattern served by
/// mediamtx (docs/qa/2026-10-18-h265/h265_qa.sh camera start), main H.265
/// and sub H.264 by default, added as an Other camera. Live view in
/// Standard, then HD where this phone decodes H.265 (its stats say the
/// codec and the decoder), [_opens] more opens counted, then an HD
/// recording played back in the app's player (an H.265 `hvc1` clip). With
/// an H.265 sub (`RTSP_SUB=…/h265_sub`) on a phone without H.265 it says
/// `codec_unsupported` and ends. Test patterns only, never the owner's
/// camera.
const _main = String.fromEnvironment(
  'RTSP_MAIN',
  defaultValue: 'rtsp://10.0.2.2:18575/h265',
);
const _sub = String.fromEnvironment(
  'RTSP_SUB',
  defaultValue: 'rtsp://10.0.2.2:18575/h264_sub',
);
const _name = String.fromEnvironment('CAMERA_NAME', defaultValue: 'Garden');
const _opens = int.fromEnvironment('OPENS', defaultValue: 30);

/// `H264_ONLY=true`: this phone acts as one without an H.265 decoder (its
/// receiver capabilities, and so its offer, leave H.265 out), to see the
/// hub's H.264 fallback and `codec_unsupported` on a phone that has one.
const _h264Only = bool.fromEnvironment('H264_ONLY');

class _H264OnlyApi extends WebRtcApi {
  const _H264OnlyApi();

  @override
  Future<RTCRtpCapabilities> receiverCapabilities(String kind) async {
    final caps = await super.receiverCapabilities(kind);
    bool h265(RTCRtpCodecCapability c) =>
        const {'video/h265', 'video/hevc'}.contains(c.mimeType.toLowerCase());
    return RTCRtpCapabilities(
      codecs: caps.codecs?.where((c) => !h265(c)).toList(),
      headerExtensions: caps.headerExtensions,
      fecMechanisms: caps.fecMechanisms,
    );
  }
}

/// After [launchApp]: live view's engine with [_H264OnlyApi].
Future<void> _actH264Only() async {
  if (!_h264Only) return;
  WebRtcLiveEngine.forgetDecodes();
  await GetIt.I.unregister<LiveEngineFactory>();
  GetIt.I.registerSingleton<LiveEngineFactory>(
    (hub) => hub.isDemo
        ? DemoLiveEngine(hub)
        : WebRtcLiveEngine(hub, api: const _H264OnlyApi()),
  );
  result('acting as a phone without H.265 (H264_ONLY)');
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('an H.265 camera: live view, HD, opens, an HD recording', (
    tester,
  ) async {
    await launchApp(tester);
    // A clean start: forget what an earlier run set up. Relaunching
    // registers new instances: read them after.
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester);
    }
    await _actH264Only();
    await tapOn(tester, find.byKey(const Key('welcome.start')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.other')));
    // Other camera lists brands first (ADR 0052); a link is one tap more.
    await waitFor(tester, find.byKey(const Key('add.paste')));
    await tapOn(tester, find.byKey(const Key('add.paste')));
    await waitFor(tester, find.byKey(const Key('add.rtspMain')));
    await tester.enterText(find.byKey(const Key('add.rtspMain')), _main);
    await tester.enterText(find.byKey(const Key('add.rtspSub')), _sub);
    await tester.enterText(find.byKey(const Key('add.rtspName')), _name);
    await shot(tester, 'h265_01_add');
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
    final failed = find.byKey(const Key('live.failureText'));
    final hdChip = find.byKey(const Key('live.hd'));
    await waitFor(tester, tile, timeout: const Duration(seconds: 30));
    await pumpFor(tester, const Duration(seconds: 2));

    LiveCubit cubit() =>
        tester.element(find.byType(CameraView)).read<LiveCubit>();
    Future<LiveStats?> stats() => cubit().state.view?.stats() ?? Future.value();

    /// Opens the camera; the time to its first frame, or null.
    Future<int?> open() async {
      final at = DateTime.now();
      await tester.tap(tile.first);
      await waitFor(
        tester,
        find.byWidgetPredicate(
          (w) =>
              (w is Text && (w.data?.startsWith('Live · ') ?? false)) ||
              w.key == const Key('live.failureText'),
        ),
        timeout: const Duration(seconds: 30),
      );
      if (failed.evaluate().isNotEmpty) return null;
      return DateTime.now().difference(at).inMilliseconds;
    }

    Future<void> leave() async {
      await scrollToTop(tester);
      await tapOn(tester, find.byKey(const Key('live.back')));
      await waitFor(tester, tile, timeout: const Duration(seconds: 20));
      await pumpFor(tester, const Duration(milliseconds: 600));
    }

    /// HD where it's offered; true when HD plays.
    Future<bool> hd() async {
      if (hdChip.evaluate().isEmpty) return false;
      if (cubit().state.hd) return true;
      await tester.tap(hdChip.first);
      await waitFor(
        tester,
        find.text('Live · HD'),
        timeout: const Duration(seconds: 30),
      );
      return true;
    }

    final first = await open();
    final state = cubit().state;
    result('this phone decodes ${state.decodes?.join(', ')}');
    result(
      'camera streams ${state.camera?.streams.map((s) => '${s.id} ${s.codec} ${s.width}x${s.height}').join(', ')}',
    );
    if (first == null) {
      result(
        'live view failed: ${state.failure?.code} '
        '"${tester.widget<Text>(failed).data}"',
      );
      await shot(tester, 'h265_02_failed');
      return;
    }
    result('Standard first frame in $first ms');
    await pumpFor(tester, const Duration(seconds: 5));
    result(
      'Standard ${cubit().state.view?.stream}: ${jsonEncode((await stats())?.toJson())}',
    );
    await shot(tester, 'h265_02_standard');

    if (await hd()) {
      await pumpFor(tester, const Duration(seconds: 5));
      result(
        'HD ${cubit().state.view?.stream}: ${jsonEncode((await stats())?.toJson())}',
      );
      await shot(tester, 'h265_03_hd');
    } else {
      result('no HD chip: HD is not offered on this phone');
    }

    var played = 0;
    final missed = <int>[];
    final decoders = <String>{};
    for (var i = 1; i <= _opens; i++) {
      await leave();
      final ms = await open();
      if (ms == null) {
        missed.add(i);
        result('open $i: failed ${cubit().state.failure?.code}');
        continue;
      }
      final inHd = await hd();
      await pumpFor(tester, const Duration(seconds: 3));
      final s = await stats();
      final frames = s?.framesDecoded ?? 0;
      if (frames > 0) {
        played++;
      } else {
        missed.add(i);
      }
      if (s?.decoder != null) decoders.add('${s!.codec} ${s.decoder}');
      result(
        'open $i: first frame $ms ms, ${inHd ? 'HD' : 'Standard'}, '
        '${s?.codec} ${s?.width}x${s?.height}, $frames frames decoded, '
        'fps ${s?.fps}',
      );
    }
    result(
      'opens $_opens: $played played, missed ${missed.isEmpty ? 'none' : missed.join(' ')}; '
      'decoders ${decoders.join(', ')}',
    );

    // An HD recording (H.265 where HD plays), played in the app.
    final inHd = await hd();
    final c = cubit();
    await tapOn(tester, find.byKey(const Key('live.record')));
    for (var i = 0; i < 80 && !c.state.recording.capturing; i++) {
      await pumpFor(tester, const Duration(milliseconds: 150));
    }
    expect(c.state.recording.capturing, isTrue, reason: 'capturing');
    await pumpFor(tester, const Duration(seconds: 8));
    await shot(tester, 'h265_04_recording');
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
    result(
      'recording (${inHd ? 'HD' : 'Standard'}): ${clip?.durationMs} ms, '
      '${clip?.sizeBytes} bytes',
    );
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
          player.controller.value.isInitialized ||
          player.controller.value.hasError,
      timeout: const Duration(seconds: 30),
    );
    final v = player.controller.value;
    result(
      'clip player: initialized ${v.isInitialized}, error ${v.errorDescription}, '
      'size ${v.size.width.toInt()}x${v.size.height.toInt()}, '
      'duration ${v.duration.inMilliseconds} ms',
    );
    await pumpFor(tester, const Duration(seconds: 3));
    result(
      'clip player position after 3 s: '
      '${player.controller.value.position.inMilliseconds} ms',
    );
    await shot(tester, 'h265_05_clip');
    expect(v.isInitialized, isTrue, reason: 'the H.265 clip plays');
    GetIt.I<GoRouter>().go(AppRoutes.cameras);
    await pumpFor(tester, const Duration(seconds: 1));
  });
}
