import 'package:camstead/core/design/cs_icons.dart';
import 'package:camstead/core/design/cs_pressable.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/motion.dart';
import 'package:flutter/material.dart';

/// Rows grouped on one raised card, with hairlines between them (settings
/// lists).
class CsGroup extends StatelessWidget {
  const CsGroup({required this.children, super.key});
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Container(
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
        color: t.colors.surfaceRaised,
        borderRadius: t.radii.cardBr,
        boxShadow: t.shadowSoft,
        border: t.isDark
            ? Border.all(color: t.colors.line.withValues(alpha: 0.7))
            : null,
      ),
      child: Column(
        children: [
          for (final (i, child) in children.indexed) ...[
            if (i > 0)
              Padding(
                padding: const EdgeInsetsDirectional.only(start: 64),
                child: Divider(height: 1, color: t.colors.line),
              ),
            child,
          ],
        ],
      ),
    );
  }
}

/// One settings row: tinted icon, title, optional value, chevron or a
/// custom trailing widget.
class CsRow extends StatelessWidget {
  const CsRow({
    required this.title,
    this.icon,
    this.value,
    this.subtitle,
    this.trailing,
    this.onTap,
    this.destructive = false,
    this.showChevron = true,
    this.below,
    this.selected = false,
    this.valueLeading,
    this.dimmed = false,
    super.key,
  });

  final String title;
  final IconData? icon;

  /// Right-aligned current value ("Lagoon").
  final String? value;

  /// One muted line under the title.
  final String? subtitle;
  final Widget? trailing;
  final VoidCallback? onTap;
  final bool destructive;
  final bool showChevron;

  /// Under the title and subtitle, inside the row (a camera's chips).
  final Widget? below;

  /// The page open beside the list (two panes, `CsListDetail`).
  final bool selected;

  /// Before the value: a status dot.
  final Widget? valueLeading;

  /// There but not usable now ("Needs the hub"): faded, still tappable to
  /// say why.
  final bool dimmed;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final fg = destructive ? c.danger : c.ink;
    // Large text: the value goes under the title, so neither breaks mid-word.
    final stacked =
        value != null && MediaQuery.textScalerOf(context).scale(16) / 16 > 1.5;
    final row = AnimatedContainer(
      duration: CsMotion.of(context, CsMotion.fast),
      color: selected
          ? c.primaryContainer.withValues(alpha: 0.55)
          : c.primaryContainer.withValues(alpha: 0),
      constraints: const BoxConstraints(minHeight: 60),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: CsSpace.s16,
          vertical: CsSpace.s12,
        ),
        child: Row(
          children: [
            if (icon != null) ...[
              Container(
                width: 34,
                height: 34,
                decoration: BoxDecoration(
                  color: destructive
                      ? c.danger.withValues(alpha: 0.12)
                      : c.primaryContainer,
                  borderRadius: t.radii.xsBr * 1.4,
                ),
                child: Icon(
                  icon,
                  size: 19,
                  color: destructive ? c.danger : c.onPrimaryContainer,
                ),
              ),
              const SizedBox(width: CsSpace.s16 - 2),
            ],
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(title, style: t.text.body.copyWith(color: fg)),
                  if (stacked && valueLeading != null)
                    Row(
                      children: [
                        valueLeading!,
                        const SizedBox(width: CsSpace.s6),
                        Flexible(
                          child: Text(
                            value!,
                            style: t.text.body.copyWith(color: c.inkMuted),
                          ),
                        ),
                      ],
                    )
                  else if (stacked && value!.contains(' '))
                    Text(value!, style: t.text.body.copyWith(color: c.inkMuted))
                  // One word (an email, an address): kept whole, or cut in
                  // the middle, never broken at a dot.
                  else if (stacked)
                    CsMiddleEllipsis(
                      value!,
                      style: t.text.body.copyWith(color: c.inkMuted),
                    ),
                  if (subtitle != null) Text(subtitle!, style: t.text.caption),
                  if (below != null) ...[
                    const SizedBox(height: CsSpace.s8),
                    below!,
                  ],
                ],
              ),
            ),
            if (value != null && !stacked) ...[
              const SizedBox(width: CsSpace.s8),
              if (valueLeading case final lead?) ...[
                lead,
                const SizedBox(width: CsSpace.s6),
              ],
              ConstrainedBox(
                constraints: BoxConstraints(
                  maxWidth: MediaQuery.sizeOf(context).width * 0.42,
                ),
                child: Text(
                  value!,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  textAlign: TextAlign.end,
                  style: t.text.body.copyWith(color: c.inkMuted),
                ),
              ),
            ],
            if (trailing != null) ...[
              const SizedBox(width: CsSpace.s8),
              trailing!,
            ] else if (onTap != null && showChevron) ...[
              const SizedBox(width: CsSpace.s4),
              Icon(CsIcons.caretRight, size: 18, color: c.inkMuted),
            ],
          ],
        ),
      ),
    );
    final shown = dimmed ? Opacity(opacity: CsOpacity.dimmed, child: row) : row;
    if (onTap == null) return shown;
    return CsPressable(
      onTap: onTap,
      pressedScale: 0.985,
      haptic: CsPressHaptic.selection,
      semanticsLabel: [title, ?value, if (dimmed) ?subtitle].join(', '),
      // The group clips its corners: the ring goes inside the row.
      borderRadius: BorderRadius.zero,
      focusRing: CsFocusRing.inside,
      child: Semantics(
        // Only a selected row says so (null: no selected state at all).
        selected: selected ? true : null,
        child: ExcludeSemantics(child: shown),
      ),
    );
  }
}

/// A row with a switch.
class CsSwitchRow extends StatelessWidget {
  const CsSwitchRow({
    required this.title,
    required this.value,
    required this.onChanged,
    this.icon,
    this.subtitle,
    super.key,
  });

  final String title;
  final bool value;
  final ValueChanged<bool>? onChanged;
  final IconData? icon;
  final String? subtitle;

  @override
  Widget build(BuildContext context) => MergeSemantics(
    child: CsRow(
      title: title,
      icon: icon,
      subtitle: subtitle,
      onTap: onChanged == null ? null : () => onChanged!(!value),
      showChevron: false,
      trailing: Switch(value: value, onChanged: onChanged),
    ),
  );
}

/// A muted line with an icon at the top of a page: who can change it
/// ("Only the owner changes these", the lock), or why it can't be changed.
/// Every read-only settings page uses it, in the same place.
class CsNotice extends StatelessWidget {
  const CsNotice(this.text, {this.icon, super.key});
  final String text;

  /// The lock by default.
  final IconData? icon;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Padding(
      padding: const EdgeInsets.only(bottom: CsSpace.s12),
      child: Row(
        children: [
          Icon(icon ?? CsIcons.lock, size: 16, color: t.colors.inkMuted),
          const SizedBox(width: CsSpace.s8),
          Expanded(child: Text(text, style: t.text.caption)),
        ],
      ),
    );
  }
}

/// A small muted line under a group ("Applies to every screen").
class CsFootnote extends StatelessWidget {
  const CsFootnote(
    this.text, {
    super.key,
    this.onInfo,
    this.infoKey,
    this.infoTooltip,
    this.textAlign,
  });
  final String text;

  /// Centred under a centred block (an empty state); the start otherwise.
  final TextAlign? textAlign;

  /// An info button after the line, for what the line can't say: a sheet.
  final VoidCallback? onInfo;
  final Key? infoKey;
  final String? infoTooltip;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final line = Text(text, style: t.text.caption, textAlign: textAlign);
    if (onInfo == null) {
      return Padding(
        padding: const EdgeInsets.fromLTRB(
          CsSpace.s4,
          CsSpace.s8,
          CsSpace.s4,
          0,
        ),
        child: line,
      );
    }
    return Padding(
      padding: const EdgeInsets.fromLTRB(CsSpace.s4, CsSpace.s4, 0, 0),
      // The button follows the line, not the screen's far edge.
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Flexible(child: line),
          IconButton(
            key: infoKey,
            tooltip: infoTooltip,
            icon: Icon(CsIcons.info, color: t.colors.inkMuted),
            onPressed: onInfo,
          ),
        ],
      ),
    );
  }
}

/// One line of [text] that, when it doesn't fit, loses its middle
/// ("sam.long…le.com"): an email or address keeps both ends.
class CsMiddleEllipsis extends StatelessWidget {
  const CsMiddleEllipsis(this.text, {this.style, super.key});

  final String text;
  final TextStyle? style;

  @override
  Widget build(BuildContext context) {
    final style = this.style ?? DefaultTextStyle.of(context).style;
    final scaler = MediaQuery.textScalerOf(context);
    final dir = Directionality.of(context);
    return LayoutBuilder(
      builder: (context, box) {
        bool fits(String s) {
          final p = TextPainter(
            text: TextSpan(text: s, style: style),
            textDirection: dir,
            textScaler: scaler,
            maxLines: 1,
          )..layout();
          final ok = p.width <= box.maxWidth;
          p.dispose();
          return ok;
        }

        var shown = text;
        if (box.hasBoundedWidth && !fits(text)) {
          // Longest `head…tail` that fits, trimming the longer end first.
          var head = (text.length / 2).ceil();
          var tail = text.length - head;
          while (head + tail > 2) {
            if (head >= tail) {
              head--;
            } else {
              tail--;
            }
            shown =
                '${text.substring(0, head)}\u2026'
                '${text.substring(text.length - tail)}';
            if (fits(shown)) break;
          }
        }
        return Text(
          shown,
          style: style,
          maxLines: 1,
          softWrap: false,
          overflow: TextOverflow.clip,
          semanticsLabel: text,
        );
      },
    );
  }
}
