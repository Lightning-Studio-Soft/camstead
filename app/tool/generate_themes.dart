// Generates assets/themes/<id>.json and index.json from the palettes below,
// after checking every theme against the WCAG rules in
// lib/core/theme/contrast_math.dart (4.5 for text, 3.0 for icons/large).
//
//   dart run tool/generate_themes.dart          (make themes)
//
// Nothing is written while any pair fails; the failures are printed.
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/theme/contrast_math.dart';

class _Theme {
  const _Theme({
    required this.id,
    required this.name,
    required this.brightness,
    required this.colors,
    required this.hero,
    this.radiusScale = 1,
    this.fontPair = 'jakarta-inter',
    this.shadowOpacity,
  });

  final String id;
  final String name;
  final String brightness;
  final Map<String, String> colors;
  final List<String> hero;
  final double radiusScale;
  final String fontPair;
  final double? shadowOpacity;

  bool get dark => brightness == 'dark';
}

/// The roles every palette below lists, in order (the derived ones last).
final List<String> _listed = [
  for (final r in kColorRoles)
    if (!kDerivedRoles.contains(r)) r,
];

/// Builds a color map in [kColorRoles] order from positional hex values;
/// `hover` and `focusRing` are derived from them ([deriveRoles]) unless
/// given.
Map<String, String> _c(
  List<String> values, {
  String? hover,
  String? focusRing,
}) {
  if (values.length != _listed.length) {
    throw ArgumentError(
      'expected ${_listed.length} colors, got ${values.length}',
    );
  }
  final argb = deriveRoles({
    for (var i = 0; i < _listed.length; i++)
      _listed[i]: parseHexArgb(values[i]),
    'hover': ?(hover == null ? null : parseHexArgb(hover)),
    'focusRing': ?(focusRing == null ? null : parseHexArgb(focusRing)),
  });
  return {for (final r in kColorRoles) r: hexOfArgb(argb[r]!)};
}

// Column order (kColorRoles): bg, surface, surfaceRaised, primary, onPrimary,
// primaryContainer, onPrimaryContainer, ink, inkMuted, line, success,
// warning, danger, onDanger, live, motion, person, pet, vehicle, onBadge,
// scrim, onScrim, shadowTint. Then hover (ink at 8 %) and focusRing
// (primary, at 3.0 on bg, surface and surfaceRaised) are derived.
final themes = <_Theme>[
  // Default light. Teal, never violet (AGENTS.md rule 5).
  _Theme(
    id: 'lagoon',
    name: 'Lagoon',
    brightness: 'light',
    hero: ['#D3F1EC', '#F3F7F6'],
    colors: _c([
      'F3F7F6', 'E5EEEC', 'FFFFFF', '0B7A72', 'FFFFFF', //
      'CDEEEA', '053F3B', '0E1F1E', '4D6361', 'D3E1DF',
      '1E8A4C', 'B26A00', 'C4312B', 'FFFFFF', 'E5484D',
      'A15C00', '1F5FBF', '8241B8', '4A5563', 'FFFFFF',
      '0A1414', 'FFFFFF', '0B7A72',
    ]),
  ),
  // Default dark.
  _Theme(
    id: 'lagoon_night',
    name: 'Lagoon Night',
    brightness: 'dark',
    hero: ['#0F3934', '#0A1413'],
    colors: _c([
      '0A1413', '12201E', '172826', '3CC9B9', '03201C', //
      '0E3B36', 'BDF2EB', 'E4F1EF', '93ADA9', '233936',
      '45D483', 'F2B441', 'FF6B6B', '2A0505', 'FF5A5F',
      'F2B441', '7AB8FF', 'D3A6FF', 'B8C2CC', '0A1413',
      '000000', 'FFFFFF', '000000',
    ]),
  ),
  _Theme(
    id: 'sunrise',
    name: 'Sunrise',
    brightness: 'light',
    radiusScale: 1.15,
    hero: ['#FFE3C7', '#FFF8F3'],
    colors: _c([
      'FFF8F3', 'FCEDE2', 'FFFFFF', 'C2410C', 'FFFFFF', //
      'FFE1CC', '5A1C02', '2B1A12', '6E5448', 'F3DCCB',
      '2F8046', 'A35A00', 'B42318', 'FFFFFF', 'E0373D',
      '985200', '1F5FBF', '8A3FB0', '525866', 'FFFFFF',
      '1A0E08', 'FFFFFF', 'C2410C',
    ]),
  ),
  _Theme(
    id: 'graphite',
    name: 'Graphite',
    brightness: 'dark',
    radiusScale: 0.9,
    fontPair: 'inter',
    hero: ['#23272D', '#111315'],
    colors: _c([
      '111315', '1A1D21', '202429', '8AB4F8', '0B1A33', //
      '263247', 'D6E3FF', 'ECEEF1', 'A2A9B3', '2E333A',
      '5BD18B', 'F0B54A', 'FF7B72', '2B0300', 'FF5A5F',
      'F0B54A', '8AB4F8', 'D0A8FF', 'C3C9D1', '111315',
      '000000', 'FFFFFF', '000000',
    ]),
  ),
  _Theme(
    id: 'paper',
    name: 'Paper',
    brightness: 'light',
    radiusScale: 0.8,
    fontPair: 'manrope',
    hero: ['#EFE7D6', '#FAF8F3'],
    colors: _c([
      'FAF8F3', 'F0ECE3', 'FFFFFF', '2B4C7E', 'FFFFFF', //
      'DDE6F3', '12284A', '1E1B16', '625B4F', 'E3DDD0',
      '2F7D46', 'A86400', 'B3261E', 'FFFFFF', 'D93A3F',
      '9A5800', '2B4C7E', '7A3E9D', '4E5560', 'FFFFFF',
      '141210', 'FFFFFF', '5A4A2A',
    ]),
  ),
  _Theme(
    id: 'forest',
    name: 'Forest',
    brightness: 'light',
    fontPair: 'manrope',
    hero: ['#D6EBD5', '#F2F6F1'],
    colors: _c([
      'F2F6F1', 'E3ECE1', 'FFFFFF', '2F6B45', 'FFFFFF', //
      'D2E8D5', '0E2E1A', '16241A', '4D5F53', 'D2DFD0',
      '2E7D32', '8F5A00', 'B3261E', 'FFFFFF', 'D93A3F',
      '8F5A00', '2459A8', '7B4397', '4E5A55', 'FFFFFF',
      '0B140E', 'FFFFFF', '2F6B45',
    ]),
  ),
  _Theme(
    id: 'ocean',
    name: 'Ocean',
    brightness: 'dark',
    fontPair: 'inter',
    hero: ['#0F3354', '#07131F'],
    colors: _c([
      '07131F', '0D1E2E', '122638', '4EA8FF', '03182C', //
      '113A5F', 'CFE6FF', 'E3EEF8', '8FA7BD', '1D3448',
      '4ADE80', 'FACC15', 'FF7B7B', '1F0000', 'FF5A5F',
      'FACC15', '7DD3FC', 'D8B4FE', 'B6C2CE', '07131F',
      '000000', 'FFFFFF', '000000',
    ]),
  ),
  _Theme(
    id: 'rose',
    name: 'Rose',
    brightness: 'light',
    radiusScale: 1.3,
    hero: ['#FFD9E4', '#FFF6F8'],
    colors: _c([
      'FFF6F8', 'FBE7EC', 'FFFFFF', 'BE185D', 'FFFFFF', //
      'FCD9E5', '5C0F2B', '2A1018', '74505D', 'F1D3DC',
      '1F7A4D', 'A35F00', 'B42318', 'FFFFFF', 'D92D45',
      '975600', '2459A8', '7C3AAD', '545A68', 'FFFFFF',
      '1A0A10', 'FFFFFF', 'BE185D',
    ]),
  ),
  _Theme(
    id: 'sand',
    name: 'Sand',
    brightness: 'light',
    radiusScale: 1.15,
    fontPair: 'manrope',
    hero: ['#EEDCC6', '#F8F3EC'],
    colors: _c([
      'F8F3EC', 'EFE6DA', 'FFFDF9', '9A4A24', 'FFFFFF', //
      'F2DCCB', '3D1A08', '2B2118', '665646', 'E4D7C6',
      '3F7A3A', '8F5A00', 'A8281E', 'FFFFFF', 'D63A3A',
      '8C5300', '2D5DA0', '7A4796', '595650', 'FFFFFF',
      '17110B', 'FFFFFF', '7A5230',
    ]),
  ),
  _Theme(
    id: 'midnight',
    name: 'Midnight',
    brightness: 'dark',
    fontPair: 'grotesk-inter',
    hero: ['#1C2350', '#090B16'],
    colors: _c([
      '090B16', '11142A', '171B35', '8EA2FF', '0A0F33', //
      '262F66', 'DEE3FF', 'E8EAF8', '9DA2C6', '262B4D',
      '5FD8A0', 'F7C76B', 'FF7A8E', '1A0006', 'FF5A6E',
      'F7C76B', '7FC4FF', 'E0B0FF', 'BCC1D9', '090B16',
      '000000', 'FFFFFF', '000000',
    ]),
  ),
  _Theme(
    id: 'arctic',
    name: 'Arctic',
    brightness: 'light',
    fontPair: 'inter',
    hero: ['#D8EAFB', '#F4F8FC'],
    colors: _c([
      'F4F8FC', 'E5EEF7', 'FFFFFF', '1F6FB5', 'FFFFFF', //
      'D6E7F8', '0A2A52', '0F1E2E', '4F6378', 'D4E1EE',
      '1B7F50', '9A6400', 'C62828', 'FFFFFF', 'E0373D',
      '965A00', '1F6FB5', '7B45B0', '4E5A68', 'FFFFFF',
      '08121C', 'FFFFFF', '1F6FB5',
    ]),
  ),
  _Theme(
    id: 'ember',
    name: 'Ember',
    brightness: 'dark',
    fontPair: 'grotesk-inter',
    hero: ['#3D2213', '#140E0A'],
    colors: _c([
      '140E0A', '1F1611', '271C15', 'FF8A3D', '260D00', //
      '5A2A0A', 'FFDCC2', 'F6E9DF', 'BFA191', '3A2A20',
      '7CCB6B', 'FFC247', 'FF7B7B', '2A0000', 'FF5A5F',
      'FFC247', '8EC5FF', 'E3B5FF', 'CBBFB6', '140E0A',
      '000000', 'FFFFFF', '000000',
    ]),
  ),
  _Theme(
    id: 'mono',
    name: 'Mono',
    brightness: 'light',
    radiusScale: 0.6,
    fontPair: 'grotesk-inter',
    hero: ['#E6E6E6', '#F7F7F7'],
    colors: _c([
      'F7F7F7', 'EBEBEB', 'FFFFFF', '111111', 'FFFFFF', //
      'E0E0E0', '111111', '111111', '595959', 'DADADA',
      '2E7D32', '8A5A00', 'B3261E', 'FFFFFF', 'D32F2F',
      '333333', '111111', '555555', '666666', 'FFFFFF',
      '000000', 'FFFFFF', '000000',
    ]),
  ),
  _Theme(
    id: 'neon',
    name: 'Neon',
    brightness: 'dark',
    radiusScale: 0.35,
    fontPair: 'grotesk',
    shadowOpacity: 0.18,
    hero: ['#0E2E2A', '#07070F'],
    colors: _c([
      '07070F', '10101F', '16162A', '2CF6B3', '00261A', //
      '0F3D33', 'B8FFE9', 'EDEBFF', 'A6A2D4', '2A2A55',
      '39FF9E', 'FFE45C', 'FF5C8A', '1F0008', 'FF2E63',
      'FFE45C', '00E5FF', 'FF8AF0', 'C9C6F5', '07070F',
      '000000', 'FFFFFF', '2CF6B3',
    ]),
  ),
  _Theme(
    id: 'high_contrast',
    name: 'High Contrast',
    brightness: 'light',
    radiusScale: 0.8,
    fontPair: 'inter',
    shadowOpacity: 0.12,
    hero: ['#FFFFFF', '#FFFFFF'],
    colors: _c([
      'FFFFFF', 'F2F2F2', 'FFFFFF', '0040C1', 'FFFFFF', //
      'D9E4FF', '001A52', '000000', '3D3D3D', '8C8C8C',
      '0B6B2E', '7A4A00', 'A30000', 'FFFFFF', 'C40000',
      '7A4A00', '0040C1', '6A1B9A', '333333', 'FFFFFF',
      '000000', 'FFFFFF', '000000',
    ]),
  ),
  _Theme(
    id: 'high_contrast_dark',
    name: 'High Contrast Dark',
    brightness: 'dark',
    radiusScale: 0.8,
    fontPair: 'inter',
    hero: ['#1A1A1A', '#000000'],
    colors: _c([
      '000000', '121212', '1A1A1A', 'FFD400', '000000', //
      '3A3000', 'FFF3B0', 'FFFFFF', 'D0D0D0', '8C8C8C',
      '4CFF8F', 'FFD400', 'FF8080', '000000', 'FF4D4D',
      'FFD400', '66CCFF', 'E0A8FF', 'E0E0E0', '000000',
      '000000', 'FFFFFF', '000000',
    ]),
  ),
];

const defaultLight = 'lagoon';
const defaultDark = 'lagoon_night';

/// The default theme's primary must be teal, never violet: hue 150°–200°.
bool _isTeal(String hex) {
  final h = hslOf(parseHexArgb(hex)).h;
  return h >= 150 && h <= 200;
}

void main(List<String> args) {
  final outDir = args.isEmpty ? 'assets/themes' : args.first;
  var failing = 0;
  final ids = <String>{};
  for (final t in themes) {
    if (!ids.add(t.id)) {
      stderr.writeln('duplicate theme id ${t.id}');
      failing++;
    }
    final argb = {
      for (final e in t.colors.entries) e.key: parseHexArgb(e.value),
    };
    for (final (rule, ratio) in contrastFailures(argb)) {
      failing++;
      stderr.writeln(
        'FAIL ${t.id.padRight(20)} ${rule.fg}/${rule.bg} '
        '${ratio.toStringAsFixed(2)} < ${rule.min}',
      );
    }
  }
  for (final id in [defaultLight, defaultDark]) {
    final t = themes.firstWhere((t) => t.id == id);
    if (!_isTeal(t.colors['primary']!)) {
      failing++;
      stderr.writeln('FAIL $id: the default primary must be teal');
    }
  }
  stdout.writeln('${themes.length} themes, $failing failing checks');
  if (failing > 0) exit(1);

  const encoder = JsonEncoder.withIndent('  ');
  Directory(outDir).createSync(recursive: true);
  for (final t in themes) {
    final json = <String, Object?>{
      'id': t.id,
      'version': 1,
      'name': t.name,
      'brightness': t.brightness,
      'radiusScale': t.radiusScale,
      'fontPair': t.fontPair,
      'shadowOpacity': t.shadowOpacity ?? (t.dark ? 0.35 : 0.08),
      'heroGradient': t.hero,
      'colors': t.colors,
    };
    File('$outDir/${t.id}.json')
        .writeAsStringSync('${encoder.convert(json)}\n');
  }
  File('$outDir/index.json').writeAsStringSync(
    '${encoder.convert({
      'defaultLight': defaultLight,
      'defaultDark': defaultDark,
      'themes': [
        for (final t in themes) {'id': t.id, 'name': t.name, 'brightness': t.brightness},
      ],
    })}\n',
  );
  File('lib/core/theme/builtin_palettes.dart')
      .writeAsStringSync(dartFallbacks());
  stdout.writeln('written to $outDir and lib/core/theme/builtin_palettes.dart');
}

/// Themes compiled into the app (lib/core/theme/builtin_palettes.dart): the
/// two defaults, used before/without the assets, and the golden-test theme.
const compiledIn = ['lagoon', 'lagoon_night', 'sunrise'];

/// 1.0 → 1 (the `prefer_int_literals` lint), other values as they are.
String _num(double v) => v == v.roundToDouble() ? '${v.toInt()}' : '$v';

String dartFallbacks() {
  String camel(String id) {
    final parts = id.split('_');
    return parts.first +
        parts.skip(1).map((p) => p[0].toUpperCase() + p.substring(1)).join();
  }

  String color(String hex) {
    final h = hex.substring(1).toUpperCase();
    return 'Color(0x${h.length == 6 ? 'FF$h' : h})';
  }

  final b = StringBuffer()
    ..writeln(
      '// GENERATED by tool/generate_themes.dart (make themes); do not edit.',
    )
    ..writeln(
      '// The same palettes as assets/themes/<id>.json, compiled in so the app is',
    )
    ..writeln('// styled before (or without) the theme assets.')
    ..writeln()
    ..writeln("import 'dart:ui';")
    ..writeln()
    ..writeln("import 'package:camstead/core/theme/theme_spec.dart';")
    ..writeln()
    ..writeln('abstract final class BuiltinPalettes {');
  for (final id in compiledIn) {
    final t = themes.firstWhere((t) => t.id == id);
    b
      ..writeln('  static const ${camel(id)} = ThemeSpec(')
      ..writeln("    id: '${t.id}',")
      ..writeln("    name: '${t.name}',")
      ..writeln('    brightness: Brightness.${t.brightness},')
      ..writeln('    radiusScale: ${_num(t.radiusScale)},')
      ..writeln("    fontPair: '${t.fontPair}',")
      ..writeln(
        '    shadowOpacity: ${t.shadowOpacity ?? (t.dark ? 0.35 : 0.08)},',
      )
      ..writeln('    heroGradient: [${t.hero.map(color).join(', ')}],')
      ..writeln('    colors: ThemeColors({');
    for (final e in t.colors.entries) {
      b.writeln("      '${e.key}': ${color(e.value)},");
    }
    b
      ..writeln('    }),')
      ..writeln('  );')
      ..writeln();
  }
  b.writeln('}');
  return b.toString();
}
