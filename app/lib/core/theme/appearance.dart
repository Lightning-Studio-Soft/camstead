import 'package:equatable/equatable.dart';

/// Corner style: `theme` keeps the theme's own radius scale.
enum CornerStyle {
  theme(null),
  sharp(0.35),
  standard(1),
  round(1.5);

  CornerStyle(this.radiusScale);
  final double? radiusScale;
}

enum MotionPref { full, reduced }

/// Camera grid on the Cameras tab.
enum GridLayout { large, grid, list }

/// What a camera tile shows over its picture.
class TileOverlays extends Equatable {
  const TileOverlays({
    this.name = true,
    this.badges = true,
    this.timestamp = true,
  });

  factory TileOverlays.fromJson(Map<String, dynamic> j) => TileOverlays(
    name: j['name'] as bool? ?? true,
    badges: j['badges'] as bool? ?? true,
    timestamp: j['timestamp'] as bool? ?? true,
  );

  final bool name;
  final bool badges;
  final bool timestamp;

  TileOverlays copyWith({bool? name, bool? badges, bool? timestamp}) =>
      TileOverlays(
        name: name ?? this.name,
        badges: badges ?? this.badges,
        timestamp: timestamp ?? this.timestamp,
      );

  Map<String, dynamic> toJson() => {
    'name': name,
    'badges': badges,
    'timestamp': timestamp,
  };

  @override
  List<Object?> get props => [name, badges, timestamp];
}

/// Everything the user can tune about the look and feel. Persisted as one
/// JSON value (`LocalPrefs.kAppearance`) and applied app-wide at once.
class Appearance extends Equatable {
  const Appearance({
    this.themeId = auto,
    this.accentHue,
    this.fontPair,
    this.textScale = 1,
    this.corners = CornerStyle.theme,
    this.motion = MotionPref.full,
    this.haptics = true,
    this.grid = GridLayout.grid,
    this.overlays = const TileOverlays(),
  });

  factory Appearance.fromJson(Map<String, dynamic> j) {
    T pick<T extends Enum>(List<T> values, Object? name, T fallback) =>
        values.firstWhere((v) => v.name == name, orElse: () => fallback);
    return Appearance(
      themeId: j['themeId'] as String? ?? auto,
      accentHue: (j['accentHue'] as num?)?.toDouble(),
      fontPair: j['fontPair'] as String?,
      textScale: ((j['textScale'] as num?)?.toDouble() ?? 1).clamp(
        minTextScale,
        maxTextScale,
      ),
      corners: pick(CornerStyle.values, j['corners'], CornerStyle.theme),
      motion: pick(MotionPref.values, j['motion'], MotionPref.full),
      haptics: j['haptics'] as bool? ?? true,
      grid: pick(GridLayout.values, j['grid'], GridLayout.grid),
      overlays: j['overlays'] is Map
          ? TileOverlays.fromJson((j['overlays'] as Map).cast())
          : const TileOverlays(),
    );
  }

  /// Follows the system: the default light theme by day, dark at night.
  static const auto = 'auto';
  static const minTextScale = 0.85;
  static const maxTextScale = 1.3;

  final String themeId;

  /// Accent override (0–360°); null keeps the theme's primary.
  final double? accentHue;

  /// Font pair override (a `fontPairs` key); null keeps the theme's.
  final String? fontPair;

  /// Multiplies the system text size (0.85–1.3).
  final double textScale;
  final CornerStyle corners;
  final MotionPref motion;
  final bool haptics;
  final GridLayout grid;
  final TileOverlays overlays;

  Appearance copyWith({
    String? themeId,
    double? accentHue,
    bool clearAccent = false,
    String? fontPair,
    bool clearFontPair = false,
    double? textScale,
    CornerStyle? corners,
    MotionPref? motion,
    bool? haptics,
    GridLayout? grid,
    TileOverlays? overlays,
  }) => Appearance(
    themeId: themeId ?? this.themeId,
    accentHue: clearAccent ? null : (accentHue ?? this.accentHue),
    fontPair: clearFontPair ? null : (fontPair ?? this.fontPair),
    textScale: (textScale ?? this.textScale).clamp(minTextScale, maxTextScale),
    corners: corners ?? this.corners,
    motion: motion ?? this.motion,
    haptics: haptics ?? this.haptics,
    grid: grid ?? this.grid,
    overlays: overlays ?? this.overlays,
  );

  Map<String, dynamic> toJson() => {
    'themeId': themeId,
    'accentHue': accentHue,
    'fontPair': fontPair,
    'textScale': textScale,
    'corners': corners.name,
    'motion': motion.name,
    'haptics': haptics,
    'grid': grid.name,
    'overlays': overlays.toJson(),
  };

  @override
  List<Object?> get props => [
    themeId,
    accentHue,
    fontPair,
    textScale,
    corners,
    motion,
    haptics,
    grid,
    overlays,
  ];
}
