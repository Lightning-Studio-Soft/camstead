import 'package:camstead/core/design/design.dart';
import 'package:flutter/material.dart';

/// Welcome's illustration, drawn from theme tokens: a camera tile in the
/// primary color, rings that ripple out once, and a few badges popping in
/// around it. Plays once (no endless motion).
class WelcomeArt extends StatefulWidget {
  const WelcomeArt({
    required this.liveLabel,
    required this.personLabel,
    super.key,
  });

  final String liveLabel;
  final String personLabel;

  @override
  State<WelcomeArt> createState() => _WelcomeArtState();
}

class _WelcomeArtState extends State<WelcomeArt>
    with SingleTickerProviderStateMixin {
  late final AnimationController _rings = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1600),
  );
  var _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_started) return;
    _started = true;
    if (CsMotion.reduce(context)) {
      _rings.value = 1;
    } else {
      _rings.forward();
    }
  }

  @override
  void dispose() {
    _rings.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    return ExcludeSemantics(
      child: AspectRatio(
        aspectRatio: 1.25,
        child: LayoutBuilder(
          builder: (context, box) {
            final size = box.maxHeight * 0.42;
            return Stack(
              alignment: Alignment.center,
              clipBehavior: Clip.none,
              children: [
                AnimatedBuilder(
                  animation: _rings,
                  builder: (context, _) => CustomPaint(
                    size: box.biggest,
                    painter: _RingsPainter(
                      color: c.primary,
                      t: Curves.easeOutCubic.transform(_rings.value),
                    ),
                  ),
                ),
                CsPop(
                  from: 0.7,
                  child: Container(
                    width: size,
                    height: size,
                    decoration: BoxDecoration(
                      gradient: LinearGradient(
                        begin: Alignment.topLeft,
                        end: Alignment.bottomRight,
                        colors: [
                          Color.lerp(c.primary, c.surfaceRaised, 0.18)!,
                          c.primary,
                        ],
                      ),
                      borderRadius: BorderRadius.circular(t.radii.card * 1.4),
                      boxShadow: [
                        BoxShadow(
                          color: c.primary.withValues(alpha: 0.35),
                          blurRadius: 32,
                          offset: const Offset(0, 14),
                        ),
                      ],
                    ),
                    child: Icon(
                      CsIconsFill.videoCamera,
                      size: size * 0.46,
                      color: c.onPrimary,
                    ),
                  ),
                ),
                Positioned(
                  top: box.maxHeight * 0.12,
                  right: box.maxWidth * 0.12,
                  child: CsEntrance(
                    index: 3,
                    child: CsLiveBadge(label: widget.liveLabel, active: false),
                  ),
                ),
                Positioned(
                  bottom: box.maxHeight * 0.14,
                  left: box.maxWidth * 0.1,
                  child: CsEntrance(
                    index: 5,
                    child: CsActivityBadge(
                      kind: 'person',
                      label: widget.personLabel,
                    ),
                  ),
                ),
                Positioned(
                  bottom: box.maxHeight * 0.2,
                  right: box.maxWidth * 0.14,
                  child: CsEntrance(
                    index: 7,
                    child: Container(
                      padding: const EdgeInsets.all(CsSpace.s8),
                      decoration: BoxDecoration(
                        color: c.surfaceRaised,
                        shape: BoxShape.circle,
                        boxShadow: t.shadowSoft,
                      ),
                      child: Icon(
                        CsIconsFill.shieldCheck,
                        size: 22,
                        color: c.success,
                      ),
                    ),
                  ),
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}

class _RingsPainter extends CustomPainter {
  _RingsPainter({required this.color, required this.t});
  final Color color;
  final double t;

  @override
  void paint(Canvas canvas, Size size) {
    final center = size.center(Offset.zero);
    final base = size.shortestSide * 0.3;
    for (var i = 0; i < 3; i++) {
      final k = ((t - i * 0.15) / 0.7).clamp(0.0, 1.0);
      if (k == 0) continue;
      final r = base + (size.shortestSide * 0.06) * (i + 1) * k;
      canvas.drawCircle(
        center,
        r,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.5
          ..color = color.withValues(alpha: (0.28 - i * 0.07) * k),
      );
    }
  }

  @override
  bool shouldRepaint(_RingsPainter old) => old.t != t || old.color != color;
}
