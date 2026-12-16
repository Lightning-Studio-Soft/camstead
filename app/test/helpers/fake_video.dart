import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:video_player_platform_interface/video_player_platform_interface.dart';

/// A video platform for widget tests and goldens: every video opens at once
/// with [duration] and [size]; [frame] stands in for the picture.
class FakeVideoPlatform extends VideoPlayerPlatform {
  FakeVideoPlatform({
    this.duration = const Duration(seconds: 12),
    this.size = const Size(640, 360),
    this.frame,
  });

  final Duration duration;
  final Size size;
  final Widget Function()? frame;

  /// What the players were asked to do, in order.
  final List<String> calls = [];

  /// Every volume a player was set to, in order.
  final List<double> volumes = [];
  final _events = <int, StreamController<VideoEvent>>{};
  final _positions = <int, Duration>{};
  var _next = 1;

  /// Installs a fresh fake as the platform and returns it.
  static FakeVideoPlatform install({Widget Function()? frame}) {
    final fake = FakeVideoPlatform(frame: frame);
    VideoPlayerPlatform.instance = fake;
    return fake;
  }

  @override
  Future<void> init() async {}

  @override
  Future<int?> createWithOptions(VideoCreationOptions options) async {
    final id = _next++;
    final source = options.dataSource;
    calls.add('open ${source.asset ?? source.uri}');
    _positions[id] = Duration.zero;
    _events[id] = StreamController<VideoEvent>()
      ..add(
        VideoEvent(
          eventType: VideoEventType.initialized,
          duration: duration,
          size: size,
        ),
      );
    return id;
  }

  @override
  Stream<VideoEvent> videoEventsFor(int playerId) => _events[playerId]!.stream;

  @override
  Future<void> dispose(int playerId) async {
    calls.add('dispose');
    await _events.remove(playerId)?.close();
  }

  @override
  Future<void> setLooping(int playerId, bool looping) async {}

  @override
  Future<void> play(int playerId) async => calls.add('play');

  @override
  Future<void> pause(int playerId) async => calls.add('pause');

  @override
  Future<void> setVolume(int playerId, double volume) async =>
      volumes.add(volume);

  @override
  Future<void> setPlaybackSpeed(int playerId, double speed) async =>
      calls.add('speed $speed');

  @override
  Future<void> seekTo(int playerId, Duration position) async {
    _positions[playerId] = position;
    calls.add('seek ${position.inMilliseconds}');
  }

  @override
  Future<Duration> getPosition(int playerId) async =>
      _positions[playerId] ?? Duration.zero;

  @override
  Widget buildViewWithOptions(VideoViewOptions options) =>
      frame?.call() ?? const SizedBox.expand();

  @override
  Future<void> setMixWithOthers(bool mixWithOthers) async {}
}
