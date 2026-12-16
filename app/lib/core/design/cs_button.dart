import 'package:camstead/core/design/cs_pressable.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// [contrast] is ink on the page color: black in light themes, white in dark
/// ones, as Apple asks of a "Continue with Apple" button.
enum CsButtonVariant { primary, secondary, ghost, destructive, contrast }

enum CsButtonSize { large, compact }

/// Buttons: labels ≤ 2 words. 52 tall (large) or 40 (compact). While
/// [loading], the label cross-fades to a spinner and taps are ignored.
class CsButton extends StatelessWidget {
  const CsButton({
    required this.label,
    required this.onPressed,
    this.variant = CsButtonVariant.primary,
    this.size = CsButtonSize.large,
    this.icon,
    this.loading = false,
    this.expand = true,
    this.maxLines = 1,
    super.key,
  });

  const CsButton.secondary({
    required this.label,
    required this.onPressed,
    this.size = CsButtonSize.large,
    this.icon,
    this.loading = false,
    this.expand = true,
    this.maxLines = 1,
    super.key,
  }) : variant = CsButtonVariant.secondary;

  const CsButton.ghost({
    required this.label,
    required this.onPressed,
    this.size = CsButtonSize.compact,
    this.icon,
    this.loading = false,
    this.expand = false,
    this.maxLines = 1,
    super.key,
  }) : variant = CsButtonVariant.ghost;

  const CsButton.destructive({
    required this.label,
    required this.onPressed,
    this.size = CsButtonSize.large,
    this.icon,
    this.loading = false,
    this.expand = true,
    this.maxLines = 1,
    super.key,
  }) : variant = CsButtonVariant.destructive;

  const CsButton.contrast({
    required this.label,
    required this.onPressed,
    this.size = CsButtonSize.large,
    this.icon,
    this.loading = false,
    this.expand = true,
    this.maxLines = 1,
    super.key,
  }) : variant = CsButtonVariant.contrast;

  final String label;
  final VoidCallback? onPressed;
  final CsButtonVariant variant;
  final CsButtonSize size;
  final IconData? icon;
  final bool loading;
  final bool expand;

  /// Lines the label may take before it ellipsizes (2 for long provider
  /// labels, so large text still reads "Continue with Apple").
  final int maxLines;

  /// The width a button needs to show [label] on one line at the current
  /// text size: callers stack buttons side by side only when it fits, so
  /// large text never breaks a word in two.
  static double oneLineWidth(
    BuildContext context,
    String label, {
    IconData? icon,
    CsButtonSize size = CsButtonSize.large,
  }) {
    final large = size == CsButtonSize.large;
    final painter = TextPainter(
      text: TextSpan(
        text: label,
        style: context.cs.text.label.copyWith(fontSize: large ? 16 : 14),
      ),
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
      maxLines: 1,
    )..layout();
    final text = painter.width;
    painter.dispose();
    final iconWidth = icon == null ? 0.0 : (large ? 20.0 : 18.0) + CsSpace.s8;
    final padding = 2 * (large ? CsSpace.s20 : CsSpace.s16);
    return text + iconWidth + padding;
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final enabled = onPressed != null && !loading;
    final (bg, fg) = switch (variant) {
      CsButtonVariant.primary => (c.primary, c.onPrimary),
      CsButtonVariant.secondary => (c.primaryContainer, c.onPrimaryContainer),
      CsButtonVariant.ghost => (Colors.transparent, c.primary),
      CsButtonVariant.destructive => (
        c.danger.withValues(alpha: 0.1),
        c.danger,
      ),
      CsButtonVariant.contrast => (c.ink, c.bg),
    };
    final large = size == CsButtonSize.large;
    final height = large ? 52.0 : 40.0;
    final textStyle = t.text.label.copyWith(
      color: fg,
      fontSize: large ? 16 : 14,
    );
    final label = Row(
      mainAxisSize: expand ? MainAxisSize.max : MainAxisSize.min,
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        if (icon != null) ...[
          Icon(icon, size: large ? 20 : 18, color: fg),
          const SizedBox(width: CsSpace.s8),
        ],
        Flexible(
          child: Text(
            this.label,
            style: textStyle,
            maxLines: maxLines,
            overflow: TextOverflow.ellipsis,
            textAlign: TextAlign.center,
          ),
        ),
      ],
    );
    final content = AnimatedSwitcher(
      duration: CsMotion.of(context, CsMotion.fast),
      transitionBuilder: (child, a) => FadeTransition(
        opacity: a,
        child: ScaleTransition(
          scale: Tween<double>(begin: 0.85, end: 1).animate(a),
          child: child,
        ),
      ),
      child: loading
          ? SizedBox.square(
              key: const ValueKey('loading'),
              dimension: 20,
              child: CircularProgressIndicator(strokeWidth: 2.4, color: fg),
            )
          : KeyedSubtree(key: const ValueKey('label'), child: label),
    );
    final box = AnimatedContainer(
      duration: CsMotion.of(context, CsMotion.fast),
      constraints: BoxConstraints(minHeight: height),
      padding: EdgeInsets.symmetric(
        horizontal: large ? CsSpace.s20 : CsSpace.s16,
        vertical: CsSpace.s8,
      ),
      decoration: BoxDecoration(
        color: enabled || loading ? bg : bg.withValues(alpha: bg.a * 0.45),
        borderRadius: t.radii.buttonBr,
        boxShadow: variant == CsButtonVariant.primary && enabled
            ? [
                BoxShadow(
                  color: c.primary.withValues(alpha: t.isDark ? 0.3 : 0.26),
                  blurRadius: 16,
                  offset: const Offset(0, 6),
                ),
              ]
            : null,
      ),
      child: Center(
        widthFactor: expand ? null : 1,
        heightFactor: 1,
        child: Opacity(opacity: enabled || loading ? 1 : 0.55, child: content),
      ),
    );
    return ConstrainedBox(
      constraints: const BoxConstraints(minHeight: 48, minWidth: 48),
      child: CsPressable(
        enabled: enabled,
        semanticsLabel: this.label,
        borderRadius: t.radii.buttonBr,
        onTap: enabled ? onPressed : null,
        child: ExcludeSemantics(child: box),
      ),
    );
  }
}

/// Round icon button: on the page ([CsCircleVariant.surface]), on video
/// ([CsCircleVariant.scrim]) or filled ([CsCircleVariant.primary]).
enum CsCircleVariant { surface, scrim, primary }

class CsCircleButton extends StatelessWidget {
  const CsCircleButton({
    required this.icon,
    required this.onPressed,
    required this.semanticsLabel,
    this.variant = CsCircleVariant.surface,
    this.size = 44,
    this.selected = false,
    super.key,
  });

  final IconData icon;
  final VoidCallback? onPressed;
  final String semanticsLabel;
  final CsCircleVariant variant;
  final double size;
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    final (bg, fg) = switch (variant) {
      CsCircleVariant.surface =>
        selected
            ? (c.primaryContainer, c.onPrimaryContainer)
            : (c.surface, c.ink),
      CsCircleVariant.scrim =>
        selected
            ? (c.onScrim, c.scrim)
            : (c.scrim.withValues(alpha: 0.55), c.onScrim),
      CsCircleVariant.primary => (c.primary, c.onPrimary),
    };
    return Tooltip(
      message: semanticsLabel,
      child: CsPressable(
        onTap: onPressed,
        pressedScale: 0.9,
        borderRadius: context.cs.radii.pillBr,
        semanticsLabel: semanticsLabel,
        child: SizedBox.square(
          dimension: size < 48 ? 48 : size,
          child: Center(
            child: AnimatedContainer(
              duration: CsMotion.of(context, CsMotion.fast),
              width: size,
              height: size,
              decoration: BoxDecoration(color: bg, shape: BoxShape.circle),
              child: Icon(icon, size: size * 0.48, color: fg),
            ),
          ),
        ),
      ),
    );
  }
}
