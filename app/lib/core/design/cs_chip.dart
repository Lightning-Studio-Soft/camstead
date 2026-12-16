import 'package:camstead/core/design/cs_pressable.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Selectable chip: selected = primaryContainer fill + primary outline.
class CsChip extends StatelessWidget {
  const CsChip({
    required this.label,
    this.selected = false,
    this.onTap,
    this.icon,
    this.trailingIcon,
    this.solid = false,
    super.key,
  });

  final String label;
  final bool selected;
  final VoidCallback? onTap;
  final IconData? icon;
  final IconData? trailingIcon;

  /// A choice that is on fills with the primary color (a day, a toggle
  /// among equals) rather than the soft container a filter wears.
  final bool solid;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final fg = selected ? (solid ? c.onPrimary : c.onPrimaryContainer) : c.ink;
    return Semantics(
      selected: selected,
      child: CsPressable(
        semanticsLabel: label,
        haptic: CsPressHaptic.selection,
        onTap: onTap,
        child: AnimatedContainer(
          duration: CsMotion.of(context, CsMotion.fast),
          curve: CsMotion.fastCurve,
          constraints: const BoxConstraints(minHeight: 40),
          padding: const EdgeInsets.symmetric(
            horizontal: CsSpace.s12,
            vertical: CsSpace.s8,
          ),
          decoration: BoxDecoration(
            color: selected
                ? (solid ? c.primary : c.primaryContainer)
                : c.surface,
            borderRadius: t.radii.chipBr,
            border: Border.all(
              color: selected ? c.primary : Colors.transparent,
              width: 1.5,
            ),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            // In a wider box (a grid of choices) the word stays centred.
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              if (icon != null) ...[
                Icon(icon, size: 16, color: selected ? c.primary : c.inkMuted),
                const SizedBox(width: CsSpace.s6),
              ],
              Flexible(
                child: ExcludeSemantics(
                  child: Text(
                    label,
                    style: t.text.label.copyWith(
                      color: fg,
                      fontWeight: selected ? FontWeight.w700 : null,
                    ),
                  ),
                ),
              ),
              if (trailingIcon != null) ...[
                const SizedBox(width: CsSpace.s4),
                Icon(trailingIcon, size: 14, color: fg),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
