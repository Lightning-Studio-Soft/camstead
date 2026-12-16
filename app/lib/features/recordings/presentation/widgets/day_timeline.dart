import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:flutter/material.dart';

/// A day from midnight to midnight with each recording as a mark; the
/// selected one stands out. Tapping picks the nearest recording.
class DayTimeline extends StatelessWidget {
  const DayTimeline({
    required this.day,
    required this.recordings,
    required this.onSelected,
    this.selected,
    super.key,
  });

  /// Local midnight.
  final DateTime day;
  final List<Recording> recordings;
  final Recording? selected;
  final ValueChanged<Recording> onSelected;

  double _fraction(DateTime t) =>
      (t.toLocal().difference(day).inSeconds / 86400).clamp(0.0, 1.0);

  void _tap(double x, double width) {
    if (recordings.isEmpty || width <= 0) return;
    final at = x / width;
    Recording? best;
    var gap = double.infinity;
    for (final r in recordings) {
      final d = (_fraction(r.start) - at).abs();
      if (d < gap) {
        gap = d;
        best = r;
      }
    }
    if (best != null) onSelected(best);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    return LayoutBuilder(
      builder: (context, box) => GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTapUp: (d) => _tap(d.localPosition.dx, box.maxWidth),
        onHorizontalDragUpdate: (d) => _tap(d.localPosition.dx, box.maxWidth),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SizedBox(
              height: 44,
              child: CustomPaint(
                painter: _TimelinePainter(
                  marks: [
                    for (final r in recordings)
                      (_fraction(r.start), _fraction(r.end)),
                  ],
                  selected: selected == null
                      ? null
                      : (_fraction(selected!.start), _fraction(selected!.end)),
                  track: c.surface,
                  mark: c.primary.withValues(alpha: 0.55),
                  highlight: c.primary,
                  tick: c.line,
                  radius: t.radii.button,
                ),
              ),
            ),
            const SizedBox(height: CsSpace.s4),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                for (final h in const ['0', '6', '12', '18', '24'])
                  Text(h, style: t.text.caption.copyWith(color: c.inkMuted)),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

class _TimelinePainter extends CustomPainter {
  _TimelinePainter({
    required this.marks,
    required this.selected,
    required this.track,
    required this.mark,
    required this.highlight,
    required this.tick,
    required this.radius,
  });

  final List<(double, double)> marks;
  final (double, double)? selected;
  final Color track;
  final Color mark;
  final Color highlight;
  final Color tick;
  final double radius;

  @override
  void paint(Canvas canvas, Size size) {
    final r = Radius.circular(radius);
    canvas.drawRRect(
      RRect.fromRectAndRadius(Offset.zero & size, r),
      Paint()..color = track,
    );
    final ticks = Paint()
      ..color = tick
      ..strokeWidth = 1;
    for (var h = 6; h < 24; h += 6) {
      final x = size.width * h / 24;
      canvas.drawLine(Offset(x, 6), Offset(x, size.height - 6), ticks);
    }
    // At least 2 px wide, so a 30 s recording shows on a 24 h bar.
    void bar((double, double) m, Color color, double inset) {
      final left = m.$1 * size.width;
      final width = ((m.$2 - m.$1) * size.width).clamp(2.0, size.width);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(left, inset, width, size.height - inset * 2),
          const Radius.circular(1),
        ),
        Paint()..color = color,
      );
    }

    for (final m in marks) {
      bar(m, mark, 10);
    }
    if (selected case final s?) {
      bar((s.$1, s.$1), highlight, 4);
    }
  }

  @override
  bool shouldRepaint(_TimelinePainter old) =>
      old.marks != marks ||
      old.selected != selected ||
      old.mark != mark ||
      old.highlight != highlight;
}
