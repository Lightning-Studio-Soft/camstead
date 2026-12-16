import 'dart:ui' as ui;

import 'package:camstead/core/theme/theme_spec.dart';
import 'package:flutter/material.dart';

/// The design tokens every widget reads (`context.cs`). Built from the active
/// [ThemeSpec] (with the user's appearance applied) by `ThemeEngine`. Never
/// construct colors, radii or text styles in widgets directly.
///
/// [lerp] blends every color, radius and text style, so a theme change
/// cross-fades smoothly through `MaterialApp`'s theme animation.
@immutable
class CsTokens extends ThemeExtension<CsTokens> {
  const CsTokens({
    required this.spec,
    required this.colors,
    required this.heroGradient,
    required this.text,
    required this.radii,
    required this.shadowOpacity,
    required this.isDark,
  });

  factory CsTokens.fromSpec(ThemeSpec spec) => CsTokens(
    spec: spec,
    colors: spec.colors,
    heroGradient: spec.heroGradient,
    text: CsTextStyles.forSpec(spec),
    radii: CsRadii(spec.radiusScale),
    shadowOpacity: spec.shadowOpacity,
    isDark: spec.isDark,
  );

  /// The theme being shown (the target, during a cross-fade).
  final ThemeSpec spec;
  final ThemeColors colors;
  final List<Color> heroGradient;
  final CsTextStyles text;
  final CsRadii radii;
  final double shadowOpacity;
  final bool isDark;

  /// Top-of-screen wash (headers, welcome).
  LinearGradient get hero => LinearGradient(
    begin: Alignment.topCenter,
    end: Alignment.bottomCenter,
    colors: heroGradient,
  );

  /// Bottom darkening over a camera picture, for overlay text.
  LinearGradient get pictureScrim => LinearGradient(
    begin: Alignment.topCenter,
    end: Alignment.bottomCenter,
    // Dark enough at the foot that white text stays readable over a pale
    // picture, and clear above the text.
    colors: [
      colors.scrim.withValues(alpha: 0),
      colors.scrim.withValues(alpha: 0.4),
      colors.scrim.withValues(alpha: 0.86),
    ],
    stops: const [0.3, 0.7, 1],
  );

  /// Soft tinted elevation for cards.
  List<BoxShadow> get shadowSoft => [
    BoxShadow(
      color: colors.shadowTint.withValues(alpha: shadowOpacity),
      blurRadius: 24,
      offset: const Offset(0, 8),
    ),
    BoxShadow(
      color: colors.shadowTint.withValues(alpha: shadowOpacity / 2),
      blurRadius: 2,
      offset: const Offset(0, 1),
    ),
  ];

  /// Stronger shadow for floating things (sheets, toasts, the joystick).
  List<BoxShadow> get shadowFloat => [
    BoxShadow(
      color: colors.shadowTint.withValues(
        alpha: (shadowOpacity * 1.75).clamp(0, 1),
      ),
      blurRadius: 32,
      offset: const Offset(0, 12),
    ),
  ];

  /// Badge fill for a detection kind (`motion`, `person`, `pet`, `vehicle`,
  /// `visitor`, `cry`).
  Color badgeColor(String kind) => switch (kind) {
    'person' || 'visitor' => colors.person,
    'pet' => colors.pet,
    'vehicle' => colors.vehicle,
    _ => colors.motion,
  };

  @override
  CsTokens copyWith({ThemeSpec? spec}) =>
      spec == null ? this : CsTokens.fromSpec(spec);

  @override
  CsTokens lerp(covariant CsTokens? other, double t) {
    if (other == null) return this;
    return CsTokens(
      spec: t < 0.5 ? spec : other.spec,
      colors: ThemeColors.lerp(colors, other.colors, t),
      heroGradient: [
        for (var i = 0; i < 2; i++)
          Color.lerp(heroGradient[i], other.heroGradient[i], t)!,
      ],
      text: CsTextStyles.lerp(text, other.text, t),
      radii: CsRadii(ui.lerpDouble(radii.scale, other.radii.scale, t)!),
      shadowOpacity: ui.lerpDouble(shadowOpacity, other.shadowOpacity, t)!,
      isDark: t < 0.5 ? isDark : other.isDark,
    );
  }
}

extension CsTokensX on BuildContext {
  /// The active design tokens.
  CsTokens get cs =>
      Theme.of(this).extension<CsTokens>() ??
      (throw StateError('CsTokens missing: build the theme with ThemeEngine'));
}

/// Corner radii scaled by the theme's (or the user's) `radiusScale`.
@immutable
class CsRadii {
  const CsRadii(this.scale);
  final double scale;

  double get xs => 6 * scale;
  double get chip => 10 * scale;
  double get button => 14 * scale;
  double get tile => 18 * scale;
  double get card => 20 * scale;
  double get sheet => 28 * scale;

  BorderRadius get xsBr => BorderRadius.circular(xs);
  BorderRadius get chipBr => BorderRadius.circular(chip);
  BorderRadius get buttonBr => BorderRadius.circular(button);
  BorderRadius get tileBr => BorderRadius.circular(tile);
  BorderRadius get cardBr => BorderRadius.circular(card);
  BorderRadius get sheetTopBr =>
      BorderRadius.vertical(top: Radius.circular(sheet));

  /// Pills (badges, the mode switch) are always round.
  BorderRadius get pillBr => BorderRadius.circular(999);
}

/// Type scale. Times and counts use tabular figures.
@immutable
class CsTextStyles {
  const CsTextStyles({
    required this.display,
    required this.title,
    required this.headline,
    required this.body,
    required this.label,
    required this.caption,
    required this.badge,
    required this.itemTitle,
    required this.tileTitle,
    required this.chipLabel,
  });

  factory CsTextStyles.forSpec(ThemeSpec spec) {
    final pair = fontPairs[spec.fontPair] ?? fontPairs[defaultFontPair]!;
    final ink = spec.colors.ink;
    final display = csStyle(pair.display, 34, 40, 800, ink);
    final title = csStyle(pair.display, 24, 30, 700, ink);
    final headline = csStyle(pair.display, 18, 24, 700, ink);
    final body = csStyle(pair.body, 16, 22, 500, ink);
    final label = csStyle(pair.body, 14, 18, 600, ink);
    final badge = csStyle(
      pair.body,
      11,
      14,
      700,
      spec.colors.onBadge,
    ).copyWith(letterSpacing: 0.3);
    return CsTextStyles(
      display: display,
      title: title,
      headline: headline,
      body: body,
      label: label,
      itemTitle: label.copyWith(fontSize: 15),
      tileTitle: headline.copyWith(fontSize: 16),
      chipLabel: badge.copyWith(fontSize: 12, letterSpacing: 0.8),
      caption: csStyle(
        pair.body,
        12,
        16,
        500,
        spec.colors.inkMuted,
        tabular: true,
      ),
      badge: badge,
    );
  }

  final TextStyle display;
  final TextStyle title;
  final TextStyle headline;
  final TextStyle body;
  final TextStyle label;
  final TextStyle caption;

  /// Activity badges and the LIVE pill.
  final TextStyle badge;

  /// The title line of a list item with a picture (an event, a clip): a
  /// step above [label].
  final TextStyle itemTitle;

  /// A camera's name on its tile: a step below [headline].
  final TextStyle tileTitle;

  /// The HD chip over the video: [badge], a little larger and wider.
  final TextStyle chipLabel;

  static CsTextStyles lerp(CsTextStyles a, CsTextStyles b, double t) =>
      CsTextStyles(
        display: TextStyle.lerp(a.display, b.display, t)!,
        title: TextStyle.lerp(a.title, b.title, t)!,
        headline: TextStyle.lerp(a.headline, b.headline, t)!,
        body: TextStyle.lerp(a.body, b.body, t)!,
        label: TextStyle.lerp(a.label, b.label, t)!,
        caption: TextStyle.lerp(a.caption, b.caption, t)!,
        badge: TextStyle.lerp(a.badge, b.badge, t)!,
        itemTitle: TextStyle.lerp(a.itemTitle, b.itemTitle, t)!,
        tileTitle: TextStyle.lerp(a.tileTitle, b.tileTitle, t)!,
        chipLabel: TextStyle.lerp(a.chipLabel, b.chipLabel, t)!,
      );
}

class FontPair {
  const FontPair(this.display, this.body);
  final String display;
  final String body;
}

const defaultFontPair = 'jakarta-inter';

/// Bundled font pairs (offline, SIL OFL). Settings → Appearance → Font.
const fontPairs = <String, FontPair>{
  'jakarta-inter': FontPair('PlusJakartaSans', 'Inter'),
  'inter': FontPair('Inter', 'Inter'),
  'manrope': FontPair('Manrope', 'Manrope'),
  'grotesk-inter': FontPair('SpaceGrotesk', 'Inter'),
  'grotesk': FontPair('SpaceGrotesk', 'SpaceGrotesk'),
};

/// Variable fonts need both `fontWeight` and the `wght` axis.
TextStyle csStyle(
  String family,
  double size,
  double lineHeight,
  int weight,
  Color color, {
  bool tabular = false,
}) => TextStyle(
  fontFamily: family,
  fontSize: size,
  height: lineHeight / size,
  fontWeight: FontWeight.values[((weight / 100).round() - 1).clamp(0, 8)],
  fontVariations: [ui.FontVariation.weight(weight.toDouble())],
  fontFeatures: tabular ? const [ui.FontFeature.tabularFigures()] : null,
  color: color,
  letterSpacing: size >= 24 ? -0.4 : (size >= 18 ? -0.2 : 0),
);
