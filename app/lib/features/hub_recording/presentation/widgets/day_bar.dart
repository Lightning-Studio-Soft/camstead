import 'dart:math' as math;

import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/timeline_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';
import 'package:intl/intl.dart' show DateFormat;

/// Which row of the day an item is on.
enum TimelineLane { hub, card, cloud }

TimelineLane? laneOf(TimelineItem i) => switch (i) {
  TimelineContinuous() ||
  TimelineClip() ||
  TimelineEvent() ||
  TimelineGap() => TimelineLane.hub,
  TimelineSd() => TimelineLane.card,
  TimelineCloud() => TimelineLane.cloud,
};

/// Whether [i] is drawn on [lane]'s row: every item when the day is one
/// combined row ([lane] null).
bool onLane(TimelineItem i, TimelineLane? lane) =>
    lane == null || laneOf(i) == lane;

/// The event whose picture stands for the moment [at] when nothing plays:
/// the last one that started by then, else the first after it. An event
/// with a clip is on the day as that clip (a [TimelineClip] with its
/// kinds); clips recorded by hand, with no kind, don't count.
TimelineItem? eventNear(List<TimelineItem> items, DateTime at) {
  TimelineItem? before;
  TimelineItem? after;
  for (final e in items) {
    final counts = switch (e) {
      TimelineEvent() => true,
      TimelineClip(:final kinds) => kinds.isNotEmpty,
      _ => false,
    };
    if (!counts) continue;
    if (!e.start.isAfter(at)) {
      if (before == null || e.start.isAfter(before.start)) before = e;
    } else if (after == null || e.start.isBefore(after.start)) {
      after = e;
    }
  }
  return before ?? after;
}

/// The axis under the day in the locale's clock: "12 AM, 6 AM, 12 PM, 6 PM,
/// 12 AM" or "00, 06, 12, 18, 00"; with large text every 12 hours.
List<String> axisLabels(String locale, {required bool bigText}) {
  final f = DateFormat.j(locale);
  return [
    for (var h = 0; h <= 24; h += bigText ? 12 : 6)
      f.format(DateTime(2000, 1, 1, h % 24)),
  ];
}

/// What a playable item is, in words: "24/7 video", "Event clip"…
String dayItemName(AppLocalizations l, TimelineItem i) => switch (i) {
  TimelineContinuous() => l.dayBarRun,
  TimelineClip(:final manual) =>
    manual ? l.timelineManual : l.timelineEventClip,
  TimelineSd() => l.dayBarCardItem,
  TimelineCloud() => l.dayBarCloudItem,
  TimelineEvent() || TimelineGap() => '',
};

/// How long it is: "45 s", "2 min 50 s", "4 h 0 min".
String dayItemLength(AppLocalizations l, TimelineItem i) {
  final d = i.end.difference(i.start);
  if (d.inHours >= 1) return l.dayBarHours(d.inHours, d.inMinutes % 60);
  return durationLabel(l, d);
}

/// "24/7 video, 9:42 PM, 2 min 50 s": what a screen reader says for it.
String dayItemLabel(AppLocalizations l, TimelineItem i, String locale) =>
    l.dayBarItem(
      dayItemName(l, i),
      clockTime(i.start, locale),
      dayItemLength(l, i),
    );

/// Where a tap on the day lands: the video on the tapped row it reached,
/// and the moment in it to play.
typedef DayHit = ({TimelineItem item, DateTime at});

/// A camera's day, midnight to midnight: one row with all its video
/// ([combined], the default), or one row per source: the hub's
/// continuous video (solid) with its event clips and gaps, the SD card's
/// recordings, and cloud clips. A tap picks a moment in the video under
/// it on its row, or in the nearest one on that row within [reach] (a
/// two-minute run is half a pixel wide); a drag picks a moment and
/// letting go plays it. That moment plays from the best source holding
/// it (the cubit's). Each video is also a button for screen readers,
/// which plays that video.
class DayBar extends StatelessWidget {
  const DayBar({
    required this.from,
    required this.to,
    required this.items,
    required this.lanes,
    required this.onScrub,
    required this.onPick,
    required this.onPlayItem,
    this.at,
    this.hubLabel,
    this.combined = false,
    super.key,
  });

  final DateTime from;
  final DateTime to;
  final List<TimelineItem> items;

  /// The rows shown (the hub's always) when not [combined].
  final List<TimelineLane> lanes;

  /// Every source on one row, video in one colour.
  final bool combined;

  /// The rows drawn: one with no lane when [combined].
  List<TimelineLane?> get _rows => combined ? const [null] : lanes;
  final DateTime? at;
  final ValueChanged<DateTime> onScrub;

  /// The moment a tap or a drag picked, to play.
  final ValueChanged<DateTime> onPick;

  /// A video a screen reader activated: that one, from [at].
  final void Function(TimelineItem item, DateTime at) onPlayItem;

  /// "This phone" in Phone only.
  final String? hubLabel;

  static const laneHeight = 30.0;
  static const double laneStep = laneHeight + CsSpace.s4;

  /// The narrowest anything is drawn (a 30 s clip on a 24 h bar).
  static const minWidth = 2.0;

  /// How far from a video a tap on its row still picks it, either side:
  /// with its own width, a target of at least 48 px however short it is.
  static const reach = 24.0;

  static DateTime timeAt(DateTime from, DateTime to, double x, double width) {
    final f = width <= 0 ? 0.0 : (x / width).clamp(0.0, 1.0);
    return from.add(
      Duration(milliseconds: (to.difference(from).inMilliseconds * f).round()),
    );
  }

  static double xOf(DateTime from, DateTime to, DateTime t, double width) {
    final span = to.difference(from).inMilliseconds;
    if (span <= 0) return 0;
    return (t.difference(from).inMilliseconds / span).clamp(0.0, 1.0) * width;
  }

  /// [i] as drawn on a bar [width] wide: its left and right edges.
  static (double, double) span(
    DateTime from,
    DateTime to,
    TimelineItem i,
    double width,
  ) {
    final left = xOf(from, to, i.start, width);
    final right = xOf(from, to, i.end, width);
    return (left, math.max(right, left + minWidth));
  }

  /// What a tap at [position] (on a bar [width] wide) reaches: the video
  /// under it on its row (the best source when two overlap), else the
  /// nearest on that row within [reach], from its start (or the last
  /// minute of a long one tapped after its end). Null when the row has
  /// nothing near: the moment under the finger plays instead.
  static DayHit? hitAt({
    required List<TimelineItem> items,
    required List<TimelineLane> lanes,
    required DateTime from,
    required DateTime to,
    required Offset position,
    required double width,
    bool combined = false,
  }) {
    if (lanes.isEmpty || width <= 0) return null;
    final row = (position.dy / laneStep).floor().clamp(0, lanes.length - 1);
    final lane = combined ? null : lanes[row];
    final x = position.dx;
    final t = timeAt(from, to, x, width);
    TimelineItem? best;
    var bestGap = double.infinity;
    var bestWidth = 0.0;
    for (final i in items) {
      if (!onLane(i, lane) || !TimelineCubit.playable(i)) continue;
      final (left, right) = span(from, to, i, width);
      final gap = x < left ? left - x : (x > right ? x - right : 0.0);
      if (gap > reach) continue;
      if (gap < bestGap || (gap == bestGap && _rank(i) < _rank(best ?? i))) {
        best = i;
        bestGap = gap;
        bestWidth = right - left;
      }
    }
    if (best == null) return null;
    if (!t.isBefore(best.start) && !t.isAfter(best.end)) {
      return (item: best, at: t);
    }
    // Near it, not in it: a short one from its start; a long one from its
    // start when the tap is before it, its last minute when after.
    if (t.isBefore(best.start) || bestWidth < reach) {
      return (item: best, at: best.start);
    }
    final length = best.end.difference(best.start);
    const minute = Duration(minutes: 1);
    return (
      item: best,
      at: best.end.subtract(length < minute ? length : minute),
    );
  }

  /// The hub's own video before the cloud and the card (as the cubit).
  static int _rank(TimelineItem i) => switch (i) {
    TimelineContinuous() => 0,
    TimelineClip() => 1,
    TimelineCloud() => 2,
    TimelineSd() => 3,
    _ => 9,
  };

  void _tap(Offset position, double width) {
    final hit = hitAt(
      items: items,
      lanes: lanes,
      from: from,
      to: to,
      position: position,
      width: width,
      combined: combined,
    );
    onPick(hit?.at ?? timeAt(from, to, position.dx, width));
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final locale = Localizations.localeOf(context).toString();
    final labelStyle = t.text.caption.copyWith(color: c.inkMuted);
    String name(TimelineLane lane) => switch (lane) {
      TimelineLane.hub => hubLabel ?? l.timelineHub,
      TimelineLane.card => l.timelineCard,
      TimelineLane.cloud => l.timelineCloud,
    };
    IconData icon(TimelineLane lane) => switch (lane) {
      TimelineLane.hub => CsIconsFill.house,
      TimelineLane.card => CsIconsFill.simCard,
      TimelineLane.cloud => CsIconsFill.cloud,
    };
    final bigText = MediaQuery.textScalerOf(context).scale(10) >= 15;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            // Lane names, sized by the text (large text included); one
            // row needs none (the legend says what it shows).
            if (!combined)
              IntrinsicWidth(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    for (final lane in lanes)
                      SizedBox(
                        height: laneHeight + CsSpace.s4,
                        child: Row(
                          children: [
                            Icon(icon(lane), size: 16, color: c.inkMuted),
                            const SizedBox(width: CsSpace.s4),
                            Text(name(lane), style: labelStyle, maxLines: 1),
                            const SizedBox(width: CsSpace.s8),
                          ],
                        ),
                      ),
                  ],
                ),
              ),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  LayoutBuilder(
                    builder: (context, box) => GestureDetector(
                      key: const Key('timeline.bar'),
                      behavior: HitTestBehavior.opaque,
                      // Each video is its own button for screen readers
                      // (the painter's semantics); the list has them all.
                      excludeFromSemantics: true,
                      onTapUp: (d) => _tap(d.localPosition, box.maxWidth),
                      onHorizontalDragUpdate: (d) => onScrub(
                        timeAt(from, to, d.localPosition.dx, box.maxWidth),
                      ),
                      onHorizontalDragEnd: (_) {
                        if (at case final a?) onPick(a);
                      },
                      child: CustomPaint(
                        size: Size(box.maxWidth, _rows.length * laneStep),
                        painter: _DayPainter(
                          from: from,
                          to: to,
                          items: items,
                          lanes: _rows,
                          at: at,
                          describe: (i) => dayItemLabel(l, i, locale),
                          onActivate: (i) => onPlayItem(i, i.start),
                          textDirection: Directionality.of(context),
                          track: c.surface,
                          tick: c.line,
                          hub: c.primary,
                          card: c.inkMuted,
                          cloud: c.primary,
                          manual: c.ink,
                          gap: c.danger,
                          playhead: c.ink,
                          kind: t.badgeColor,
                          radius: t.radii.button / 2,
                          barRadius: t.radii.xs / 4,
                        ),
                      ),
                    ),
                  ),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: [
                      for (final h in axisLabels(locale, bigText: bigText))
                        Text(h, style: labelStyle),
                    ],
                  ),
                ],
              ),
            ),
          ],
        ),
      ],
    );
  }
}

class _DayPainter extends CustomPainter {
  _DayPainter({
    required this.from,
    required this.to,
    required this.items,
    required this.lanes,
    required this.at,
    required this.describe,
    required this.onActivate,
    required this.textDirection,
    required this.track,
    required this.tick,
    required this.hub,
    required this.card,
    required this.cloud,
    required this.manual,
    required this.gap,
    required this.playhead,
    required this.kind,
    required this.radius,
    required this.barRadius,
  });

  final DateTime from;
  final DateTime to;
  final List<TimelineItem> items;

  /// One entry per row; null is the combined row (every source).
  final List<TimelineLane?> lanes;
  final DateTime? at;

  /// A video's words for screen readers, and what activating it does.
  final String Function(TimelineItem) describe;
  final ValueChanged<TimelineItem> onActivate;
  final TextDirection textDirection;
  final Color track;
  final Color tick;
  final Color hub;
  final Color card;
  final Color cloud;
  final Color manual;
  final Color gap;
  final Color playhead;
  final Color Function(String kind) kind;
  final double radius;

  /// What's drawn on a lane (the theme's radius scale, like the lane).
  final double barRadius;

  double _x(DateTime t, double width) => DayBar.xOf(from, to, t, width);

  /// One button per video, as wide as a tap reaches (at least 48 px),
  /// on its own row.
  @override
  SemanticsBuilderCallback get semanticsBuilder =>
      (size) => [
        for (final (row, lane) in lanes.indexed)
          for (final i in items)
            if (onLane(i, lane) && TimelineCubit.playable(i))
              CustomPainterSemantics(
                rect: _target(i, row, size.width),
                properties: SemanticsProperties(
                  label: describe(i),
                  button: true,
                  textDirection: textDirection,
                  onTap: () => onActivate(i),
                ),
              ),
      ];

  Rect _target(TimelineItem i, int row, double width) {
    final (left, right) = DayBar.span(from, to, i, width);
    final grow = math.max<double>(0, (2 * DayBar.reach - (right - left)) / 2);
    return Rect.fromLTRB(
      left - grow,
      row * DayBar.laneStep,
      right + grow,
      row * DayBar.laneStep + DayBar.laneHeight,
    );
  }

  @override
  bool shouldRebuildSemantics(_DayPainter old) =>
      old.items != items || old.lanes != lanes || old.describe != describe;

  @override
  void paint(Canvas canvas, Size size) {
    const h = DayBar.laneHeight;
    const step = DayBar.laneStep;
    for (final (row, lane) in lanes.indexed) {
      final top = row * step;
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(0, top, size.width, h),
          Radius.circular(radius),
        ),
        Paint()..color = track,
      );
      final ticks = Paint()
        ..color = tick
        ..strokeWidth = 1;
      for (var q = 1; q < 4; q++) {
        final x = size.width * q / 4;
        canvas.drawLine(Offset(x, top + 4), Offset(x, top + h - 4), ticks);
      }
      // Wider than 2 px, so a 30 s clip shows on a 24 h bar.
      Rect bar(TimelineItem i, double inset) {
        final (left, right) = DayBar.span(from, to, i, size.width);
        return Rect.fromLTRB(left, top + inset, right, top + h - inset);
      }

      void fill(Rect r, Color color) => canvas.drawRRect(
        RRect.fromRectAndRadius(r, Radius.circular(barRadius)),
        Paint()..color = color,
      );

      final mine = items.where((i) => onLane(i, lane));
      // Continuous first, then what sits on it. On the combined row any
      // video (the card's and the cloud's too) is the hub's colour.
      for (final i in mine) {
        if (i is TimelineContinuous ||
            (lane == null && (i is TimelineSd || i is TimelineCloud))) {
          fill(bar(i, 6), hub);
        }
      }
      for (final i in mine.whereType<TimelineGap>()) {
        // At least 4 px, so a few minutes without video show on 24 h.
        final r = bar(i, 0);
        final w = r.width < 4 ? 4.0 : r.width;
        fill(Rect.fromLTWH(r.left, top + h / 2 - 3, w, 6), gap);
      }
      for (final i in mine) {
        switch (i) {
          case TimelineClip(:final kinds, :final manual):
            fill(
              bar(i, 2),
              manual ? this.manual : kind(kinds.firstOrNull ?? 'motion'),
            );
          case TimelineEvent(kind: final k):
            final r = bar(i, 4);
            canvas.drawRRect(
              RRect.fromRectAndRadius(r, Radius.circular(barRadius)),
              Paint()
                ..color = kind(k)
                ..style = PaintingStyle.stroke
                ..strokeWidth = 1.5,
            );
          case TimelineSd() when lane != null:
            fill(bar(i, 8), card);
          // A thinner bar than the hub's, as the legend draws it.
          case TimelineCloud() when lane != null:
            fill(bar(i, 11), cloud);
          case TimelineContinuous() ||
              TimelineGap() ||
              TimelineSd() ||
              TimelineCloud():
            break;
        }
      }
    }
    if (at case final a?) {
      final x = _x(a, size.width);
      canvas
        ..drawLine(
          Offset(x, 0),
          Offset(x, lanes.length * step - CsSpace.s4),
          Paint()
            ..color = playhead
            ..strokeWidth = 2,
        )
        ..drawCircle(Offset(x, 0), 4, Paint()..color = playhead);
    }
  }

  @override
  bool shouldRepaint(_DayPainter old) =>
      old.items != items ||
      old.at != at ||
      old.lanes != lanes ||
      old.hub != hub ||
      old.track != track;
}

/// The colours of the day's rows, as small swatches with their names.
class TimelineLegend extends StatelessWidget {
  const TimelineLegend({
    required this.lanes,
    this.hubLabel,
    this.combined = false,
    super.key,
  });
  final List<TimelineLane> lanes;
  final String? hubLabel;

  /// The day drawn as one row ([DayBar.combined]): video, events, gaps.
  final bool combined;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final style = t.text.caption.copyWith(color: c.inkMuted);
    // Heights in proportion to the marks on the day (the hub's bar 18,
    // the card's 14, the cloud's 8, a gap 6).
    Widget swatch(Color fill, String label, {double height = 10}) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: 14,
          height: height,
          decoration: BoxDecoration(
            color: fill,
            borderRadius: BorderRadius.circular(t.radii.xs / 3),
          ),
        ),
        const SizedBox(width: CsSpace.s4),
        Text(label, style: style),
      ],
    );
    return Wrap(
      key: const Key('timeline.legend'),
      spacing: CsSpace.s12,
      runSpacing: CsSpace.s4,
      children: [
        swatch(
          c.primary,
          combined ? l.timelinePlayer : hubLabel ?? l.timelineHub,
        ),
        swatch(c.person, l.timelineEvents),
        if (!combined && lanes.contains(TimelineLane.card))
          swatch(c.inkMuted, l.timelineCard, height: 8),
        if (!combined && lanes.contains(TimelineLane.cloud))
          swatch(c.primary, l.timelineCloud, height: 5),
        swatch(c.danger, l.timelineGap, height: 3),
      ],
    );
  }
}
