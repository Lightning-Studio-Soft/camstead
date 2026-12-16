import 'dart:async';
import 'dart:convert';
import 'dart:ui';

import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_repository.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What is on screen: the selected theme (or `auto`), the user's appearance
/// settings, the platform brightness and an optional preview.
class ThemeState extends Equatable {
  const ThemeState({
    required this.available,
    this.appearance = const Appearance(),
    this.platformBrightness = Brightness.light,
    this.preview,
  });

  /// Bundled themes in gallery order.
  final List<ThemeSpec> available;
  final Appearance appearance;
  final Brightness platformBrightness;

  /// A theme being tried on (theme gallery long-press); wins over the
  /// selection until [ThemeCubit.endPreview].
  final ThemeSpec? preview;

  String get selectedId => appearance.themeId;

  ThemeSpec? byId(String id) {
    for (final s in available) {
      if (s.id == id) return s;
    }
    return null;
  }

  /// The default theme for [brightness] (what `auto` shows).
  ThemeSpec autoFor(Brightness brightness) => brightness == Brightness.dark
      ? byId(BuiltinPalettes.lagoonNight.id) ?? BuiltinPalettes.lagoonNight
      : byId(BuiltinPalettes.lagoon.id) ?? BuiltinPalettes.lagoon;

  /// The theme being shown, before appearance overrides.
  ThemeSpec get active {
    if (preview != null) return preview!;
    if (selectedId == Appearance.auto) return autoFor(platformBrightness);
    return byId(selectedId) ?? autoFor(platformBrightness);
  }

  ThemeState copyWith({
    List<ThemeSpec>? available,
    Appearance? appearance,
    Brightness? platformBrightness,
    ThemeSpec? preview,
    bool clearPreview = false,
  }) => ThemeState(
    available: available ?? this.available,
    appearance: appearance ?? this.appearance,
    platformBrightness: platformBrightness ?? this.platformBrightness,
    preview: clearPreview ? null : (preview ?? this.preview),
  );

  @override
  List<Object?> get props => [
    available,
    appearance,
    platformBrightness,
    preview,
  ];
}

/// Owns the theme selection and every appearance setting. Each change is
/// persisted (`LocalPrefs.kAppearance`) and applied app-wide at once; the
/// app cross-fades between themes.
class ThemeCubit extends Cubit<ThemeState> {
  ThemeCubit({required ThemeRepository repository, required LocalPrefs prefs})
    : _repository = repository,
      _prefs = prefs,
      super(
        const ThemeState(
          available: [BuiltinPalettes.lagoon, BuiltinPalettes.lagoonNight],
        ),
      );

  final ThemeRepository _repository;
  final LocalPrefs _prefs;

  /// Loads the bundled themes and the saved appearance. Called before the
  /// first frame.
  Future<void> load() async {
    final specs = await _repository.loadBundled();
    if (isClosed) return;
    emit(state.copyWith(available: specs, appearance: _readAppearance()));
  }

  Appearance _readAppearance() {
    final raw = _prefs.getString(LocalPrefs.kAppearance);
    if (raw == null) return const Appearance();
    try {
      return Appearance.fromJson(
        (jsonDecode(raw) as Map).cast<String, dynamic>(),
      );
    } on Object {
      return const Appearance();
    }
  }

  Future<void> update(Appearance Function(Appearance a) change) async {
    final next = change(state.appearance);
    if (next == state.appearance) return;
    emit(state.copyWith(appearance: next, clearPreview: true));
    await _prefs.setString(LocalPrefs.kAppearance, jsonEncode(next.toJson()));
  }

  Future<void> selectTheme(String id) => update((a) => a.copyWith(themeId: id));

  Future<void> setAccent(double? hue) => update(
    (a) => hue == null
        ? a.copyWith(clearAccent: true)
        : a.copyWith(accentHue: hue % 360),
  );

  Future<void> setFontPair(String? pair) => update(
    (a) => pair == null
        ? a.copyWith(clearFontPair: true)
        : a.copyWith(fontPair: pair),
  );

  Future<void> setTextScale(double scale) =>
      update((a) => a.copyWith(textScale: scale));

  Future<void> setCorners(CornerStyle corners) =>
      update((a) => a.copyWith(corners: corners));

  Future<void> setMotion(MotionPref motion) =>
      update((a) => a.copyWith(motion: motion));

  Future<void> setHaptics({required bool on}) =>
      update((a) => a.copyWith(haptics: on));

  Future<void> setGrid(GridLayout grid) =>
      update((a) => a.copyWith(grid: grid));

  Future<void> setOverlays(TileOverlays overlays) =>
      update((a) => a.copyWith(overlays: overlays));

  /// Back to the defaults (Auto theme, no overrides).
  Future<void> reset() => update((_) => const Appearance());

  void setPlatformBrightness(Brightness b) {
    if (!isClosed && b != state.platformBrightness) {
      emit(state.copyWith(platformBrightness: b));
    }
  }

  /// Shows [spec] without selecting it (held card in the theme gallery).
  void preview(ThemeSpec spec) {
    if (!isClosed) emit(state.copyWith(preview: spec));
  }

  void endPreview() {
    if (!isClosed && state.preview != null) {
      emit(state.copyWith(clearPreview: true));
    }
  }
}
