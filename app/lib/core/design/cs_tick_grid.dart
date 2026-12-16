import 'package:camstead/core/design/cs_icons.dart';
import 'package:camstead/core/design/cs_pressable.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// A column of a [CsTickGrid]: its word and icon; [badge] ("Now") marks the
/// one that counts at the moment, tinted from top to bottom.
class CsTickColumn {
  const CsTickColumn({
    required this.title,
    required this.icon,
    this.activeIcon,
    this.badge,
  });

  final String title;
  final IconData icon;

  /// While [badge] shows.
  final IconData? activeIcon;
  final String? badge;
}

/// A row of a [CsTickGrid]: what it is, and a tick per column.
class CsTickLine {
  const CsTickLine({
    required this.id,
    required this.title,
    required this.icon,
    required this.ticks,
  });

  /// Part of each tick's key: `tick.<id>.<column>`.
  final String id;
  final String title;
  final IconData icon;
  final List<bool> ticks;
}

/// Choices that go two ways, on one card: a row each, a column each, and a
/// tick to tap where they meet (a camera's alerts: what, at Home and in
/// Away).
class CsTickGrid extends StatelessWidget {
  const CsTickGrid({
    required this.title,
    required this.columns,
    required this.lines,
    required this.onChanged,
    super.key,
  });

  /// Over the rows' names ("Alert me about").
  final String title;
  final List<CsTickColumn> columns;
  final List<CsTickLine> lines;
  final void Function(String id, int column, {required bool on}) onChanged;

  static const double _row = 56;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final active = columns.indexWhere((x) => x.badge != null);
    // Large text: the words need the icons' room.
    final large = MediaQuery.textScalerOf(context).scale(16) / 16 > 1.5;
    final width = large ? 92.0 : 84.0;
    const edge = CsSpace.s8;

    Widget line({required Widget lead, required List<Widget> cells}) => Row(
      children: [
        Expanded(
          child: Padding(
            padding: const EdgeInsetsDirectional.only(
              start: CsSpace.s16,
              end: CsSpace.s4,
            ),
            child: lead,
          ),
        ),
        for (final cell in cells) SizedBox(width: width, child: cell),
        const SizedBox(width: edge),
      ],
    );

    return Container(
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
        color: c.surfaceRaised,
        borderRadius: t.radii.cardBr,
        boxShadow: t.shadowSoft,
        border: t.isDark
            ? Border.all(color: c.line.withValues(alpha: 0.7))
            : null,
      ),
      child: Stack(
        children: [
          if (active >= 0)
            AnimatedPositionedDirectional(
              duration: CsMotion.of(context, CsMotion.base),
              curve: CsMotion.baseCurve,
              top: CsSpace.s8,
              bottom: CsSpace.s8,
              end: edge + width * (columns.length - 1 - active) + CsSpace.s2,
              width: width - CsSpace.s4,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: c.primaryContainer.withValues(alpha: 0.6),
                  borderRadius: t.radii.tileBr,
                ),
              ),
            ),
          Padding(
            padding: const EdgeInsets.symmetric(vertical: CsSpace.s8),
            child: Column(
              children: [
                IntrinsicHeight(
                  child: line(
                    lead: Align(
                      alignment: AlignmentDirectional.bottomStart,
                      child: Padding(
                        padding: const EdgeInsets.only(bottom: CsSpace.s8),
                        child: Text(title, style: t.text.caption),
                      ),
                    ),
                    cells: [
                      for (final (i, x) in columns.indexed)
                        _Head(column: x, active: i == active),
                    ],
                  ),
                ),
                for (final x in lines) ...[
                  Divider(
                    height: 1,
                    color: c.line,
                    indent: large ? CsSpace.s16 : 50,
                  ),
                  ConstrainedBox(
                    constraints: const BoxConstraints(minHeight: _row),
                    child: line(
                      lead: Row(
                        children: [
                          if (!large) ...[
                            Icon(x.icon, size: 22, color: c.inkMuted),
                            const SizedBox(width: CsSpace.s12),
                          ],
                          Expanded(
                            child: ExcludeSemantics(
                              child: Text(x.title, style: t.text.body),
                            ),
                          ),
                        ],
                      ),
                      cells: [
                        for (final (i, on) in x.ticks.indexed)
                          _Tick(
                            key: Key('tick.${x.id}.$i'),
                            label: '${x.title}, ${columns[i].title}',
                            on: on,
                            onTap: () => onChanged(x.id, i, on: !on),
                          ),
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _Head extends StatelessWidget {
  const _Head({required this.column, required this.active});
  final CsTickColumn column;
  final bool active;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final fg = active ? c.onPrimaryContainer : c.inkMuted;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: CsSpace.s12),
      child: Column(
        children: [
          Icon(
            active ? column.activeIcon ?? column.icon : column.icon,
            size: 24,
            color: fg,
          ),
          const SizedBox(height: CsSpace.s4),
          Text(
            column.title,
            maxLines: 1,
            softWrap: false,
            style: t.text.label.copyWith(color: active ? fg : c.ink),
          ),
          if (column.badge case final badge?) ...[
            const SizedBox(height: CsSpace.s4),
            Container(
              padding: const EdgeInsets.symmetric(
                horizontal: CsSpace.s8,
                vertical: CsSpace.s2,
              ),
              decoration: BoxDecoration(
                color: c.primary,
                borderRadius: t.radii.pillBr,
              ),
              child: Text(
                badge,
                style: t.text.badge.copyWith(color: c.onPrimary),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _Tick extends StatelessWidget {
  const _Tick({
    required this.label,
    required this.on,
    required this.onTap,
    super.key,
  });

  final String label;
  final bool on;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    return Semantics(
      checked: on,
      child: CsPressable(
        semanticsLabel: label,
        onTap: onTap,
        pressedScale: 0.88,
        haptic: CsPressHaptic.selection,
        borderRadius: t.radii.tileBr,
        focusRing: CsFocusRing.inside,
        child: SizedBox(
          height: CsTickGrid._row,
          child: Center(
            child: AnimatedSwitcher(
              duration: CsMotion.of(context, CsMotion.fast),
              transitionBuilder: (child, a) => FadeTransition(
                opacity: a,
                child: CsMotion.reduce(context)
                    ? child
                    : ScaleTransition(
                        scale: Tween<double>(begin: 0.6, end: 1).animate(a),
                        child: child,
                      ),
              ),
              child: on
                  ? Icon(
                      CsIconsFill.checkCircle,
                      key: const ValueKey(true),
                      size: 30,
                      color: c.primary,
                    )
                  : Icon(
                      CsIcons.circle,
                      key: const ValueKey(false),
                      size: 30,
                      color: c.inkMuted.withValues(alpha: 0.55),
                    ),
            ),
          ),
        ),
      ),
    );
  }
}
