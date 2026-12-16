import 'dart:async';
import 'dart:io';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/history/presentation/widgets/clip_controls.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:video_player/video_player.dart';

/// An event's picture and, once fetched, its clip with History's controls
/// under it: play and pause, the scrubber, 1×/2× (2026-12-10). Open clip
/// ([onExpand]) shows it in History's player with its tools (Save, Rename,
/// Trim, Share, Delete).
class EventClipPlayer extends StatefulWidget {
  const EventClipPlayer({
    required this.picture,
    required this.hasClip,
    required this.loading,
    required this.source,
    required this.onPlay,
    this.onExpand,
    this.autoplay = true,
    super.key,
  });

  /// The event's picture (the hero from its tile), under the video.
  final Widget picture;
  final bool hasClip;

  /// The clip is being fetched.
  final bool loading;

  /// The fetched clip: it opens and plays.
  final ClipSource? source;
  final VoidCallback onPlay;

  /// Opens the clip in History's player; null while its details load.
  final VoidCallback? onExpand;

  /// Start playing once the video is ready.
  final bool autoplay;

  @override
  State<EventClipPlayer> createState() => _EventClipPlayerState();
}

class _EventClipPlayerState extends State<EventClipPlayer> {
  VideoPlayerController? _video;
  ClipSource? _source;
  var _failed = false;
  var _speed = 1.0;

  /// The clip's part of the video (a demo clip is a window of its asset).
  var _startMs = 0;
  int? _endMs;

  @override
  void initState() {
    super.initState();
    if (widget.source case final s?) unawaited(_attach(s));
  }

  @override
  void didUpdateWidget(EventClipPlayer old) {
    super.didUpdateWidget(old);
    final s = widget.source;
    if (s == null) {
      if (_source != null) _detach();
    } else if (s != _source) {
      unawaited(_attach(s));
    }
  }

  @override
  void dispose() {
    _detach(rebuild: false);
    super.dispose();
  }

  void _detach({bool rebuild = true}) {
    final v = _video;
    v?.removeListener(_watchEnd);
    unawaited(v?.dispose());
    _video = null;
    _source = null;
    if (rebuild) setState(() => _failed = false);
  }

  Future<void> _attach(ClipSource source) async {
    final old = _video;
    old?.removeListener(_watchEnd);
    final c = switch (source) {
      ClipFile(:final path) => VideoPlayerController.file(File(path)),
      ClipAsset(:final asset) => VideoPlayerController.asset(asset),
    };
    setState(() {
      _video = null;
      _source = source;
      _failed = false;
      _startMs = source is ClipAsset ? source.startMs : 0;
      _endMs = source is ClipAsset ? source.endMs : null;
    });
    unawaited(old?.dispose());
    try {
      await c.initialize();
      if (!mounted || _source != source) {
        await c.dispose();
        return;
      }
      if (_startMs > 0) await c.seekTo(Duration(milliseconds: _startMs));
      await c.setPlaybackSpeed(_speed);
      c.addListener(_watchEnd);
      setState(() => _video = c);
      if (widget.autoplay) await c.play();
    } on Object catch (e) {
      Log.w('event', 'could not open the clip', e);
      await c.dispose();
      if (mounted && _source == source) setState(() => _failed = true);
    }
  }

  int? get _lengthMs {
    final v = _video;
    if (v == null || !v.value.isInitialized) return null;
    return (_endMs ?? v.value.duration.inMilliseconds) - _startMs;
  }

  /// A window ends before the video does: stop there.
  void _watchEnd() {
    final c = _video;
    final end = _endMs;
    if (c == null || end == null || !c.value.isPlaying) return;
    if (c.value.position.inMilliseconds >= end) {
      unawaited(c.pause());
      unawaited(c.seekTo(Duration(milliseconds: end)));
    }
  }

  bool _atEnd(VideoPlayerValue v) {
    final length = _lengthMs;
    if (length == null) return false;
    return v.position.inMilliseconds - _startMs >= length - 80;
  }

  void _toggle() {
    final c = _video;
    if (c == null) return;
    CsHaptics.selection();
    if (c.value.isPlaying) {
      unawaited(c.pause());
    } else if (_atEnd(c.value)) {
      unawaited(
        c.seekTo(Duration(milliseconds: _startMs)).then((_) => c.play()),
      );
    } else {
      unawaited(c.play());
    }
  }

  void _seek(int ms) {
    final c = _video;
    final length = _lengthMs;
    if (c == null || length == null) return;
    unawaited(c.seekTo(Duration(milliseconds: _startMs + ms.clamp(0, length))));
  }

  void _setSpeed(double speed) {
    CsHaptics.selection();
    setState(() => _speed = speed);
    unawaited(_video?.setPlaybackSpeed(speed));
  }

  /// The full player takes over: this one stops.
  void _expand() {
    unawaited(_video?.pause());
    widget.onExpand?.call();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final video = _video;
    final length = _lengthMs;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ClipRRect(
          borderRadius: t.radii.cardBr,
          child: AspectRatio(
            aspectRatio: 16 / 9,
            child: Stack(
              fit: StackFit.expand,
              children: [
                widget.picture,
                AnimatedSwitcher(
                  duration: CsMotion.of(context, CsMotion.slow),
                  child: video != null
                      ? _Video(
                          key: const Key('event.clip'),
                          video: video,
                          label: l.eventsClip,
                          onTap: _toggle,
                        )
                      : _failed
                      ? ColoredBox(
                          key: const ValueKey('failed'),
                          color: c.scrim,
                          child: Center(
                            child: Text(
                              l.errorGeneric,
                              style: t.text.label.copyWith(color: c.onScrim),
                            ),
                          ),
                        )
                      : const SizedBox.shrink(),
                ),
                if (widget.hasClip && widget.source == null)
                  Center(
                    child: AnimatedSwitcher(
                      duration: CsMotion.of(context, CsMotion.fast),
                      child: widget.loading
                          ? Container(
                              key: const ValueKey('loading'),
                              width: 56,
                              height: 56,
                              padding: const EdgeInsets.all(CsSpace.s16),
                              decoration: BoxDecoration(
                                color: c.scrim.withValues(alpha: 0.55),
                                shape: BoxShape.circle,
                              ),
                              child: CircularProgressIndicator(
                                strokeWidth: 2.4,
                                color: c.onScrim,
                              ),
                            )
                          : CsCircleButton(
                              key: const Key('event.play'),
                              icon: CsIconsFill.play,
                              variant: CsCircleVariant.primary,
                              size: 56,
                              semanticsLabel: l.eventsPlayClip,
                              onPressed: widget.onPlay,
                            ),
                    ),
                  ),
                if (widget.onExpand != null)
                  Positioned(
                    top: CsSpace.s8,
                    right: CsSpace.s8,
                    child: CsCircleButton(
                      key: const Key('event.expand'),
                      icon: CsIconsBold.arrowsOut,
                      variant: CsCircleVariant.scrim,
                      size: 40,
                      semanticsLabel: l.eventsOpenClip,
                      onPressed: _expand,
                    ),
                  ),
              ],
            ),
          ),
        ),
        AnimatedSize(
          duration: CsMotion.of(context, CsMotion.base),
          curve: CsMotion.slowCurve,
          alignment: Alignment.topCenter,
          child: video == null || length == null
              ? const SizedBox(width: double.infinity)
              : Padding(
                  padding: const EdgeInsets.only(top: CsSpace.s12),
                  child: ClipTransport(
                    video: video,
                    startMs: _startMs,
                    lengthMs: length,
                    speed: _speed,
                    atEnd: _atEnd,
                    onToggle: _toggle,
                    onSeek: _seek,
                    onSpeed: _setSpeed,
                  ),
                ),
        ),
      ],
    );
  }
}

/// The video filling the picture's box; tap to play or pause, a play
/// sign while paused.
class _Video extends StatelessWidget {
  const _Video({
    required this.video,
    required this.label,
    required this.onTap,
    super.key,
  });

  final VideoPlayerController video;
  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    return Semantics(
      label: label,
      button: true,
      onTap: onTap,
      child: GestureDetector(
        onTap: onTap,
        child: ColoredBox(
          color: c.scrim,
          child: Stack(
            fit: StackFit.expand,
            children: [
              FittedBox(
                fit: BoxFit.cover,
                clipBehavior: Clip.hardEdge,
                child: SizedBox(
                  width: video.value.size.width,
                  height: video.value.size.height,
                  child: VideoPlayer(video),
                ),
              ),
              ValueListenableBuilder(
                valueListenable: video,
                builder: (context, v, _) => AnimatedOpacity(
                  opacity: v.isPlaying ? 0 : 1,
                  duration: CsMotion.of(context, CsMotion.fast),
                  child: Center(
                    child: Container(
                      padding: const EdgeInsets.all(CsSpace.s12),
                      decoration: BoxDecoration(
                        color: c.scrim.withValues(alpha: 0.55),
                        shape: BoxShape.circle,
                      ),
                      child: Icon(CsIconsFill.play, color: c.onScrim, size: 28),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Plays a clip from a local file (or a bundled demo asset), looped: the
/// recordings and cloud clips lists. An event uses [EventClipPlayer].
/// Tap to pause or play; a thin progress line along the bottom.
class ClipPlayer extends StatefulWidget {
  const ClipPlayer({required this.source, super.key});
  final ClipSource source;

  @override
  State<ClipPlayer> createState() => _ClipPlayerState();
}

class _ClipPlayerState extends State<ClipPlayer> {
  late final VideoPlayerController _c = switch (widget.source) {
    ClipFile(:final path) => VideoPlayerController.file(File(path)),
    ClipAsset(:final asset) => VideoPlayerController.asset(asset),
  };
  var _ready = false;
  var _failed = false;

  @override
  void initState() {
    super.initState();
    unawaited(_start());
  }

  Future<void> _start() async {
    try {
      await _c.initialize();
      await _c.setLooping(true);
      await _c.setVolume(0);
      if (!mounted) return;
      setState(() => _ready = true);
      await _c.play();
    } on Object {
      if (mounted) setState(() => _failed = true);
    }
  }

  void _toggle() {
    if (!_ready) return;
    CsHaptics.selection();
    setState(() => _c.value.isPlaying ? _c.pause() : _c.play());
  }

  @override
  void dispose() {
    unawaited(_c.dispose());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    if (_failed) {
      return ColoredBox(
        color: c.scrim,
        child: Center(
          child: Text(
            context.l10n.errorGeneric,
            style: t.text.label.copyWith(color: c.onScrim),
          ),
        ),
      );
    }
    return Semantics(
      label: context.l10n.eventsClip,
      button: true,
      onTap: _toggle,
      child: GestureDetector(
        onTap: _toggle,
        child: ColoredBox(
          color: c.scrim,
          child: AnimatedOpacity(
            opacity: _ready ? 1 : 0,
            duration: CsMotion.of(context, CsMotion.slow),
            child: _ready
                ? Stack(
                    fit: StackFit.expand,
                    children: [
                      FittedBox(
                        fit: BoxFit.cover,
                        clipBehavior: Clip.hardEdge,
                        child: SizedBox(
                          width: _c.value.size.width,
                          height: _c.value.size.height,
                          child: VideoPlayer(_c),
                        ),
                      ),
                      ValueListenableBuilder(
                        valueListenable: _c,
                        builder: (context, v, _) => AnimatedOpacity(
                          opacity: v.isPlaying ? 0 : 1,
                          duration: CsMotion.of(context, CsMotion.fast),
                          child: Center(
                            child: Container(
                              padding: const EdgeInsets.all(CsSpace.s12),
                              decoration: BoxDecoration(
                                color: c.scrim.withValues(alpha: 0.55),
                                shape: BoxShape.circle,
                              ),
                              child: Icon(
                                CsIconsFill.play,
                                color: c.onScrim,
                                size: 28,
                              ),
                            ),
                          ),
                        ),
                      ),
                      Align(
                        alignment: Alignment.bottomCenter,
                        child: VideoProgressIndicator(
                          _c,
                          allowScrubbing: true,
                          padding: EdgeInsets.zero,
                          colors: VideoProgressColors(
                            playedColor: c.primary,
                            bufferedColor: c.onScrim.withValues(alpha: 0.4),
                            backgroundColor: c.onScrim.withValues(alpha: 0.15),
                          ),
                        ),
                      ),
                    ],
                  )
                : const SizedBox.expand(),
          ),
        ),
      ),
    );
  }
}
