import 'dart:math' as math;

import 'package:camstead/core/haptics/haptics.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

class CsSegment<T> {
  const CsSegment({
    required this.value,
    required this.label,
    this.icon,
    this.key,
  });
  final T value;
  final String label;
  final IconData? icon;
  final Key? key;
}

/// A segmented control whose thumb slides between options on a spring
/// ([CsSprings.thumb]). Equal-width segments; labels wrap at large text.
class CsSegmented<T> extends StatelessWidget {
  const CsSegmented({
    required this.segments,
    required this.selected,
    required this.onChanged,
    super.key,
  });

  final List<CsSegment<T>> segments;
  final T selected;
  final ValueChanged<T> onChanged;

  /// How wide [labels] (no icons) must be for none of them to shrink: for a
  /// row that scrolls instead, its labels all one size.
  static double widthFor(BuildContext context, List<String> labels) {
    final style = context.cs.text.label.copyWith(fontWeight: FontWeight.w700);
    var widest = 0.0;
    for (final label in labels) {
      final p = TextPainter(
        text: TextSpan(text: label, style: style),
        textDirection: Directionality.of(context),
        textScaler: MediaQuery.textScalerOf(context),
        maxLines: 1,
      )..layout();
      widest = math.max(widest, p.width.ceilToDouble());
      p.dispose();
    }
    return (widest + 2 * _labelInset) * labels.length + 2 * CsSpace.s4;
  }

  static const double _labelInset = CsSpace.s6;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final index = segments.indexWhere((s) => s.value == selected);
    final reduce = CsMotion.reduce(context);
    return Container(
      padding: const EdgeInsets.all(CsSpace.s4),
      decoration: BoxDecoration(
        color: c.surface,
        borderRadius: BorderRadius.circular(t.radii.button + CsSpace.s4),
      ),
      child: LayoutBuilder(
        builder: (context, box) {
          final w = box.maxWidth / segments.length;
          return Stack(
            children: [
              if (index >= 0)
                AnimatedPositioned(
                  duration: reduce
                      ? CsMotion.reduced
                      : CsSprings.thumb.duration,
                  curve: reduce ? Curves.linear : CsSprings.thumb,
                  left: w * index,
                  width: w,
                  top: 0,
                  bottom: 0,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: c.surfaceRaised,
                      borderRadius: t.radii.buttonBr,
                      boxShadow: t.shadowSoft,
                    ),
                  ),
                ),
              Row(
                children: [
                  for (final (i, s) in segments.indexed)
                    Expanded(
                      child: Semantics(
                        key: s.key,
                        button: true,
                        selected: i == index,
                        label: s.label,
                        child: GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onTap: () {
                            if (i == index) return;
                            CsHaptics.selection();
                            onChanged(s.value);
                          },
                          child: ConstrainedBox(
                            constraints: const BoxConstraints(minHeight: 44),
                            child: Padding(
                              padding: const EdgeInsets.symmetric(
                                horizontal: _labelInset,
                                vertical: CsSpace.s8,
                              ),
                              child: ExcludeSemantics(
                                child: _Label(segment: s, selected: i == index),
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ],
          );
        },
      ),
    );
  }
}

class _Label<T> extends StatelessWidget {
  const _Label({required this.segment, required this.selected});
  final CsSegment<T> segment;
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final color = selected ? t.colors.ink : t.colors.inkMuted;
    final style = t.text.label.copyWith(
      color: color,
      fontWeight: selected ? FontWeight.w700 : FontWeight.w600,
    );
    // The icon stays beside the label at every text size, and the label is
    // one line: when the pair is too wide for its segment it shrinks to
    // fit, never breaking a word in two.
    return FittedBox(
      fit: BoxFit.scaleDown,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (segment.icon != null)
            TweenAnimationBuilder<Color?>(
              tween: ColorTween(end: selected ? t.colors.primary : color),
              duration: CsMotion.of(context, CsMotion.fast),
              builder: (context, c, _) =>
                  Icon(segment.icon, size: 18, color: c),
            ),
          if (segment.icon != null) const SizedBox(width: CsSpace.s6),
          AnimatedDefaultTextStyle(
            duration: CsMotion.of(context, CsMotion.fast),
            style: style,
            textAlign: TextAlign.center,
            child: Text(
              segment.label,
              maxLines: 1,
              softWrap: false,
              textAlign: TextAlign.center,
            ),
          ),
        ],
      ),
    );
  }
}
