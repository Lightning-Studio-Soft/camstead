import 'dart:math' as math;

/// WCAG 2.x contrast math on `0xAARRGGBB` ints. No Flutter imports, so
/// `tool/generate_themes.dart` (plain `dart run`) shares the exact rules the
/// app's contrast fixer and the theme tests use.

/// Every color role a theme must define (assets/themes/*.json → `colors`).
const kColorRoles = <String>[
  'bg',
  'surface',
  'surfaceRaised',
  'primary',
  'onPrimary',
  'primaryContainer',
  'onPrimaryContainer',
  'ink',
  'inkMuted',
  'line',
  'success',
  'warning',
  'danger',
  'onDanger',
  'live',
  'motion',
  'person',
  'pet',
  'vehicle',
  'onBadge',
  'scrim',
  'onScrim',
  'shadowTint',
  'hover',
  'focusRing',
];

/// Roles a palette may leave out: `tool/generate_themes.dart` and
/// `ThemeColors.fromJson` derive them from the others ([deriveRoles]).
const kDerivedRoles = <String>{'hover', 'focusRing'};

/// [colors] with every role of [kDerivedRoles] it lacks:
/// - `hover`: `ink` at 8 % (10 % on a dark page), the tint under a mouse
///   pointer;
/// - `focusRing`: `primary`, moved until it reaches 3.0 against `bg`,
///   `surface` and `surfaceRaised` (the ring sits on any of them).
Map<String, int> deriveRoles(Map<String, int> colors) {
  final out = Map<String, int>.of(colors);
  final alpha = luminanceOf(colors['bg']!) < 0.18 ? 0x1A : 0x14;
  out['hover'] ??= (alpha << 24) | (colors['ink']! & 0xFFFFFF);
  out['focusRing'] ??= focusRingFor(colors);
  return out;
}

/// `primary`, moved until it reaches 3.0 against `bg`, `surface` and
/// `surfaceRaised`.
int focusRingFor(Map<String, int> colors) {
  var ring = colors['primary']!;
  for (var pass = 0; pass < 2; pass++) {
    for (final bg in const ['bg', 'surface', 'surfaceRaised']) {
      ring = ensureContrastArgb(ring, colors[bg]!, 3);
    }
  }
  return ring;
}

/// A foreground role that must reach [min] against a background role.
class ContrastRule {
  const ContrastRule(this.fg, this.bg, this.min);
  final String fg;
  final String bg;
  final double min;

  @override
  String toString() => '$fg/$bg ≥ $min';
}

/// Text pairs need 4.5 (AA). Icons, focus rings and the live dot need 3.0
/// (AA non-text / large text).
const contrastRules = <ContrastRule>[
  ContrastRule('ink', 'bg', 4.5),
  ContrastRule('ink', 'surface', 4.5),
  ContrastRule('ink', 'surfaceRaised', 4.5),
  ContrastRule('inkMuted', 'bg', 4.5),
  ContrastRule('inkMuted', 'surface', 4.5),
  ContrastRule('inkMuted', 'surfaceRaised', 4.5),
  ContrastRule('onPrimary', 'primary', 4.5),
  ContrastRule('onPrimaryContainer', 'primaryContainer', 4.5),
  ContrastRule('primary', 'bg', 3),
  ContrastRule('primary', 'surfaceRaised', 3),
  ContrastRule('danger', 'bg', 4.5),
  ContrastRule('danger', 'surfaceRaised', 4.5),
  ContrastRule('onDanger', 'danger', 4.5),
  ContrastRule('success', 'surfaceRaised', 3),
  ContrastRule('warning', 'surfaceRaised', 3),
  ContrastRule('onBadge', 'motion', 4.5),
  ContrastRule('onBadge', 'person', 4.5),
  ContrastRule('onBadge', 'pet', 4.5),
  ContrastRule('onBadge', 'vehicle', 4.5),
  ContrastRule('live', 'scrim', 3),
  ContrastRule('onScrim', 'scrim', 4.5),
  // The keyboard's focus ring, on every page color (ADR 0108). `hover` is
  // a translucent tint over a surface: no rule.
  ContrastRule('focusRing', 'bg', 3),
  ContrastRule('focusRing', 'surface', 3),
  ContrastRule('focusRing', 'surfaceRaised', 3),
];

/// WCAG relative luminance of an opaque color.
double luminanceOf(int argb) {
  double ch(int v) {
    final c = v / 255;
    return c <= 0.03928
        ? c / 12.92
        : math.pow((c + 0.055) / 1.055, 2.4).toDouble();
  }

  return 0.2126 * ch((argb >> 16) & 0xFF) +
      0.7152 * ch((argb >> 8) & 0xFF) +
      0.0722 * ch(argb & 0xFF);
}

/// WCAG contrast ratio (1…21) between two opaque colors.
double contrastOf(int a, int b) {
  final la = luminanceOf(a);
  final lb = luminanceOf(b);
  return (math.max(la, lb) + 0.05) / (math.min(la, lb) + 0.05);
}

/// Hue (0…360), saturation and lightness (0…1).
typedef Hsl = ({double h, double s, double l});

Hsl hslOf(int argb) {
  final r = ((argb >> 16) & 0xFF) / 255;
  final g = ((argb >> 8) & 0xFF) / 255;
  final b = (argb & 0xFF) / 255;
  final maxC = math.max(r, math.max(g, b));
  final minC = math.min(r, math.min(g, b));
  final l = (maxC + minC) / 2;
  final d = maxC - minC;
  if (d == 0) return (h: 0, s: 0, l: l);
  final s = d / (1 - (2 * l - 1).abs());
  double h;
  if (maxC == r) {
    h = 60 * (((g - b) / d) % 6);
  } else if (maxC == g) {
    h = 60 * ((b - r) / d + 2);
  } else {
    h = 60 * ((r - g) / d + 4);
  }
  if (h < 0) h += 360;
  return (h: h, s: s.clamp(0, 1), l: l);
}

int argbOfHsl(Hsl c, {int alpha = 0xFF}) {
  final s = c.s.clamp(0.0, 1.0);
  final l = c.l.clamp(0.0, 1.0);
  final h = c.h % 360;
  final chroma = (1 - (2 * l - 1).abs()) * s;
  final x = chroma * (1 - ((h / 60) % 2 - 1).abs());
  final m = l - chroma / 2;
  final (r, g, b) = switch (h) {
    < 60 => (chroma, x, 0.0),
    < 120 => (x, chroma, 0.0),
    < 180 => (0.0, chroma, x),
    < 240 => (0.0, x, chroma),
    < 300 => (x, 0.0, chroma),
    _ => (chroma, 0.0, x),
  };
  int ch(double v) => ((v + m) * 255).round().clamp(0, 255);
  return (alpha << 24) | (ch(r) << 16) | (ch(g) << 8) | ch(b);
}

/// Moves [fg]'s lightness away from [bg] until the pair reaches [target].
/// Hue and saturation stay, so a fixed color still looks like the theme.
int ensureContrastArgb(int fg, int bg, double target) {
  if (contrastOf(fg, bg) >= target) return fg;
  final hsl = hslOf(fg);
  final towardDark = luminanceOf(bg) > 0.18;
  var l = hsl.l;
  for (var i = 0; i < 100; i++) {
    l = towardDark ? math.max(0, l - 0.01) : math.min(1, l + 0.01);
    final candidate = argbOfHsl((h: hsl.h, s: hsl.s, l: l));
    if (contrastOf(candidate, bg) >= target) return candidate;
    if (l == 0 || l == 1) break;
  }
  return towardDark ? 0xFF000000 : 0xFFFFFFFF;
}

/// The rules [colors] (role → ARGB) fail, with their ratios.
List<(ContrastRule, double)> contrastFailures(Map<String, int> colors) => [
  for (final r in contrastRules)
    if (contrastOf(colors[r.fg]!, colors[r.bg]!) case final ratio
        when ratio < r.min)
      (r, ratio),
];

/// [colors] with every failing foreground nudged until its rule passes.
/// Two passes: a role that is the foreground of several rules (ink on bg,
/// surface and surfaceRaised) settles on a value that passes all of them.
Map<String, int> fixContrastArgb(Map<String, int> colors) {
  final out = Map<String, int>.of(colors);
  for (var pass = 0; pass < 2; pass++) {
    for (final r in contrastRules) {
      out[r.fg] = ensureContrastArgb(out[r.fg]!, out[r.bg]!, r.min);
    }
  }
  return out;
}

/// `#RRGGBB` / `#AARRGGBB` → ARGB.
int parseHexArgb(String hex) {
  var h = hex.trim().replaceFirst('#', '');
  if (h.length == 6) h = 'FF$h';
  if (h.length != 8) throw FormatException('Bad color "$hex"');
  return int.parse(h, radix: 16);
}

/// ARGB → `#RRGGBB` (opaque) or `#AARRGGBB`.
String hexOfArgb(int argb) {
  final rgb = (argb & 0xFFFFFF).toRadixString(16).padLeft(6, '0').toUpperCase();
  final a = (argb >> 24) & 0xFF;
  return a == 0xFF
      ? '#$rgb'
      : '#${a.toRadixString(16).padLeft(2, '0').toUpperCase()}$rgb';
}
