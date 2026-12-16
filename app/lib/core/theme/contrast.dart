import 'dart:ui';

import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/contrast_math.dart';
import 'package:camstead/core/theme/theme_spec.dart';

/// WCAG contrast ratio between two opaque colors (1…21).
double contrastRatio(Color a, Color b) =>
    contrastOf(a.toARGB32(), b.toARGB32());

/// [fg] with its lightness moved away from [bg] until they reach [target].
Color ensureContrast(Color fg, Color bg, {double target = 4.5}) =>
    Color(ensureContrastArgb(fg.toARGB32(), bg.toARGB32(), target));

/// [spec] with every foreground that fails a [contrastRules] pair nudged
/// until it passes. Bundled themes already pass (the generator checks); this
/// guards accent overrides and any future custom theme.
ThemeSpec fixContrast(ThemeSpec spec) => spec.copyWith(
  colors: ThemeColors.fromArgb(fixContrastArgb(spec.colors.toArgb())),
);

/// Curated accent hues (Settings → Appearance → Accent).
const accentSwatches = <double>[172, 200, 218, 145, 36, 10, 338, 262];

/// [colors] re-hued around [hue]: primary keeps the theme's lightness band
/// (so its text color still works), the container gets a soft tint, and the
/// result is contrast-fixed.
ThemeColors withAccent(ThemeColors colors, Brightness brightness, double hue) {
  final dark = brightness == Brightness.dark;
  final base = hslOf(colors.primary.toARGB32());
  // A grey theme (Mono) has no saturation to keep: give the accent some.
  final s = base.s < 0.45 ? 0.62 : base.s;
  final primary = argbOfHsl((
    h: hue,
    s: s,
    l: dark ? base.l.clamp(0.55, 0.72) : base.l.clamp(0.30, 0.46),
  ));
  const white = 0xFFFFFFFF;
  final deep = argbOfHsl((h: hue, s: 0.6, l: 0.1));
  final onPrimary = contrastOf(white, primary) >= contrastOf(deep, primary)
      ? white
      : deep;
  final container = argbOfHsl((
    h: hue,
    s: s * (dark ? 0.5 : 0.7),
    l: dark ? 0.2 : 0.91,
  ));
  final onContainer = argbOfHsl((
    h: hue,
    s: s * (dark ? 0.6 : 1),
    l: dark ? 0.88 : 0.16,
  ));
  final argb = colors.toArgb()
    ..['primary'] = primary
    ..['onPrimary'] = onPrimary
    ..['primaryContainer'] = container
    ..['onPrimaryContainer'] = onContainer;
  if (!dark) argb['shadowTint'] = primary;
  // The focus ring follows the accent.
  argb['focusRing'] = focusRingFor(argb);
  return ThemeColors.fromArgb(fixContrastArgb(argb));
}

/// The spec the user actually sees: [spec] with the accent, font pair and
/// corner overrides from [appearance], contrast-fixed.
ThemeSpec applyAppearance(ThemeSpec spec, Appearance appearance) {
  var out = spec;
  final hue = appearance.accentHue;
  if (hue != null) {
    final colors = withAccent(spec.colors, spec.brightness, hue);
    out = out.copyWith(
      colors: colors,
      heroGradient: [
        Color.lerp(colors.primaryContainer, colors.bg, 0.15)!,
        colors.bg,
      ],
    );
  }
  if (appearance.fontPair != null) {
    out = out.copyWith(fontPair: appearance.fontPair);
  }
  final radius = appearance.corners.radiusScale;
  if (radius != null) out = out.copyWith(radiusScale: radius);
  return fixContrast(out);
}
