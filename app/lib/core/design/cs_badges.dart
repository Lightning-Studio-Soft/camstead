import 'package:camstead/core/design/cs_icons.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// The icon for a detection kind.
IconData detectionIcon(String kind, {bool fill = true}) => switch (kind) {
  'person' => fill ? CsIconsFill.person : CsIcons.person,
  'visitor' => fill ? CsIconsFill.doorOpen : CsIcons.doorOpen,
  'pet' => fill ? CsIconsFill.pawPrint : CsIcons.pawPrint,
  'vehicle' => fill ? CsIconsFill.car : CsIcons.car,
  'cry' => fill ? CsIconsFill.baby : CsIcons.baby,
  'sound' => fill ? CsIconsFill.speakerHigh : CsIcons.speakerHigh,
  _ => fill ? CsIconsFill.personSimpleRun : CsIcons.personSimpleRun,
};

/// A detection badge: colored pill with the kind's icon and label. Pops in
/// on a spring when it first appears.
class CsActivityBadge extends StatelessWidget {
  const CsActivityBadge({
    required this.kind,
    required this.label,
    this.compact = false,
    super.key,
  });

  final String kind;
  final String label;

  /// Icon only (small tiles); the label is still announced.
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final bg = t.badgeColor(kind);
    return CsPop(
      child: Semantics(
        label: label,
        child: Container(
          padding: EdgeInsets.symmetric(
            horizontal: compact ? CsSpace.s6 : CsSpace.s8,
            vertical: CsSpace.s4,
          ),
          decoration: BoxDecoration(color: bg, borderRadius: t.radii.pillBr),
          child: ExcludeSemantics(
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(detectionIcon(kind), size: 13, color: t.colors.onBadge),
                if (!compact) ...[
                  const SizedBox(width: CsSpace.s4),
                  Flexible(
                    child: Text(
                      label,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: t.text.badge,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// "LIVE" over video: a red dot whose halo pulses. Reduce motion: still.
class CsLiveBadge extends StatefulWidget {
  const CsLiveBadge({required this.label, this.active = true, super.key});

  final String label;

  /// Grey dot, no pulse (connecting).
  final bool active;

  @override
  State<CsLiveBadge> createState() => _CsLiveBadgeState();
}

class _CsLiveBadgeState extends State<CsLiveBadge>
    with SingleTickerProviderStateMixin {
  late final AnimationController _pulse = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1600),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _sync();
  }

  @override
  void didUpdateWidget(CsLiveBadge old) {
    super.didUpdateWidget(old);
    _sync();
  }

  void _sync() {
    final run = widget.active && !CsMotion.reduce(context);
    if (run && !_pulse.isAnimating) _pulse.repeat();
    if (!run && _pulse.isAnimating) _pulse.stop();
  }

  @override
  void dispose() {
    _pulse.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final dot = widget.active ? c.live : c.onScrim.withValues(alpha: 0.6);
    return Semantics(
      label: widget.label,
      child: Container(
        padding: const EdgeInsets.fromLTRB(
          CsSpace.s8,
          CsSpace.s4,
          CsSpace.s12,
          CsSpace.s4,
        ),
        decoration: BoxDecoration(
          color: c.scrim.withValues(alpha: 0.55),
          borderRadius: t.radii.pillBr,
        ),
        child: ExcludeSemantics(
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              SizedBox.square(
                dimension: 14,
                child: AnimatedBuilder(
                  animation: _pulse,
                  builder: (context, _) => CustomPaint(
                    painter: _DotPainter(color: dot, t: _pulse.value),
                  ),
                ),
              ),
              const SizedBox(width: CsSpace.s6),
              Text(
                widget.label,
                style: t.text.badge.copyWith(
                  color: c.onScrim,
                  letterSpacing: 1,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _DotPainter extends CustomPainter {
  _DotPainter({required this.color, required this.t});
  final Color color;
  final double t;

  @override
  void paint(Canvas canvas, Size size) {
    final center = size.center(Offset.zero);
    if (t > 0) {
      canvas.drawCircle(
        center,
        4 + 3 * t,
        Paint()..color = color.withValues(alpha: 0.45 * (1 - t)),
      );
    }
    canvas.drawCircle(center, 4, Paint()..color = color);
  }

  @override
  bool shouldRepaint(_DotPainter old) => old.t != t || old.color != color;
}

/// Scales [child] in from [from] on a spring the first time it builds.
class CsPop extends StatefulWidget {
  const CsPop({required this.child, this.from = 0.6, super.key});
  final Widget child;
  final double from;

  @override
  State<CsPop> createState() => _CsPopState();
}

class _CsPopState extends State<CsPop> with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(
    vsync: this,
    duration: CsSprings.pop.duration,
  );

  var _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_started) return;
    _started = true;
    if (CsMotion.reduce(context)) {
      _c.value = 1;
    } else {
      _c.forward();
    }
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scale = Tween<double>(
      begin: widget.from,
      end: 1,
    ).animate(CurvedAnimation(parent: _c, curve: CsSprings.pop));
    final fade = CurvedAnimation(
      parent: _c,
      curve: const Interval(0, 0.4, curve: Curves.easeOut),
    );
    return FadeTransition(
      opacity: fade,
      child: ScaleTransition(scale: scale, child: widget.child),
    );
  }
}

/// A small play mark on an event thumbnail that has a clip.
class CsClipBadge extends StatelessWidget {
  const CsClipBadge({super.key});

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    return Container(
      padding: const EdgeInsets.all(CsSpace.s4),
      decoration: BoxDecoration(
        color: c.scrim.withValues(alpha: 0.6),
        shape: BoxShape.circle,
      ),
      child: Icon(CsIconsFill.play, size: 12, color: c.onScrim),
    );
  }
}
