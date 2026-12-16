import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

/// A live engine whose sessions the test drives.
class FakeLiveEngine implements LiveEngine {
  FakeLiveEngine({this.decodable = const {'h264', 'h265'}, this.sound = true});

  @override
  final bool sound;

  final List<FakeConnection> opened = [];

  /// What [decodes] answers (ADR 0049).
  Set<String> decodable;

  @override
  LiveConnection open({
    required String cameraId,
    required String stream,
    bool audio = true,
  }) {
    final c = FakeConnection(stream, cameraId: cameraId, audio: audio);
    opened.add(c);
    return c;
  }

  @override
  Future<Set<String>> decodes() async => decodable;
}

class FakeConnection implements LiveConnection {
  FakeConnection(this.stream, {this.cameraId = '', this.audio = true})
    : asked = stream;

  /// The stream on screen: what was asked, until a test sets the one the
  /// hub serves instead (ADR 0049).
  @override
  String stream;

  /// What the cubit asked for.
  final String asked;
  final String cameraId;

  /// Whether the offer asked for the camera's sound.
  final bool audio;
  final ValueNotifier<LivePhase> _phase = ValueNotifier(LivePhase.connecting);
  bool closed = false;
  bool muted = true;
  @override
  bool talking = false;
  Future<Result<void>> Function()? onStartTalk;
  @override
  Future<Result<void>> startTalk() async {
    final result =
        await (onStartTalk?.call() ?? Future.value(const Ok<void>(null)));
    if (!result.isOk) return result;
    talking = true;
    _phase.notifyListeners();
    return const Ok(null);
  }

  @override
  Future<void> stopTalk() async {
    talking = false;
    _phase.notifyListeners();
  }

  @override
  void setMuted({required bool muted}) => this.muted = muted;
  AppFailure? _failure;

  void play() => _phase.value = LivePhase.playing;

  void fail(AppFailure f) {
    _failure = f;
    _phase.value = LivePhase.failed;
  }

  @override
  ValueListenable<LivePhase> get phase => _phase;

  @override
  AppFailure? get failure => _failure;

  @override
  Widget buildView(BuildContext context, {BoxFit fit = BoxFit.contain}) =>
      const SizedBox.expand();

  @override
  Future<bool> relayed() async => isRelayed;

  /// Tests: the video comes through a TURN relay.
  bool isRelayed = false;

  @override
  Future<LiveStats?> stats() async => liveStats;

  /// Tests: what the receiver reports (null: no stats).
  LiveStats? liveStats;

  @override
  Future<void> close() async {
    talking = false;
    closed = true;
    _phase.value = LivePhase.closed;
  }
}
