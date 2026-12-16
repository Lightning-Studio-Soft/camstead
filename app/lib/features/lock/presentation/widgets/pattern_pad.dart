import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/material.dart';

/// Widest the 3×3 grid gets.
const double patternPadMaxSize = 320;

/// A 3×3 grid of dots joined by dragging (Android's pattern). Reports the
/// dots in order as digits "0"…"8" when the finger lifts. A dot passed
/// over on the way to another joins too, as on Android.
class PatternPad extends StatefulWidget {
  const PatternPad({
    required this.onCompleted,
    this.enabled = true,
    this.errorId = 0,
    this.initialPath = const [],
    super.key,
  });

  final ValueChanged<String> onCompleted;
  final bool enabled;

  /// Changes after a wrong pattern: the path turns red, then clears.
  final int errorId;

  /// A path to show from the start (previews).
  final List<int> initialPath;

  @override
  State<PatternPad> createState() => _PatternPadState();
}

class _PatternPadState extends State<PatternPad> {
  late List<int> _path = [...widget.initialPath];
  Offset? _finger;
  bool _error = false;
  Timer? _clear;

  @override
  void didUpdateWidget(PatternPad old) {
    super.didUpdateWidget(old);
    if (old.errorId != widget.errorId) {
      setState(() => _error = true);
      _clear?.cancel();
      _clear = Timer(CsMotion.slow * 2, () {
        if (mounted) setState(_reset);
      });
    } else if (old.enabled && !widget.enabled) {
      _finger = null;
    }
  }

  void _reset() {
    _path = [];
    _finger = null;
    _error = false;
  }

  @override
  void dispose() {
    _clear?.cancel();
    super.dispose();
  }

  int? _dotAt(Offset p, double size) {
    final cell = size / 3;
    final col = (p.dx / cell).floor();
    final row = (p.dy / cell).floor();
    if (col < 0 || col > 2 || row < 0 || row > 2) return null;
    final center = Offset((col + 0.5) * cell, (row + 0.5) * cell);
    // Only near the dot, so a diagonal can pass between two.
    return (p - center).distance <= cell * 0.32 ? row * 3 + col : null;
  }

  void _add(int dot) {
    if (_path.contains(dot)) return;
    if (_path.isNotEmpty) {
      final a = _path.last;
      final (ar, ac, br, bc) = (a ~/ 3, a % 3, dot ~/ 3, dot % 3);
      // Skipping over the middle dot of a line joins it.
      if ((ar - br).abs() != 1 && (ac - bc).abs() != 1) {
        final mid = ((ar + br) ~/ 2) * 3 + (ac + bc) ~/ 2;
        if ((ar + br).isEven && (ac + bc).isEven && !_path.contains(mid)) {
          _path.add(mid);
        }
      }
    }
    _path.add(dot);
    CsHaptics.selection();
  }

  void _start(Offset p, double size) {
    if (!widget.enabled) return;
    _clear?.cancel();
    setState(() {
      _reset();
      final dot = _dotAt(p, size);
      if (dot != null) _add(dot);
      _finger = p;
    });
  }

  void _move(Offset p, double size) {
    if (!widget.enabled || _finger == null) return;
    setState(() {
      final dot = _dotAt(p, size);
      if (dot != null) _add(dot);
      _finger = p;
    });
  }

  void _end() {
    if (_finger == null) return;
    setState(() => _finger = null);
    if (!widget.enabled || _path.isEmpty) return;
    widget.onCompleted(_path.join());
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return LayoutBuilder(
      builder: (context, box) {
        final size = math.min(
          patternPadMaxSize,
          math.min(box.maxWidth, box.hasBoundedHeight ? box.maxHeight : 1e9),
        );
        return Semantics(
          label: context.l10n.lockPatternPad,
          child: SizedBox.square(
            dimension: size,
            child: GestureDetector(
              key: const Key('lock.pattern'),
              behavior: HitTestBehavior.opaque,
              // The dot under the finger counts, not where the drag
              // was recognised.
              dragStartBehavior: DragStartBehavior.down,
              onPanStart: (d) => _start(d.localPosition, size),
              onPanUpdate: (d) => _move(d.localPosition, size),
              onPanEnd: (_) => _end(),
              onPanCancel: _end,
              child: CustomPaint(
                painter: _PatternPainter(
                  path: List<int>.unmodifiable(_path),
                  finger: _finger,
                  dot: t.colors.inkMuted,
                  active: _error ? t.colors.danger : t.colors.primary,
                  halo: _error
                      ? t.colors.danger.withValues(alpha: 0.16)
                      : t.colors.primaryContainer,
                ),
              ),
            ),
          ),
        );
      },
    );
  }
}

class _PatternPainter extends CustomPainter {
  _PatternPainter({
    required this.path,
    required this.finger,
    required this.dot,
    required this.active,
    required this.halo,
  });

  final List<int> path;
  final Offset? finger;
  final Color dot;
  final Color active;
  final Color halo;

  @override
  void paint(Canvas canvas, Size size) {
    final cell = size.width / 3;
    Offset center(int i) => Offset((i % 3 + 0.5) * cell, (i ~/ 3 + 0.5) * cell);
    final line = Paint()
      ..color = active.withValues(alpha: 0.7)
      ..strokeWidth = CsSpace.s6
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..style = PaintingStyle.stroke;
    if (path.isNotEmpty) {
      final p = Path()..moveTo(center(path.first).dx, center(path.first).dy);
      for (final i in path.skip(1)) {
        p.lineTo(center(i).dx, center(i).dy);
      }
      if (finger != null) p.lineTo(finger!.dx, finger!.dy);
      canvas.drawPath(p, line);
    }
    for (var i = 0; i < 9; i++) {
      final on = path.contains(i);
      if (on) {
        canvas.drawCircle(center(i), cell * 0.22, Paint()..color = halo);
      }
      canvas.drawCircle(
        center(i),
        on ? CsSpace.s8 : CsSpace.s6,
        Paint()..color = on ? active : dot,
      );
    }
  }

  @override
  bool shouldRepaint(_PatternPainter old) =>
      old.path.length != path.length ||
      old.finger != finger ||
      old.active != active ||
      old.dot != dot ||
      old.halo != halo;
}
