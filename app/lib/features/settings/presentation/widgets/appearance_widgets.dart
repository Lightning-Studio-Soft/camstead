import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/contrast.dart';
import 'package:camstead/core/theme/contrast_math.dart';
import 'package:camstead/core/theme/cs_tokens.dart' as tokens;
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:intl/intl.dart';

/// A sample camera tile in the current look (corners, overlays, text
/// size, layout), at the top of Appearance.
class AppearancePreview extends StatelessWidget {
  const AppearancePreview({required this.appearance, super.key});
  final Appearance appearance;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final l = context.l10n;
    final o = appearance.overlays;
    final list = appearance.grid == GridLayout.list;
    final picture = Stack(
      fit: StackFit.expand,
      children: [
        Image.asset(
          'assets/demo/living.png',
          fit: BoxFit.cover,
          excludeFromSemantics: true,
          errorBuilder: (_, _, _) => ColoredBox(color: c.surface),
        ),
        if (!list && (o.name || o.timestamp))
          DecoratedBox(decoration: BoxDecoration(gradient: t.pictureScrim)),
        if (o.badges && !list)
          PositionedDirectional(
            top: CsSpace.s8,
            start: CsSpace.s8,
            child: CsActivityBadge(
              kind: 'pet',
              label: l.kindPet,
              compact: appearance.grid == GridLayout.grid,
            ),
          ),
        if (!list)
          PositionedDirectional(
            start: CsSpace.s12,
            end: CsSpace.s12,
            bottom: CsSpace.s8,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                if (o.name)
                  Text(
                    l.settingsSampleCamera,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.text.label.copyWith(color: c.onScrim),
                  ),
                if (o.timestamp)
                  Text(
                    DateFormat.jms(Localizations.localeOf(context).toString())
                        .format(DateTime(2026, 10, 4, 20, 15, 32)),
                    style: t.text.caption.copyWith(
                      color: c.onScrim.withValues(alpha: 0.85),
                    ),
                  ),
              ],
            ),
          ),
      ],
    );
    final Widget body;
    if (list) {
      body = Container(
        padding: const EdgeInsets.all(CsSpace.s8),
        decoration: BoxDecoration(
          color: c.surfaceRaised,
          borderRadius: t.radii.cardBr,
          boxShadow: t.shadowSoft,
        ),
        child: Row(
          children: [
            ClipRRect(
              borderRadius: t.radii.buttonBr,
              child: SizedBox(width: 112, height: 68, child: picture),
            ),
            const SizedBox(width: CsSpace.s12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (o.name)
                    Text(l.settingsSampleCamera, style: t.text.tileTitle),
                  if (o.timestamp)
                    Text(l.timeMinutesAgo(2), style: t.text.caption),
                ],
              ),
            ),
            if (o.badges)
              CsActivityBadge(kind: 'pet', label: l.kindPet, compact: true),
          ],
        ),
      );
    } else {
      body = Container(
        clipBehavior: Clip.antiAlias,
        decoration: BoxDecoration(
          borderRadius: t.radii.tileBr,
          boxShadow: t.shadowSoft,
        ),
        child: AspectRatio(
          aspectRatio: appearance.grid == GridLayout.large ? 16 / 9 : 4 / 3,
          child: picture,
        ),
      );
    }
    return Semantics(
      label: l.settingsPreview,
      child: AnimatedSize(
        duration: CsMotion.of(context, CsMotion.base),
        curve: CsMotion.baseCurve,
        alignment: Alignment.topCenter,
        child: Center(
          child: ConstrainedBox(
            constraints: BoxConstraints(
              maxWidth: appearance.grid == GridLayout.grid
                  ? 220
                  : double.infinity,
            ),
            child: body,
          ),
        ),
      ),
    );
  }
}

/// Accent: the theme's own color, curated swatches, and a custom hue.
class AccentPicker extends StatelessWidget {
  const AccentPicker({
    required this.theme,
    required this.hue,
    required this.onChanged,
    super.key,
  });

  /// The active theme (before the accent), for swatch lightness.
  final ThemeSpec theme;
  final double? hue;
  final ValueChanged<double?> onChanged;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final custom = hue != null && !accentSwatches.contains(hue);
    Color swatch(double h) =>
        withAccent(theme.colors, theme.brightness, h).primary;
    return Wrap(
      spacing: CsSpace.s8,
      runSpacing: CsSpace.s8,
      children: [
        _Swatch(
          key: const Key('accent.theme'),
          color: theme.colors.primary,
          label: l.settingsAccentTheme,
          selected: hue == null,
          icon: CsIconsBold.palette,
          onTap: () => onChanged(null),
        ),
        for (final h in accentSwatches)
          _Swatch(
            key: Key('accent.${h.round()}'),
            color: swatch(h),
            label: l.settingsAccentHue(h.round()),
            selected: hue == h,
            onTap: () => onChanged(h),
          ),
        _Swatch(
          key: const Key('accent.custom'),
          color: custom ? swatch(hue!) : null,
          label: l.settingsAccentCustom,
          selected: custom,
          rainbow: !custom,
          icon: CsIconsBold.eyedropper,
          onTap: () => _custom(context, swatch),
        ),
      ],
    );
  }

  Future<void> _custom(
    BuildContext context,
    Color Function(double) swatch,
  ) async {
    final l = context.l10n;
    await showCsSheet<void>(
      context,
      title: l.settingsAccentCustom,
      builder: (ctx) => _HueSlider(
        initial: hue ?? hslOf(theme.colors.primary.toARGB32()).h,
        swatch: swatch,
        onChanged: onChanged,
      ),
    );
  }
}

class _Swatch extends StatelessWidget {
  const _Swatch({
    required this.color,
    required this.label,
    required this.selected,
    required this.onTap,
    this.icon,
    this.rainbow = false,
    super.key,
  });

  final Color? color;
  final String label;
  final bool selected;
  final VoidCallback onTap;
  final IconData? icon;
  final bool rainbow;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final fill = color;
    return Semantics(
      selected: selected,
      child: CsPressable(
        onTap: onTap,
        haptic: CsPressHaptic.selection,
        pressedScale: 0.88,
        semanticsLabel: label,
        child: AnimatedContainer(
          duration: CsMotion.of(context, CsMotion.fast),
          width: 44,
          height: 44,
          padding: const EdgeInsets.all(3),
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            border: Border.all(
              color: selected ? t.colors.ink : Colors.transparent,
              width: 2,
            ),
          ),
          child: DecoratedBox(
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: fill,
              gradient: rainbow
                  ? SweepGradient(
                      colors: [
                        for (var h = 0; h <= 360; h += 60)
                          Color(argbOfHsl((h: h.toDouble(), s: 0.7, l: 0.5))),
                      ],
                    )
                  : null,
            ),
            child: icon == null
                ? null
                : Icon(
                    icon,
                    size: 16,
                    color: fill == null
                        ? t.colors.onScrim
                        : contrastRatio(t.colors.onScrim, fill) >= 3
                        ? t.colors.onScrim
                        : t.colors.scrim,
                  ),
          ),
        ),
      ),
    );
  }
}

class _HueSlider extends StatefulWidget {
  const _HueSlider({
    required this.initial,
    required this.swatch,
    required this.onChanged,
  });

  final double initial;
  final Color Function(double) swatch;
  final ValueChanged<double?> onChanged;

  @override
  State<_HueSlider> createState() => _HueSliderState();
}

class _HueSliderState extends State<_HueSlider> {
  late double _hue = widget.initial;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final color = widget.swatch(_hue);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        AnimatedContainer(
          duration: CsMotion.of(context, CsMotion.fast),
          height: 56,
          decoration: BoxDecoration(
            color: color,
            borderRadius: t.radii.buttonBr,
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        Container(
          height: 12,
          margin: const EdgeInsets.symmetric(horizontal: CsSpace.s24),
          decoration: BoxDecoration(
            borderRadius: t.radii.pillBr,
            gradient: LinearGradient(
              colors: [
                for (var h = 0; h <= 360; h += 30) widget.swatch(h.toDouble()),
              ],
            ),
          ),
        ),
        SliderTheme(
          data: SliderTheme.of(context).copyWith(
            activeTrackColor: Colors.transparent,
            inactiveTrackColor: Colors.transparent,
            thumbColor: color,
          ),
          child: Slider(
            key: const Key('accent.hue'),
            value: _hue,
            max: 359,
            label: l.settingsAccentHue(_hue.round()),
            onChanged: (v) {
              setState(() => _hue = v);
              widget.onChanged(v);
            },
          ),
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton(
          label: l.commonDone,
          onPressed: () => Navigator.of(context).pop(),
        ),
      ],
    );
  }
}

/// A font pair chip, its label set in the pair's display font.
class FontPairChip extends StatelessWidget {
  const FontPairChip({
    required this.pair,
    required this.label,
    required this.selected,
    required this.onTap,
    super.key,
  });

  /// A `fontPairs` key, or null for "the theme's".
  final String? pair;
  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final c = t.colors;
    final family = pair == null ? null : tokens.fontPairs[pair]?.display;
    return Semantics(
      selected: selected,
      child: CsPressable(
        onTap: onTap,
        haptic: CsPressHaptic.selection,
        semanticsLabel: label,
        child: AnimatedContainer(
          duration: CsMotion.of(context, CsMotion.fast),
          constraints: const BoxConstraints(minHeight: 44, minWidth: 64),
          padding: const EdgeInsets.symmetric(
            horizontal: CsSpace.s12,
            vertical: CsSpace.s8,
          ),
          decoration: BoxDecoration(
            color: selected ? c.primaryContainer : c.surface,
            borderRadius: t.radii.chipBr,
            border: Border.all(
              color: selected ? c.primary : Colors.transparent,
              width: 1.5,
            ),
          ),
          child: ExcludeSemantics(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  context.l10n.settingsFontSample,
                  style: t.text.headline.copyWith(
                    fontFamily: family,
                    color: selected ? c.onPrimaryContainer : c.ink,
                  ),
                ),
                Text(
                  label,
                  style: t.text.caption.copyWith(
                    color: selected ? c.onPrimaryContainer : c.inkMuted,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
