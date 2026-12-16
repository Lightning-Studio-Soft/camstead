import 'dart:convert';
import 'dart:io';
import 'dart:ui' show Brightness;

import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/contrast.dart';
import 'package:camstead/core/theme/contrast_math.dart';
import 'package:camstead/core/theme/cs_tokens.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';

Map<String, dynamic> readJson(String path) =>
    (jsonDecode(File(path).readAsStringSync()) as Map).cast<String, dynamic>();

void main() {
  final index = readJson('assets/themes/index.json');
  final ids = [
    for (final t in index['themes'] as List) (t as Map)['id'] as String,
  ];
  final specs = [
    for (final id in ids)
      ThemeSpec.fromJson(readJson('assets/themes/$id.json')),
  ];

  test('16 bundled themes, index and files agree', () {
    expect(ids, hasLength(16));
    final files = Directory('assets/themes')
        .listSync()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && n != 'index.json')
        .map((n) => n.replaceAll('.json', ''))
        .toSet();
    expect(files, ids.toSet());
    expect(ids.toSet(), hasLength(ids.length), reason: 'ids are unique');
  });

  for (final spec in specs) {
    test('${spec.id}: every WCAG rule passes and every role is set', () {
      expect(spec.colors.roles.keys.toSet(), kColorRoles.toSet());
      final failures = contrastFailures(spec.colors.toArgb());
      expect(
        failures,
        isEmpty,
        reason: failures.map((f) => '${f.$1} ${f.$2}').join(', '),
      );
      expect(fontPairs.containsKey(spec.fontPair), isTrue);
      expect(spec.radiusScale, inInclusiveRange(0.3, 1.6));
    });
  }

  test(
    'defaults: Lagoon (light) and Lagoon Night (dark), teal never violet',
    () {
      expect(index['defaultLight'], 'lagoon');
      expect(index['defaultDark'], 'lagoon_night');
      for (final s in [BuiltinPalettes.lagoon, BuiltinPalettes.lagoonNight]) {
        final hue = hslOf(s.colors.primary.toARGB32()).h;
        expect(
          hue,
          inInclusiveRange(150, 200),
          reason: '${s.id} primary hue $hue',
        );
      }
    },
  );

  test('compiled-in palettes are the same as the bundled JSON', () {
    for (final b in [
      BuiltinPalettes.lagoon,
      BuiltinPalettes.lagoonNight,
      BuiltinPalettes.sunrise,
    ]) {
      expect(specs.firstWhere((s) => s.id == b.id), b);
    }
  });

  test('the contrast fixer leaves bundled themes unchanged', () {
    for (final s in specs) {
      expect(fixContrast(s).colors, s.colors, reason: s.id);
    }
  });

  test('the focus ring reaches 3.0 on every page color (ADR 0108)', () {
    for (final bg in ['bg', 'surface', 'surfaceRaised']) {
      expect(
        contrastRules.where((r) => r.fg == 'focusRing' && r.bg == bg),
        hasLength(1),
        reason: bg,
      );
    }
    for (final s in specs) {
      // Hover is a translucent tint of ink.
      expect(s.colors.hover.a, lessThan(0.2), reason: s.id);
      expect(
        s.colors.hover.withValues(alpha: 1),
        s.colors.ink.withValues(alpha: 1),
        reason: s.id,
      );
    }
  });

  test('a theme saved without hover and focusRing gets them derived', () {
    final json = BuiltinPalettes.sunrise.toJson();
    final colors =
        Map<String, dynamic>.of((json['colors'] as Map).cast<String, dynamic>())
          ..remove('hover')
          ..remove('focusRing');
    final spec = ThemeSpec.fromJson({...json, 'colors': colors});
    expect(spec.colors, BuiltinPalettes.sunrise.colors);
  });

  test('the focus ring follows the accent', () {
    final c = withAccent(BuiltinPalettes.lagoon.colors, Brightness.light, 10);
    expect(c.focusRing, c.primary);
  });

  test('the fixer repairs an unreadable palette', () {
    final bad = BuiltinPalettes.lagoon.copyWith(
      colors: BuiltinPalettes.lagoon.colors.copyWith({
        'ink': const Color(0xFFEFEFEF),
        'onPrimary': const Color(0xFF0B7A72),
      }),
    );
    expect(contrastFailures(bad.colors.toArgb()), isNotEmpty);
    expect(contrastFailures(fixContrast(bad).colors.toArgb()), isEmpty);
  });

  test('every accent swatch and custom hue stays readable on every theme', () {
    for (final s in specs) {
      for (var hue = 0.0; hue < 360; hue += 15) {
        final c = withAccent(s.colors, s.brightness, hue);
        expect(
          contrastFailures(c.toArgb()),
          isEmpty,
          reason: '${s.id} hue $hue',
        );
      }
    }
  });

  test('appearance overrides reach the theme (accent, font, corners)', () {
    final spec = applyAppearance(
      BuiltinPalettes.lagoon,
      const Appearance(
        accentHue: 10,
        fontPair: 'manrope',
        corners: CornerStyle.sharp,
      ),
    );
    expect(hslOf(spec.colors.primary.toARGB32()).h, closeTo(10, 2));
    expect(spec.fontPair, 'manrope');
    expect(spec.radiusScale, 0.35);
    final theme = ThemeEngine.build(
      BuiltinPalettes.lagoon,
      const Appearance(corners: CornerStyle.round),
    );
    expect(theme.extension<CsTokens>()!.radii.scale, 1.5);
  });

  test('tokens lerp smoothly between themes (the cross-fade)', () {
    final a = CsTokens.fromSpec(BuiltinPalettes.lagoon);
    final b = CsTokens.fromSpec(BuiltinPalettes.lagoonNight);
    final mid = a.lerp(b, 0.5);
    expect(mid.colors.bg, Color.lerp(a.colors.bg, b.colors.bg, 0.5));
    expect(a.lerp(b, 1).colors.bg, b.colors.bg);
    expect(a.lerp(b, 0).colors.ink, a.colors.ink);
  });

  test('a theme missing a color is rejected', () {
    final json = readJson('assets/themes/lagoon.json');
    (json['colors'] as Map).remove('live');
    expect(() => ThemeSpec.fromJson(json), throwsFormatException);
  });
}
