import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_picture.dart';
import 'package:flutter/material.dart';

/// A stroke of the brush, in cells: from one point to the next, and the
/// brush's half-size in columns and rows.
typedef ZoneStroke = void Function(
  double fromCol,
  double fromRow,
  double toCol,
  double toRow,
  double radiusCols,
  double radiusRows,
);

/// The zone's grid over the picture: cells that count tinted in [tint],
/// the rest shaded. With [onStroke], a finger paints it.
class ZoneCanvas extends StatefulWidget {
  const ZoneCanvas({
    required this.zone,
    required this.tint,
    this.onStroke,
    this.brush = 14,
    super.key,
  });

  final DetectionZone zone;
  final Color tint;
  final ZoneStroke? onStroke;

  /// The brush's radius in logical pixels.
  final double brush;

  @override
  State<ZoneCanvas> createState() => _ZoneCanvasState();
}

class _ZoneCanvasState extends State<ZoneCanvas> {
  Offset? _last;

  (double, double) _cell(Offset p, Size size) => (
    p.dx / size.width * widget.zone.cols,
    p.dy / size.height * widget.zone.rows,
  );

  void _paint(Offset to, Size size) {
    final stroke = widget.onStroke;
    if (stroke == null || size.isEmpty) return;
    final from = _last ?? to;
    _last = to;
    final (fc, fr) = _cell(from, size);
    final (tc, tr) = _cell(to, size);
    stroke(
      fc,
      fr,
      tc,
      tr,
      widget.brush / size.width * widget.zone.cols,
      widget.brush / size.height * widget.zone.rows,
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return LayoutBuilder(
      builder: (context, box) {
        final size = box.biggest;
        final painter = CustomPaint(
          size: size,
          painter: ZonePainter(
            zone: widget.zone,
            tint: widget.tint,
            shade: t.colors.scrim,
            line: t.colors.onScrim,
          ),
        );
        if (widget.onStroke == null) return painter;
        return RawGestureDetector(
          gestures: {
            EagerPan: GestureRecognizerFactoryWithHandlers<EagerPan>(
              EagerPan.new,
              (r) => r
                ..onDown = ((d) {
                  _last = null;
                  _paint(d.localPosition, size);
                })
                ..onUpdate = ((d) => _paint(d.localPosition, size))
                ..onEnd = ((_) => _last = null)
                ..onCancel = (() => _last = null),
            ),
          },
          child: painter,
        );
      },
    );
  }
}

/// Paints [zone] a row at a time, a rectangle per run of equal cells.
class ZonePainter extends CustomPainter {
  ZonePainter({
    required this.zone,
    required this.tint,
    required this.shade,
    required this.line,
  });

  final DetectionZone zone;
  final Color tint;
  final Color shade;
  final Color line;

  @override
  void paint(Canvas canvas, Size size) {
    if (zone.cols == 0 || zone.rows == 0) return;
    final cw = size.width / zone.cols;
    final ch = size.height / zone.rows;
    final on = Paint()..color = tint.withValues(alpha: 0.26);
    final off = Paint()..color = shade.withValues(alpha: 0.72);
    for (var r = 0; r < zone.rows; r++) {
      var start = 0;
      for (var c = 1; c <= zone.cols; c++) {
        if (c < zone.cols && zone.on(c, r) == zone.on(start, r)) continue;
        canvas.drawRect(
          Rect.fromLTRB(start * cw, r * ch, c * cw, (r + 1) * ch),
          zone.on(start, r) ? on : off,
        );
        start = c;
      }
    }
    // A light grid every five cells, so painting has a sense of scale.
    final grid = Paint()
      ..color = line.withValues(alpha: 0.16)
      ..strokeWidth = 1;
    for (var c = 5; c < zone.cols; c += 5) {
      canvas.drawLine(Offset(c * cw, 0), Offset(c * cw, size.height), grid);
    }
    for (var r = 5; r < zone.rows; r += 5) {
      canvas.drawLine(Offset(0, r * ch), Offset(size.width, r * ch), grid);
    }
  }

  @override
  bool shouldRepaint(ZonePainter old) =>
      old.zone != zone ||
      old.tint != tint ||
      old.shade != shade ||
      old.line != line;
}
