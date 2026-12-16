import 'dart:math' as math;

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:flutter/material.dart';

/// A theme drawn as a miniature of the app (header wash, Home/Away pill,
/// two camera tiles with a live dot and a badge, the tab bar), painted only
/// with that theme's colors and corner radius, so the user sees the real
/// thing before choosing it.
///
/// [split] draws two themes cut diagonally (the "Auto" card: day / night).
class ThemePreviewCard extends StatelessWidget {
  const ThemePreviewCard({
    required this.spec,
    required this.label,
    required this.selected,
    required this.onTap,
    this.split,
    this.onLongPressStart,
    this.onLongPressEnd,
    super.key,
  });

  final ThemeSpec spec;
  final ThemeSpec? split;
  final String label;
  final bool selected;
  final VoidCallback onTap;
  final VoidCallback? onLongPressStart;
  final VoidCallback? onLongPressEnd;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final radius = t.radii.card;
    final border = selected ? 2.5 : 1.0;
    return Semantics(
      button: true,
      selected: selected,
      label: label,
      child: GestureDetector(
        onLongPressStart: onLongPressStart == null
            ? null
            : (_) => onLongPressStart!(),
        onLongPressEnd: onLongPressEnd == null
            ? null
            : (_) => onLongPressEnd!(),
        child: CsPressable(
          onTap: onTap,
          haptic: CsPressHaptic.selection,
          pressedScale: 0.95,
          button: false,
          child: ExcludeSemantics(
            child: AnimatedContainer(
              duration: CsMotion.of(context, CsMotion.fast),
              decoration: BoxDecoration(
                color: c.surfaceRaised,
                borderRadius: BorderRadius.circular(radius),
                border: Border.all(
                  color: selected ? c.primary : c.line,
                  width: border,
                ),
                boxShadow: selected ? t.shadowSoft : null,
              ),
              child: ClipRRect(
                borderRadius: BorderRadius.circular(
                  math.max(0, radius - border),
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Expanded(
                      child: Stack(
                        fit: StackFit.expand,
                        children: [
                          _Miniature(spec: spec),
                          if (split != null)
                            ClipPath(
                              clipper: _Diagonal(),
                              child: _Miniature(spec: split!),
                            ),
                          PositionedDirectional(
                            top: CsSpace.s6,
                            end: CsSpace.s6,
                            child: AnimatedSwitcher(
                              duration: CsMotion.of(context, CsMotion.fast),
                              transitionBuilder: (child, a) =>
                                  ScaleTransition(scale: a, child: child),
                              child: selected
                                  ? DecoratedBox(
                                      key: const ValueKey('on'),
                                      decoration: BoxDecoration(
                                        color: c.surfaceRaised,
                                        shape: BoxShape.circle,
                                      ),
                                      child: Icon(
                                        CsIconsFill.checkCircle,
                                        size: 22,
                                        color: c.primary,
                                      ),
                                    )
                                  : const SizedBox(key: ValueKey('off')),
                            ),
                          ),
                        ],
                      ),
                    ),
                    Padding(
                      padding: const EdgeInsets.fromLTRB(
                        CsSpace.s8,
                        CsSpace.s8,
                        CsSpace.s8,
                        CsSpace.s8,
                      ),
                      child: Text(
                        label,
                        // Large text: a long name takes a second line.
                        maxLines:
                            MediaQuery.textScalerOf(context).scale(16) > 20
                            ? 2
                            : 1,
                        overflow: TextOverflow.ellipsis,
                        style: t.text.label,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _Diagonal extends CustomClipper<Path> {
  @override
  Path getClip(Size size) => Path()
    ..moveTo(size.width, 0)
    ..lineTo(size.width, size.height)
    ..lineTo(0, size.height)
    ..close();

  @override
  bool shouldReclip(_Diagonal oldClipper) => false;
}

/// The app in miniature, in [spec]'s colors.
class _Miniature extends StatelessWidget {
  const _Miniature({required this.spec});
  final ThemeSpec spec;

  @override
  Widget build(BuildContext context) {
    final c = spec.colors;
    final r = spec.radiusScale;
    BorderRadius br(double v) => BorderRadius.circular(v * r);
    Widget tile({required bool badge}) => Expanded(
      child: Container(
        decoration: BoxDecoration(
          borderRadius: br(5),
          gradient: LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [
              Color.lerp(c.surface, c.primary, 0.18)!,
              Color.lerp(c.surface, c.scrim, 0.35)!,
            ],
          ),
        ),
        padding: const EdgeInsets.all(3),
        child: Align(
          alignment: Alignment.topLeft,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 5,
                height: 5,
                decoration: BoxDecoration(
                  color: c.live,
                  shape: BoxShape.circle,
                ),
              ),
              if (badge) ...[
                const SizedBox(width: 2),
                Container(
                  width: 10,
                  height: 5,
                  decoration: BoxDecoration(
                    color: c.person,
                    borderRadius: BorderRadius.circular(3),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
    return ColoredBox(
      color: c.bg,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Container(
            padding: const EdgeInsets.fromLTRB(8, 8, 8, 6),
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                colors: spec.heroGradient,
              ),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Container(
                  width: 34,
                  height: 5,
                  decoration: BoxDecoration(
                    color: c.ink,
                    borderRadius: BorderRadius.circular(3),
                  ),
                ),
                const SizedBox(height: 6),
                Container(
                  height: 10,
                  padding: const EdgeInsets.all(1.5),
                  decoration: BoxDecoration(
                    color: c.surfaceRaised,
                    borderRadius: BorderRadius.circular(6),
                  ),
                  child: FractionallySizedBox(
                    alignment: Alignment.centerLeft,
                    widthFactor: 0.5,
                    child: Container(
                      decoration: BoxDecoration(
                        color: c.primary,
                        borderRadius: BorderRadius.circular(6),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
          Expanded(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(8, 2, 8, 6),
              child: Row(
                children: [
                  tile(badge: true),
                  const SizedBox(width: 4),
                  tile(badge: false),
                ],
              ),
            ),
          ),
          Container(
            height: 14,
            color: c.surfaceRaised,
            alignment: Alignment.center,
            child: Row(
              mainAxisAlignment: MainAxisAlignment.spaceEvenly,
              children: [
                Container(
                  width: 18,
                  height: 7,
                  decoration: BoxDecoration(
                    color: c.primaryContainer,
                    borderRadius: BorderRadius.circular(4),
                  ),
                ),
                for (var i = 0; i < 2; i++)
                  Container(
                    width: 6,
                    height: 6,
                    decoration: BoxDecoration(
                      color: c.inkMuted.withValues(alpha: 0.6),
                      shape: BoxShape.circle,
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
