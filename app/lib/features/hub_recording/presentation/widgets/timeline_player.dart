import 'dart:async';
import 'dart:io';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:video_player/video_player.dart';

/// Plays one timeline source from [offset], once, with its sound: its
/// position goes to [onPosition] (the playhead follows it) and its end to
/// [onEnded] (the next minute of continuous video). Tap to pause or play.
class TimelinePlayer extends StatefulWidget {
  const TimelinePlayer({
    required this.source,
    this.offset = Duration.zero,
    this.onPosition,
    this.onEnded,
    super.key,
  });

  final ClipSource source;
  final Duration offset;
  final ValueChanged<Duration>? onPosition;
  final VoidCallback? onEnded;

  @override
  State<TimelinePlayer> createState() => _TimelinePlayerState();
}

class _TimelinePlayerState extends State<TimelinePlayer> {
  late VideoPlayerController _c = _controller();

  VideoPlayerController _controller() => switch (widget.source) {
    ClipFile(:final path) => VideoPlayerController.file(File(path)),
    ClipAsset(:final asset) => VideoPlayerController.asset(asset),
  };

  /// After a failure: a fresh player for the same video.
  void _retry() {
    final old = _c;
    _c = _controller();
    unawaited(old.dispose());
    setState(() {
      _failed = false;
      _ready = false;
      _ended = false;
    });
    unawaited(_start());
  }

  var _ready = false;
  var _failed = false;
  var _ended = false;
  Duration _told = Duration.zero;

  @override
  void initState() {
    super.initState();
    unawaited(_start());
  }

  Future<void> _start() async {
    try {
      await _c.initialize();
      // With the camera's sound (ADR 0040), as History's clip player.
      if (widget.offset > Duration.zero) await _c.seekTo(widget.offset);
      if (!mounted) return;
      _c.addListener(_follow);
      setState(() => _ready = true);
      await _c.play();
    } on Object {
      if (mounted) setState(() => _failed = true);
    }
  }

  void _follow() {
    final v = _c.value;
    if (!v.isInitialized) return;
    // Twice a second is enough for the playhead.
    if ((v.position - _told).abs() >= const Duration(milliseconds: 500)) {
      _told = v.position;
      widget.onPosition?.call(v.position);
    }
    final atEnd =
        v.duration > Duration.zero &&
        v.position >= v.duration - const Duration(milliseconds: 150);
    if (atEnd && !v.isPlaying && !_ended) {
      _ended = true;
      widget.onEnded?.call();
    }
  }

  void _toggle() {
    if (!_ready) return;
    CsHaptics.selection();
    setState(() => _c.value.isPlaying ? _c.pause() : _c.play());
  }

  @override
  void dispose() {
    _c.removeListener(_follow);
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
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                context.l10n.errorGeneric,
                style: t.text.label.copyWith(color: c.onScrim),
              ),
              // As live view's Retry over the video.
              const SizedBox(height: CsSpace.s12),
              CsButton(
                key: const Key('timeline.player.retry'),
                label: context.l10n.commonRetry,
                expand: false,
                size: CsButtonSize.compact,
                onPressed: _retry,
              ),
            ],
          ),
        ),
      );
    }
    return Semantics(
      label: context.l10n.timelinePlayer,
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
                    ],
                  )
                : const SizedBox.expand(),
          ),
        ),
      ),
    );
  }
}
