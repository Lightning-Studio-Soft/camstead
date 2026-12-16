import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';

/// Demo mode's "video": the camera's bundled picture with a slow drift, so
/// the camera view behaves like the real one (connecting → first frame)
/// without a hub.
class DemoLiveEngine implements LiveEngine {
  DemoLiveEngine(
    this._hub, {
    this.connectDelay = const Duration(milliseconds: 650),
  });

  final HubRepository _hub;
  final Duration connectDelay;

  @override
  bool get sound => true;

  @override
  LiveConnection open({
    required String cameraId,
    required String stream,
    bool audio = true,
  }) {
    final conn = DemoConnection(
      hub: _hub,
      cameraId: cameraId,
      stream: stream,
      delay: connectDelay,
    );
    unawaited(conn._start());
    return conn;
  }

  /// Bundled pictures: every demo stream plays.
  @override
  Future<Set<String>> decodes() async => const {'h264', 'h265'};
}

class DemoConnection implements LiveConnection {
  DemoConnection({
    required HubRepository hub,
    required this.cameraId,
    required this.stream,
    required this.delay,
  }) : _hub = hub;

  final HubRepository _hub;
  final String cameraId;
  final Duration delay;
  Timer? _timer;

  @override
  final String stream;

  final LiveNotifier _phase = LiveNotifier(LivePhase.connecting);
  AppFailure? _failure;

  @override
  ValueListenable<LivePhase> get phase => _phase;

  @override
  AppFailure? get failure => _failure;

  @override
  void setMuted({required bool muted}) {}

  @override
  bool talking = false;
  @override
  Future<Result<void>> startTalk() async {
    talking = true;
    _phase.changed();
    return const Ok(null);
  }

  @override
  Future<void> stopTalk() async {
    talking = false;
    _phase.changed();
  }

  Future<void> _start() async {
    final camera = (await _hub.camera(cameraId)).valueOrNull;
    if (_phase.value == LivePhase.closed) return;
    if (camera == null || !camera.isOnline) {
      _failure = const AppFailure(FailureKind.cameraOffline);
      _phase.value = LivePhase.failed;
      return;
    }
    // As the hub: a Ring camera's video waits for the owner (ADR 0061).
    if (camera.cloudVideoOff) {
      _failure = const AppFailure(
        FailureKind.unknown,
        code: 'cloud_video_off',
        status: 409,
      );
      _phase.value = LivePhase.failed;
      return;
    }
    void play() {
      if (_phase.value == LivePhase.connecting) {
        _phase.value = LivePhase.playing;
      }
    }

    if (delay == Duration.zero) {
      play();
    } else {
      _timer = Timer(delay, play);
    }
  }

  @override
  Widget buildView(BuildContext context, {BoxFit fit = BoxFit.contain}) =>
      _DriftingPicture(asset: DemoHub.sceneAsset(cameraId), fit: fit);

  @override
  Future<bool> relayed() async => false;

  @override
  Future<LiveStats?> stats() async => null;

  @override
  Future<void> close() async {
    talking = false;
    _timer?.cancel();
    _phase.value = LivePhase.closed;
  }
}

/// A slow Ken Burns drift (reduce motion: still).
class _DriftingPicture extends StatefulWidget {
  const _DriftingPicture({required this.asset, required this.fit});
  final String asset;
  final BoxFit fit;

  @override
  State<_DriftingPicture> createState() => _DriftingPictureState();
}

class _DriftingPictureState extends State<_DriftingPicture>
    with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(
    vsync: this,
    duration: const Duration(seconds: 14),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (CsMotion.reduce(context)) {
      _c.stop();
    } else if (!_c.isAnimating) {
      _c.repeat(reverse: true);
    }
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => ClipRect(
    child: AnimatedBuilder(
      animation: _c,
      builder: (context, child) {
        final k = Curves.easeInOut.transform(_c.value);
        return Transform.scale(
          scale: 1.02 + 0.05 * k,
          alignment: Alignment(-0.4 + 0.8 * k, 0),
          child: child,
        );
      },
      child: Image.asset(
        widget.asset,
        fit: widget.fit,
        width: double.infinity,
        height: double.infinity,
        gaplessPlayback: true,
        excludeFromSemantics: true,
      ),
    ),
  );
}
