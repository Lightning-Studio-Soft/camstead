import 'dart:math' as math;

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:camstead/features/history/presentation/widgets/clip_card.dart';
import 'package:camstead/features/live/presentation/widgets/privacy_zones_overlay.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:video_player/video_player.dart';

/// The picture area: the thumbnail (the hero from the card) until the video
/// is ready, a progress ring while it downloads, then the video fading in.
/// Tap to play or pause.
class ClipStage extends StatelessWidget {
  const ClipStage({
    required this.hub,
    required this.clip,
    required this.video,
    required this.load,
    required this.progress,
    required this.atEnd,
    required this.onTap,
    required this.onRetry,
    this.onFullscreen,
    this.privacyZones = const [],
    super.key,
  });

  final HubRepository hub;
  final HubClip clip;
  final VideoPlayerController? video;
  final ClipLoad load;
  final double? progress;
  final bool Function(VideoPlayerValue) atEnd;
  final VoidCallback onTap;
  final VoidCallback onRetry;

  /// The video over the whole screen (`ClipFullscreen`).
  final VoidCallback? onFullscreen;

  /// The camera's privacy zones (ADR 0112): the clip still holds them.
  final List<MaskArea> privacyZones;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final v = video;
    return ClipRRect(
      borderRadius: t.radii.cardBr,
      child: AspectRatio(
        aspectRatio: 16 / 9,
        child: Stack(
          fit: StackFit.expand,
          children: [
            Hero(
              tag: clipHeroTag(clip.id),
              child: ClipThumb(hub: hub, clip: clip),
            ),
            AnimatedSwitcher(
              duration: CsMotion.of(context, CsMotion.slow),
              child: v == null
                  ? const SizedBox.shrink()
                  // No backdrop: the thumbnail shows until the first frame.
                  : GestureDetector(
                      key: ValueKey(v),
                      onTap: onTap,
                      // A clip smaller than the frame fills it too.
                      child: SizedBox.expand(
                        child: FittedBox(
                          fit: BoxFit.cover,
                          clipBehavior: Clip.hardEdge,
                          child: SizedBox(
                            width: v.value.size.width,
                            height: v.value.size.height,
                            child: VideoPlayer(v),
                          ),
                        ),
                      ),
                    ),
            ),
            if (v != null && privacyZones.isNotEmpty)
              ValueListenableBuilder(
                valueListenable: v,
                builder: (context, value, _) => value.isInitialized
                    ? PrivacyZonesOverlay(
                        areas: privacyZones,
                        aspect: value.aspectRatio,
                      )
                    : const SizedBox.shrink(),
              ),
            if (v != null)
              IgnorePointer(
                child: ValueListenableBuilder(
                  valueListenable: v,
                  builder: (context, value, _) {
                    final paused = !value.isPlaying;
                    return Center(
                      child: AnimatedScale(
                        scale: paused ? 1 : 0.6,
                        duration: CsMotion.reduce(context)
                            ? CsMotion.reduced
                            : CsSprings.pop.duration,
                        curve: CsMotion.reduce(context)
                            ? Curves.linear
                            : CsSprings.pop,
                        child: AnimatedOpacity(
                          opacity: paused ? 1 : 0,
                          duration: CsMotion.of(context, CsMotion.fast),
                          child: Container(
                            padding: const EdgeInsets.all(CsSpace.s16),
                            decoration: BoxDecoration(
                              color: c.scrim.withValues(alpha: 0.55),
                              shape: BoxShape.circle,
                            ),
                            child: Icon(
                              atEnd(value)
                                  ? CsIconsBold.arrowCounterClockwise
                                  : CsIconsFill.play,
                              color: c.onScrim,
                              size: 30,
                            ),
                          ),
                        ),
                      ),
                    );
                  },
                ),
              ),
            Center(
              child: AnimatedSwitcher(
                duration: CsMotion.of(context, CsMotion.base),
                child: switch (load) {
                  ClipLoad.loading => _ProgressRing(
                    key: const ValueKey('loading'),
                    progress: progress,
                    label: l.historyLoading,
                  ),
                  ClipLoad.failed => CsCircleButton(
                    key: const Key('clip.retry'),
                    icon: CsIconsBold.arrowCounterClockwise,
                    variant: CsCircleVariant.scrim,
                    size: 56,
                    semanticsLabel: l.commonRetry,
                    onPressed: onRetry,
                  ),
                  ClipLoad.ready => const SizedBox.shrink(),
                },
              ),
            ),
            if (clip.recording)
              PositionedDirectional(
                top: CsSpace.s8,
                start: CsSpace.s8,
                child: RecordingChip(label: l.historyRecording),
              ),
            if (v != null)
              PositionedDirectional(
                bottom: CsSpace.s4,
                end: CsSpace.s4,
                child: CsCircleButton(
                  key: const Key('clip.fullscreen'),
                  icon: CsIconsBold.cornersOut,
                  variant: CsCircleVariant.scrim,
                  size: CsSpace.s40,
                  semanticsLabel: l.liveFullscreen,
                  onPressed: onFullscreen,
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _ProgressRing extends StatelessWidget {
  const _ProgressRing({required this.progress, required this.label, super.key});
  final double? progress;
  final String label;

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    final p = progress;
    return Semantics(
      label: label,
      value: p == null ? null : '${(p * 100).round()}%',
      child: Container(
        width: 60,
        height: 60,
        padding: const EdgeInsets.all(CsSpace.s16),
        decoration: BoxDecoration(
          color: c.scrim.withValues(alpha: 0.55),
          shape: BoxShape.circle,
        ),
        child: TweenAnimationBuilder<double>(
          tween: Tween(end: p ?? 0),
          duration: CsMotion.of(context, CsMotion.base),
          builder: (context, value, _) => CircularProgressIndicator(
            value: p == null ? null : value,
            strokeWidth: 2.6,
            color: c.onScrim,
            backgroundColor: c.onScrim.withValues(alpha: 0.2),
          ),
        ),
      ),
    );
  }
}

/// Play/pause, the scrubber with the time on each side, and 1×/2×.
class ClipTransport extends StatelessWidget {
  const ClipTransport({
    required this.video,
    required this.startMs,
    required this.lengthMs,
    required this.speed,
    required this.atEnd,
    required this.onToggle,
    required this.onSeek,
    required this.onSpeed,
    this.onVideo = false,
    super.key,
  });

  final VideoPlayerController? video;
  final int startMs;
  final int lengthMs;
  final double speed;
  final bool Function(VideoPlayerValue) atEnd;
  final VoidCallback onToggle;
  final ValueChanged<int> onSeek;
  final ValueChanged<double> onSpeed;

  /// Laid over the video, on the full screen.
  final bool onVideo;

  Widget _row(BuildContext context, VideoPlayerValue? v) {
    final t = context.cs;
    final l = context.l10n;
    final playing = v?.isPlaying ?? false;
    final ended = v != null && atEnd(v);
    final pos = v == null
        ? 0
        : (v.position.inMilliseconds - startMs).clamp(0, lengthMs);
    final caption = onVideo
        ? t.text.caption.copyWith(color: t.colors.onScrim)
        : t.text.caption;
    return Row(
      children: [
        CsCircleButton(
          key: const Key('clip.play'),
          icon: playing
              ? CsIconsFill.pause
              : ended
              ? CsIconsBold.arrowCounterClockwise
              : CsIconsFill.play,
          variant: onVideo ? CsCircleVariant.scrim : CsCircleVariant.primary,
          size: 48,
          semanticsLabel: playing
              ? l.historyPause
              : ended
              ? l.historyReplay
              : l.historyPlay,
          onPressed: v == null ? null : onToggle,
        ),
        const SizedBox(width: CsSpace.s12),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ClipScrubber(
                key: const Key('clip.scrubber'),
                positionMs: pos,
                lengthMs: lengthMs,
                enabled: v != null,
                onVideo: onVideo,
                onSeek: onSeek,
              ),
              Row(
                children: [
                  Text(clipDurationLabel(pos), style: caption),
                  const Spacer(),
                  Text(clipDurationLabel(lengthMs), style: caption),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(width: CsSpace.s12),
        if (onVideo)
          _VideoSpeed(speed: speed, onSpeed: onSpeed)
        else
          CsChip(
            key: const Key('clip.speed'),
            label: l.historySpeed(speed > 1 ? 2 : 1),
            icon: CsIcons.speedometer,
            selected: speed > 1,
            onTap: () => onSpeed(speed > 1 ? 1 : 2),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final v = video;
    if (v == null) return _row(context, null);
    return ValueListenableBuilder(
      valueListenable: v,
      builder: (context, value, _) => _row(context, value),
    );
  }
}

/// 1×/2× over the video, as live view's HD there.
class _VideoSpeed extends StatelessWidget {
  const _VideoSpeed({required this.speed, required this.onSpeed});
  final double speed;
  final ValueChanged<double> onSpeed;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final fast = speed > 1;
    return CsPressable(
      key: const Key('clip.speed'),
      onTap: () => onSpeed(fast ? 1 : 2),
      haptic: CsPressHaptic.selection,
      child: AnimatedContainer(
        duration: CsMotion.of(context, CsMotion.fast),
        constraints: const BoxConstraints(minHeight: 40, minWidth: 48),
        padding: const EdgeInsets.symmetric(horizontal: CsSpace.s12),
        decoration: BoxDecoration(
          color: fast ? c.onScrim : c.scrim.withValues(alpha: CsOpacity.dimmed),
          borderRadius: t.radii.pillBr,
        ),
        child: Center(
          widthFactor: 1,
          child: Text(
            context.l10n.historySpeed(fast ? 2 : 1),
            style: t.text.chipLabel.copyWith(color: fast ? c.scrim : c.onScrim),
          ),
        ),
      ),
    );
  }
}

/// A thin track with a thumb that swells on a spring while held. Tap or
/// drag to seek; while dragging it shows the finger's spot, not the
/// player's (no jitter). Accessible as a slider (±1 s).
class ClipScrubber extends StatefulWidget {
  const ClipScrubber({
    required this.positionMs,
    required this.lengthMs,
    required this.onSeek,
    this.enabled = true,
    this.onVideo = false,
    super.key,
  });

  final int positionMs;
  final int lengthMs;
  final ValueChanged<int> onSeek;
  final bool enabled;

  /// Laid over the video, on the full screen.
  final bool onVideo;

  @override
  State<ClipScrubber> createState() => _ClipScrubberState();
}

class _ClipScrubberState extends State<ClipScrubber> {
  int? _dragMs;
  static const _height = 32.0;
  static const _pad = 10.0;

  int _msAt(double dx, double width) {
    final f = ((dx - _pad) / (width - 2 * _pad)).clamp(0.0, 1.0);
    return (f * widget.lengthMs).round();
  }

  void _to(double dx, double width) {
    final ms = _msAt(dx, width);
    setState(() => _dragMs = ms);
    widget.onSeek(ms);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final reduce = CsMotion.reduce(context);
    final shown = _dragMs ?? widget.positionMs;
    final f = widget.lengthMs <= 0
        ? 0.0
        : (shown / widget.lengthMs).clamp(0.0, 1.0);
    final held = _dragMs != null;
    String label(int ms) => l.historyPosition(
      clipDurationLabel(ms.clamp(0, widget.lengthMs)),
      clipDurationLabel(widget.lengthMs),
    );
    return Semantics(
      slider: true,
      enabled: widget.enabled,
      value: label(shown),
      increasedValue: label(shown + 1000),
      decreasedValue: label(shown - 1000),
      onIncrease: widget.enabled
          ? () => widget.onSeek(
              (widget.positionMs + 1000).clamp(0, widget.lengthMs),
            )
          : null,
      onDecrease: widget.enabled
          ? () => widget.onSeek(
              (widget.positionMs - 1000).clamp(0, widget.lengthMs),
            )
          : null,
      child: LayoutBuilder(
        builder: (context, box) {
          final w = box.maxWidth;
          final x = _pad + (w - 2 * _pad) * f;
          return GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTapDown: widget.enabled
                ? (d) {
                    CsHaptics.selection();
                    _to(d.localPosition.dx, w);
                  }
                : null,
            onTapUp: (_) => setState(() => _dragMs = null),
            onTapCancel: () => setState(() => _dragMs = null),
            onHorizontalDragStart: widget.enabled
                ? (d) => _to(d.localPosition.dx, w)
                : null,
            onHorizontalDragUpdate: widget.enabled
                ? (d) => _to(d.localPosition.dx, w)
                : null,
            onHorizontalDragEnd: (_) => setState(() => _dragMs = null),
            onHorizontalDragCancel: () => setState(() => _dragMs = null),
            child: SizedBox(
              height: _height,
              child: Stack(
                clipBehavior: Clip.none,
                alignment: AlignmentDirectional.centerStart,
                children: [
                  Positioned(
                    left: _pad,
                    right: _pad,
                    child: Container(
                      height: 4,
                      decoration: BoxDecoration(
                        color: widget.onVideo
                            ? c.onScrim.withValues(alpha: 0.35)
                            : c.line,
                        borderRadius: BorderRadius.circular(2),
                      ),
                    ),
                  ),
                  Positioned(
                    left: _pad,
                    width: x - _pad,
                    child: Container(
                      height: 4,
                      decoration: BoxDecoration(
                        color: widget.onVideo
                            ? c.onScrim
                            : widget.enabled
                            ? c.primary
                            : c.inkMuted,
                        borderRadius: BorderRadius.circular(2),
                      ),
                    ),
                  ),
                  Positioned(
                    left: x - 11,
                    width: 22,
                    height: 22,
                    child: AnimatedScale(
                      scale: held && !reduce ? 1 : 0.64,
                      duration: reduce
                          ? CsMotion.reduced
                          : CsSprings.thumb.duration,
                      curve: reduce ? Curves.linear : CsSprings.thumb,
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          color: widget.onVideo
                              ? c.onScrim
                              : widget.enabled
                              ? c.primary
                              : c.inkMuted,
                          shape: BoxShape.circle,
                          boxShadow: held ? t.shadowFloat : t.shadowSoft,
                          border: widget.onVideo
                              ? null
                              : Border.all(color: c.surfaceRaised, width: 3),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          );
        },
      ),
    );
  }
}

/// One of the player's actions: an icon tile with a short label under it.
/// [active] fills the tile (Saved); the icon pops when it changes.
class ClipActionButton extends StatelessWidget {
  const ClipActionButton({
    required this.icon,
    required this.label,
    required this.onTap,
    this.active = false,
    this.destructive = false,
    this.loading = false,
    super.key,
  });

  final IconData icon;
  final String label;
  final VoidCallback? onTap;
  final bool active;
  final bool destructive;
  final bool loading;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final enabled = onTap != null;
    final fg = !enabled && !loading
        ? c.inkMuted.withValues(alpha: 0.6)
        : active
        ? c.onPrimary
        : destructive
        ? c.danger
        : c.ink;
    final bg = active ? c.primary : c.surface;
    final reduce = CsMotion.reduce(context);
    return CsPressable(
      onTap: onTap,
      enabled: enabled,
      semanticsLabel: label,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          AnimatedContainer(
            duration: CsMotion.of(context, CsMotion.base),
            curve: CsMotion.baseCurve,
            width: 52,
            height: 52,
            decoration: BoxDecoration(
              color: bg,
              borderRadius: t.radii.buttonBr,
            ),
            child: Center(
              child: loading
                  ? SizedBox.square(
                      dimension: 20,
                      child: CircularProgressIndicator(
                        strokeWidth: 2.4,
                        color: fg,
                      ),
                    )
                  : AnimatedSwitcher(
                      duration: reduce
                          ? CsMotion.reduced
                          : CsSprings.pop.duration,
                      switchInCurve: reduce ? Curves.linear : CsSprings.pop,
                      transitionBuilder: (child, a) => reduce
                          ? FadeTransition(opacity: a, child: child)
                          : ScaleTransition(scale: a, child: child),
                      child: Icon(
                        icon,
                        key: ValueKey(icon),
                        color: fg,
                        size: 22,
                      ),
                    ),
            ),
          ),
          const SizedBox(height: CsSpace.s6),
          ExcludeSemantics(
            child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: t.text.caption.copyWith(
                color: destructive && enabled ? c.danger : c.ink,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// The player's actions in one row; when a row can't give every label its
/// width (large text, a narrow pane) they wrap onto more rows rather than
/// cut their labels.
class ClipActionsBar extends StatelessWidget {
  const ClipActionsBar({required this.children, super.key});
  final List<Widget> children;

  /// The narrowest an action gets at 1× text: its tile and a little room.
  static const double minWidth = 54;

  /// How many actions of [itemWidth] go in each row of [width] so the
  /// rows are as even as they can be: (per row, rows).
  @visibleForTesting
  static (int, int) rows(int count, double width, double itemWidth) {
    final fit = (width / itemWidth).floor().clamp(1, count);
    final rows = (count / fit).ceil();
    return ((count / rows).ceil(), rows);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final scaler = MediaQuery.textScalerOf(context);
    // Each label's width as drawn, so the widest one decides (no margin:
    // a phone at 1× fits all six, "Download" with a hair to spare).
    var widest = 0.0;
    for (final b in children.whereType<ClipActionButton>()) {
      final painter = TextPainter(
        text: TextSpan(text: b.label, style: t.text.caption),
        textDirection: Directionality.of(context),
        textScaler: scaler,
        maxLines: 1,
      )..layout();
      widest = math.max(widest, painter.width);
      painter.dispose();
    }
    final want = math.max(minWidth * scaler.scale(16) / 16, widest);
    return LayoutBuilder(
      builder: (context, box) {
        final (perRow, _) = rows(children.length, box.maxWidth, want);
        final width = box.maxWidth / perRow;
        return Wrap(
          alignment: WrapAlignment.center,
          runSpacing: CsSpace.s12,
          children: [
            for (final c in children) SizedBox(width: width, child: c),
          ],
        );
      },
    );
  }
}
