import 'package:camstead/core/design/cs_pressable.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Raised surface with a soft tinted shadow. Tappable when [onTap] is set.
class CsCard extends StatelessWidget {
  const CsCard({
    required this.child,
    this.onTap,
    this.padding = const EdgeInsets.all(CsSpace.card),
    this.color,
    this.gradient,
    this.semanticsLabel,
    this.flat = false,
    this.clip = false,
    super.key,
  });

  final Widget child;
  final VoidCallback? onTap;
  final EdgeInsetsGeometry padding;
  final Color? color;
  final Gradient? gradient;
  final String? semanticsLabel;

  /// No shadow; uses `surface` (cards on cards, grouped rows).
  final bool flat;

  /// Clip the child to the card's corners (pictures).
  final bool clip;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final box = Container(
      padding: padding,
      clipBehavior: clip ? Clip.antiAlias : Clip.none,
      decoration: BoxDecoration(
        color: gradient == null
            ? (color ?? (flat ? t.colors.surface : t.colors.surfaceRaised))
            : null,
        gradient: gradient,
        borderRadius: t.radii.cardBr,
        boxShadow: flat ? null : t.shadowSoft,
        border: t.isDark && !flat
            ? Border.all(color: t.colors.line.withValues(alpha: 0.7))
            : null,
      ),
      child: child,
    );
    if (onTap == null) {
      return semanticsLabel == null
          ? box
          : Semantics(container: true, label: semanticsLabel, child: box);
    }
    return CsPressable(
      onTap: onTap,
      pressedScale: 0.98,
      semanticsLabel: semanticsLabel,
      child: box,
    );
  }
}
