import 'dart:ui';

import 'package:camstead/core/theme/contrast_math.dart';
import 'package:equatable/equatable.dart';

/// A theme is data: `assets/themes/<id>.json`, generated and contrast-checked
/// by `tool/generate_themes.dart`. `ThemeEngine` turns a spec (plus the
/// user's appearance settings) into `ThemeData` + `CsTokens`.
class ThemeSpec extends Equatable {
  const ThemeSpec({
    required this.id,
    required this.name,
    required this.brightness,
    required this.colors,
    required this.heroGradient,
    this.radiusScale = 1,
    this.fontPair = 'jakarta-inter',
    this.shadowOpacity = 0.08,
  });

  factory ThemeSpec.fromJson(Map<String, dynamic> json) {
    final brightness = json['brightness'] == 'dark'
        ? Brightness.dark
        : Brightness.light;
    final hero = (json['heroGradient'] as List?)
        ?.cast<String>()
        .map(parseHexColor)
        .toList();
    final colors = ThemeColors.fromJson(
      (json['colors'] as Map).cast<String, dynamic>(),
    );
    return ThemeSpec(
      id: json['id'] as String,
      name: json['name'] as String? ?? json['id'] as String,
      brightness: brightness,
      colors: colors,
      heroGradient: hero == null || hero.length < 2
          ? [colors.primaryContainer, colors.bg]
          : hero,
      radiusScale: (json['radiusScale'] as num?)?.toDouble() ?? 1,
      fontPair: json['fontPair'] as String? ?? 'jakarta-inter',
      shadowOpacity:
          (json['shadowOpacity'] as num?)?.toDouble() ??
          (brightness == Brightness.dark ? 0.35 : 0.08),
    );
  }

  final String id;
  final String name;
  final Brightness brightness;
  final ThemeColors colors;
  final List<Color> heroGradient;

  /// 0.35 = sharp, 1 = standard, 1.5 = round.
  final double radiusScale;

  /// A key of `fontPairs` (cs_tokens.dart).
  final String fontPair;

  /// Opacity applied to `shadowTint` for soft elevation.
  final double shadowOpacity;

  bool get isDark => brightness == Brightness.dark;

  ThemeSpec copyWith({
    String? id,
    String? name,
    ThemeColors? colors,
    List<Color>? heroGradient,
    double? radiusScale,
    String? fontPair,
  }) => ThemeSpec(
    id: id ?? this.id,
    name: name ?? this.name,
    brightness: brightness,
    colors: colors ?? this.colors,
    heroGradient: heroGradient ?? this.heroGradient,
    radiusScale: radiusScale ?? this.radiusScale,
    fontPair: fontPair ?? this.fontPair,
    shadowOpacity: shadowOpacity,
  );

  Map<String, dynamic> toJson() => {
    'id': id,
    'version': 1,
    'name': name,
    'brightness': isDark ? 'dark' : 'light',
    'radiusScale': radiusScale,
    'fontPair': fontPair,
    'shadowOpacity': shadowOpacity,
    'heroGradient': heroGradient.map(toHex).toList(),
    'colors': colors.toJson(),
  };

  @override
  List<Object?> get props => [
    id,
    name,
    brightness,
    colors,
    heroGradient,
    radiusScale,
    fontPair,
    shadowOpacity,
  ];
}

/// The ~23 color roles of a theme ([kColorRoles]). Every role is required.
class ThemeColors extends Equatable {
  const ThemeColors(this.roles);

  /// A theme saved before a derived role ([kDerivedRoles]) existed gets it
  /// derived from its other colors.
  factory ThemeColors.fromJson(Map<String, dynamic> j) {
    final argb = <String, int>{
      for (final role in kColorRoles)
        if (j[role] case final String hex)
          role: parseHexArgb(hex)
        else if (!kDerivedRoles.contains(role))
          role: throw FormatException('Theme color "$role" missing'),
    };
    return ThemeColors.fromArgb(deriveRoles(argb));
  }

  factory ThemeColors.fromArgb(Map<String, int> argb) =>
      ThemeColors({for (final e in argb.entries) e.key: Color(e.value)});

  /// Role → color, keyed by [kColorRoles].
  final Map<String, Color> roles;

  Color _r(String k) => roles[k]!;

  /// Page background.
  Color get bg => _r('bg');

  /// Secondary fill: inputs, chips, skeletons, grouped rows.
  Color get surface => _r('surface');

  /// Cards, sheets, the tab bar.
  Color get surfaceRaised => _r('surfaceRaised');
  Color get primary => _r('primary');
  Color get onPrimary => _r('onPrimary');

  /// Selected chips, soft fills, the active tab's pill.
  Color get primaryContainer => _r('primaryContainer');
  Color get onPrimaryContainer => _r('onPrimaryContainer');
  Color get ink => _r('ink');
  Color get inkMuted => _r('inkMuted');
  Color get line => _r('line');
  Color get success => _r('success');
  Color get warning => _r('warning');
  Color get danger => _r('danger');
  Color get onDanger => _r('onDanger');

  /// The red "live" dot (on video, so checked against [scrim]).
  Color get live => _r('live');

  /// Activity badges (motion / person / pet / vehicle) with [onBadge] text.
  Color get motion => _r('motion');
  Color get person => _r('person');
  Color get pet => _r('pet');
  Color get vehicle => _r('vehicle');
  Color get onBadge => _r('onBadge');

  /// Darkening over camera pictures behind overlay text ([onScrim]).
  Color get scrim => _r('scrim');
  Color get onScrim => _r('onScrim');
  Color get shadowTint => _r('shadowTint');

  /// Translucent tint over anything under a mouse pointer.
  Color get hover => _r('hover');

  /// The keyboard's focus ring (3.0 against bg, surface and surfaceRaised).
  Color get focusRing => _r('focusRing');

  ThemeColors copyWith(Map<String, Color> changes) =>
      ThemeColors({...roles, ...changes});

  Map<String, int> toArgb() => {
    for (final e in roles.entries) e.key: e.value.toARGB32(),
  };

  Map<String, String> toJson() => {
    for (final role in kColorRoles) role: toHex(roles[role]!),
  };

  static ThemeColors lerp(ThemeColors a, ThemeColors b, double t) =>
      ThemeColors({
        for (final role in kColorRoles)
          role: Color.lerp(a.roles[role], b.roles[role], t)!,
      });

  @override
  List<Object?> get props => [
    for (final role in kColorRoles) roles[role]?.toARGB32(),
  ];
}

Color parseHexColor(String hex) => Color(parseHexArgb(hex));

String toHex(Color c) => hexOfArgb(c.toARGB32());
