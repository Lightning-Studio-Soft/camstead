import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/history/domain/history_feed.dart';
import 'package:camstead/features/live/presentation/widgets/privacy_zones_overlay.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:video_player/video_player.dart';

/// What the user chose in the trim sheet.
class TrimChoice {
  const TrimChoice({
    required this.startMs,
    required this.endMs,
    required this.saveAsNew,
  });
  final int startMs;
  final int endMs;
  final bool saveAsNew;
}

/// Trim: a filmstrip with two springy handles, a preview of the selection,
/// "Save as new" (default) or "Replace". Cuts snap to keyframes on the hub.
class TrimSheet extends StatefulWidget {
  const TrimSheet({
    required this.durationMs,
    this.controller,
    this.offsetMs = 0,
    this.thumbnail,
    this.privacyZones = const [],
    this.initialStartMs = 0,
    this.initialEndMs,
    super.key,
  });

  /// The selection it opens with (default: all of it).
  final int initialStartMs;
  final int? initialEndMs;

  final int durationMs;

  /// Where the clip starts in the controller's video (a demo clip plays a
  /// window of its bundled video).
  final int offsetMs;

  /// The player's controller, for the preview (null: no video yet).
  final VideoPlayerController? controller;

  /// Tiles of the filmstrip.
  final Uint8List? thumbnail;

  /// The camera's privacy zones (ADR 0112), covered in the preview as in
  /// the player: the clip still holds them.
  final List<MaskArea> privacyZones;

  @override
  State<TrimSheet> createState() => _TrimSheetState();
}

class _TrimSheetState extends State<TrimSheet> {
  late int _start = widget.initialStartMs.clamp(0, widget.durationMs);
  late int _end = (widget.initialEndMs ?? widget.durationMs).clamp(
    _start,
    widget.durationMs,
  );
  var _saveAsNew = true;
  var _previewing = false;

  VideoPlayerController? get _c => widget.controller;

  Duration _at(int ms) => Duration(milliseconds: widget.offsetMs + ms);

  @override
  void initState() {
    super.initState();
    _c?.addListener(_watch);
  }

  @override
  void didUpdateWidget(TrimSheet old) {
    super.didUpdateWidget(old);
    if (old.controller != widget.controller) {
      old.controller?.removeListener(_watch);
      widget.controller?.addListener(_watch);
    }
  }

  @override
  void dispose() {
    _c?.removeListener(_watch);
    super.dispose();
  }

  /// While previewing, stop at the end of the selection and go back.
  void _watch() {
    final c = _c;
    if (c == null || !_previewing) return;
    if (c.value.position.inMilliseconds - widget.offsetMs >= _end) {
      unawaited(c.pause());
      unawaited(c.seekTo(_at(_start)));
      setState(() => _previewing = false);
    }
  }

  void _changed(int start, int end, {required bool startMoved}) {
    setState(() {
      _start = start;
      _end = end;
      _previewing = false;
    });
    final c = _c;
    if (c == null) return;
    unawaited(c.pause());
    unawaited(c.seekTo(_at(startMoved ? start : end)));
  }

  Future<void> _preview() async {
    final c = _c;
    if (c == null) return;
    await c.seekTo(_at(_start));
    await c.play();
    if (mounted) setState(() => _previewing = true);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final c = _c;
    final length = ((_end - _start) / 1000).round();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (c != null || widget.thumbnail != null)
          ClipRRect(
            borderRadius: t.radii.tileBr,
            child: AspectRatio(
              aspectRatio: 16 / 9,
              child: Stack(
                fit: StackFit.expand,
                children: [
                  if (widget.thumbnail case final poster?)
                    Image.memory(
                      poster,
                      fit: BoxFit.cover,
                      gaplessPlayback: true,
                      excludeFromSemantics: true,
                    )
                  else
                    ColoredBox(color: t.colors.scrim),
                  if (c != null && c.value.isInitialized) ...[
                    FittedBox(
                      fit: BoxFit.cover,
                      clipBehavior: Clip.hardEdge,
                      child: SizedBox(
                        width: c.value.size.width,
                        height: c.value.size.height,
                        child: VideoPlayer(c),
                      ),
                    ),
                    if (widget.privacyZones.isNotEmpty)
                      PrivacyZonesOverlay(
                        key: const Key('trim.privacyZones'),
                        areas: widget.privacyZones,
                        aspect: c.value.aspectRatio,
                      ),
                    Center(
                      child: CsCircleButton(
                        key: const Key('trim.preview'),
                        icon: _previewing
                            ? CsIconsFill.pause
                            : CsIconsFill.play,
                        variant: CsCircleVariant.scrim,
                        semanticsLabel: l.historyPreview,
                        onPressed: _previewing
                            ? () {
                                unawaited(c.pause());
                                setState(() => _previewing = false);
                              }
                            : () => unawaited(_preview()),
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
        const SizedBox(height: CsSpace.s16),
        TrimRange(
          key: const Key('trim.range'),
          durationMs: widget.durationMs,
          startMs: _start,
          endMs: _end,
          thumbnail: widget.thumbnail,
          onChanged: _changed,
        ),
        const SizedBox(height: CsSpace.s8),
        Row(
          children: [
            Text(
              l.historyTrimRange(
                clipDurationLabel(_start),
                clipDurationLabel(_end),
              ),
              style: t.text.label,
            ),
            const Spacer(),
            Text(l.timeSeconds(length), style: t.text.caption),
          ],
        ),
        const SizedBox(height: CsSpace.s4),
        Text(l.historyTrimHelper, style: t.text.caption),
        const SizedBox(height: CsSpace.s16),
        CsSegmented<bool>(
          key: const Key('trim.mode'),
          selected: _saveAsNew,
          onChanged: (v) => setState(() => _saveAsNew = v),
          segments: [
            CsSegment(
              value: true,
              label: l.historySaveAsNew,
              icon: CsIcons.copy,
            ),
            CsSegment(
              value: false,
              label: l.historyReplace,
              icon: CsIcons.scissors,
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('trim.save'),
          label: l.historyTrim,
          icon: CsIconsBold.scissors,
          onPressed: _end - _start < 1000
              ? null
              : () => Navigator.of(context).pop(
                  TrimChoice(
                    startMs: _start,
                    endMs: _end,
                    saveAsNew: _saveAsNew,
                  ),
                ),
        ),
      ],
    );
  }
}

/// The trim track: filmstrip tiles, the kept part outlined, the rest dimmed,
/// and two handles that grow on a spring while held. A haptic tick for each
/// second crossed.
class TrimRange extends StatefulWidget {
  const TrimRange({
    required this.durationMs,
    required this.startMs,
    required this.endMs,
    required this.onChanged,
    this.thumbnail,
    this.minMs = 1000,
    super.key,
  });

  final int durationMs;
  final int startMs;
  final int endMs;
  final int minMs;
  final Uint8List? thumbnail;
  final void Function(int start, int end, {required bool startMoved}) onChanged;

  @override
  State<TrimRange> createState() => _TrimRangeState();
}

enum _Handle { start, end }

class _TrimRangeState extends State<TrimRange> {
  _Handle? _held;
  static const _handleW = 18.0;
  static const _height = 64.0;

  int _msAt(double dx, double width) {
    final usable = width - 2 * _handleW;
    final f = ((dx - _handleW) / usable).clamp(0.0, 1.0);
    return (f * widget.durationMs).round();
  }

  void _drag(double dx, double width) {
    final h = _held;
    if (h == null) return;
    final ms = _msAt(dx, width);
    var start = widget.startMs;
    var end = widget.endMs;
    if (h == _Handle.start) {
      start = ms.clamp(0, end - widget.minMs);
    } else {
      end = ms.clamp(start + widget.minMs, widget.durationMs);
    }
    final before = h == _Handle.start ? widget.startMs : widget.endMs;
    final after = h == _Handle.start ? start : end;
    if (before ~/ 1000 != after ~/ 1000) CsHaptics.selection();
    widget.onChanged(start, end, startMoved: h == _Handle.start);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final reduce = CsMotion.reduce(context);
    return LayoutBuilder(
      builder: (context, box) {
        final w = box.maxWidth;
        final usable = w - 2 * _handleW;
        final total = widget.durationMs == 0 ? 1 : widget.durationMs;
        final x0 = _handleW + usable * widget.startMs / total;
        final x1 = _handleW + usable * widget.endMs / total;
        Widget handle(_Handle which, double x) {
          final held = _held == which;
          return Positioned(
            left: which == _Handle.start ? x - _handleW : x,
            top: 0,
            bottom: 0,
            width: _handleW,
            child: Semantics(
              slider: true,
              label: which == _Handle.start
                  ? l.historyTrimStart
                  : l.historyTrimEnd,
              value: clipDurationLabel(
                which == _Handle.start ? widget.startMs : widget.endMs,
              ),
              child: AnimatedScale(
                scale: held && !reduce ? 1.18 : 1,
                duration: reduce ? CsMotion.reduced : CsSprings.press.duration,
                curve: reduce ? Curves.linear : CsSprings.press,
                child: Container(
                  decoration: BoxDecoration(
                    color: c.primary,
                    borderRadius: BorderRadius.horizontal(
                      left: Radius.circular(
                        which == _Handle.start ? t.radii.xs : 2,
                      ),
                      right: Radius.circular(
                        which == _Handle.end ? t.radii.xs : 2,
                      ),
                    ),
                    boxShadow: held ? t.shadowFloat : null,
                  ),
                  child: Center(
                    child: Container(
                      width: 3,
                      height: 22,
                      decoration: BoxDecoration(
                        color: c.onPrimary,
                        borderRadius: BorderRadius.circular(2),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          );
        }

        return GestureDetector(
          behavior: HitTestBehavior.opaque,
          onHorizontalDragStart: (d) {
            final dx = d.localPosition.dx;
            setState(
              () => _held = (dx - x0).abs() <= (dx - x1).abs()
                  ? _Handle.start
                  : _Handle.end,
            );
            CsHaptics.selection();
          },
          onHorizontalDragUpdate: (d) => _drag(d.localPosition.dx, w),
          onHorizontalDragEnd: (_) => setState(() => _held = null),
          onHorizontalDragCancel: () => setState(() => _held = null),
          child: SizedBox(
            height: _height,
            child: Stack(
              clipBehavior: Clip.none,
              children: [
                Positioned(
                  left: _handleW,
                  right: _handleW,
                  top: 6,
                  bottom: 6,
                  child: ClipRRect(
                    borderRadius: t.radii.xsBr,
                    child: _Filmstrip(thumbnail: widget.thumbnail),
                  ),
                ),
                // Dim what will be cut.
                Positioned(
                  left: _handleW,
                  width: (x0 - _handleW).clamp(0, w),
                  top: 6,
                  bottom: 6,
                  child: ColoredBox(color: c.scrim.withValues(alpha: 0.55)),
                ),
                Positioned(
                  left: x1,
                  right: _handleW,
                  top: 6,
                  bottom: 6,
                  child: ColoredBox(color: c.scrim.withValues(alpha: 0.55)),
                ),
                Positioned(
                  left: x0,
                  width: (x1 - x0).clamp(0, w),
                  top: 4,
                  bottom: 4,
                  child: IgnorePointer(
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        border: Border.symmetric(
                          horizontal: BorderSide(color: c.primary, width: 3),
                        ),
                      ),
                    ),
                  ),
                ),
                handle(_Handle.start, x0),
                handle(_Handle.end, x1),
              ],
            ),
          ),
        );
      },
    );
  }
}

class _Filmstrip extends StatelessWidget {
  const _Filmstrip({this.thumbnail});
  final Uint8List? thumbnail;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final b = thumbnail;
    return LayoutBuilder(
      builder: (context, box) {
        final tileW = box.maxHeight * 16 / 9;
        final n = (box.maxWidth / tileW).ceil().clamp(1, 12);
        return Row(
          children: [
            for (var i = 0; i < n; i++)
              Expanded(
                child: Container(
                  margin: const EdgeInsets.symmetric(horizontal: 0.5),
                  color: t.colors.surface,
                  child: b == null
                      ? null
                      : Image.memory(
                          b,
                          fit: BoxFit.cover,
                          height: double.infinity,
                          gaplessPlayback: true,
                          excludeFromSemantics: true,
                          cacheWidth: 200,
                        ),
                ),
              ),
          ],
        );
      },
    );
  }
}
