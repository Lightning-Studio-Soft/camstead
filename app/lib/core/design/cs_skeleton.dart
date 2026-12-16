import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Sweeps a soft highlight across [child] (a placeholder shape) to say
/// "loading". Reduce motion: no sweep.
class CsShimmer extends StatefulWidget {
  const CsShimmer({required this.child, this.enabled = true, super.key});

  final Widget child;
  final bool enabled;

  @override
  State<CsShimmer> createState() => _CsShimmerState();
}

class _CsShimmerState extends State<CsShimmer>
    with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1400),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _sync();
  }

  @override
  void didUpdateWidget(CsShimmer old) {
    super.didUpdateWidget(old);
    _sync();
  }

  void _sync() {
    final run = widget.enabled && !CsMotion.reduce(context);
    if (run && !_c.isAnimating) {
      _c.repeat();
    } else if (!run && _c.isAnimating) {
      _c.stop();
    }
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (!widget.enabled || CsMotion.reduce(context)) return widget.child;
    final t = context.cs;
    final highlight = t.isDark
        ? t.colors.ink.withValues(alpha: 0.10)
        : t.colors.surfaceRaised.withValues(alpha: 0.75);
    return AnimatedBuilder(
      animation: _c,
      builder: (context, child) {
        final x = -1.5 + 3 * _c.value;
        return ShaderMask(
          blendMode: BlendMode.srcATop,
          shaderCallback: (rect) => LinearGradient(
            begin: Alignment(x - 0.6, -0.3),
            end: Alignment(x + 0.6, 0.3),
            colors: [
              highlight.withValues(alpha: 0),
              highlight,
              highlight.withValues(alpha: 0),
            ],
            stops: const [0, 0.5, 1],
          ).createShader(rect),
          child: child,
        );
      },
      child: widget.child,
    );
  }
}

/// A shimmering placeholder block.
class CsSkeleton extends StatelessWidget {
  const CsSkeleton({
    this.width,
    this.height = 16,
    this.radius,
    this.circle = false,
    super.key,
  });

  final double? width;
  final double height;
  final BorderRadius? radius;
  final bool circle;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return CsShimmer(
      child: Container(
        width: width,
        height: height,
        decoration: BoxDecoration(
          color: t.colors.surface,
          shape: circle ? BoxShape.circle : BoxShape.rectangle,
          borderRadius: circle ? null : (radius ?? t.radii.xsBr),
        ),
      ),
    );
  }
}
