import 'dart:ui';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/theme/theme_repository.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

class _Repo extends ThemeRepository {
  @override
  Future<List<ThemeSpec>> loadBundled() async => const [
    BuiltinPalettes.lagoon,
    BuiltinPalettes.lagoonNight,
    BuiltinPalettes.sunrise,
  ];
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late LocalPrefs prefs;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
  });

  test('Appearance JSON round-trips and clamps text size', () {
    const a = Appearance(
      themeId: 'sunrise',
      accentHue: 200,
      fontPair: 'grotesk',
      textScale: 1.2,
      corners: CornerStyle.round,
      motion: MotionPref.reduced,
      haptics: false,
      grid: GridLayout.list,
      overlays: TileOverlays(timestamp: false),
    );
    expect(Appearance.fromJson(a.toJson()), a);
    expect(
      Appearance.fromJson(const {'textScale': 9}).textScale,
      Appearance.maxTextScale,
    );
    expect(
      Appearance.fromJson(const {'corners': 'weird'}).corners,
      CornerStyle.theme,
    );
  });

  test('every setting survives a restart (persisted in LocalPrefs)', () async {
    final first = ThemeCubit(repository: _Repo(), prefs: prefs);
    await first.load();
    await first.selectTheme('sunrise');
    await first.setAccent(338);
    await first.setFontPair('manrope');
    await first.setTextScale(1.15);
    await first.setCorners(CornerStyle.sharp);
    await first.setMotion(MotionPref.reduced);
    await first.setHaptics(on: false);
    await first.setGrid(GridLayout.large);
    await first.setOverlays(const TileOverlays(name: false));
    final saved = first.state.appearance;
    await first.close();

    final second = ThemeCubit(repository: _Repo(), prefs: prefs);
    await second.load();
    expect(second.state.appearance, saved);
    expect(second.state.active.id, 'sunrise');
    await second.close();
  });

  test('corrupt saved appearance falls back to defaults', () async {
    await prefs.setString(LocalPrefs.kAppearance, '{not json');
    final cubit = ThemeCubit(repository: _Repo(), prefs: prefs);
    await cubit.load();
    expect(cubit.state.appearance, const Appearance());
    await cubit.close();
  });

  blocTest<ThemeCubit, ThemeState>(
    'auto follows the system: Lagoon by day, Lagoon Night at night',
    build: () => ThemeCubit(repository: _Repo(), prefs: prefs),
    act: (c) async {
      await c.load();
      c.setPlatformBrightness(Brightness.dark);
    },
    verify: (c) {
      expect(c.state.selectedId, Appearance.auto);
      expect(c.state.active.id, 'lagoon_night');
    },
  );

  test(
    'preview shows a theme without selecting it; selecting ends the preview',
    () async {
      final c = ThemeCubit(repository: _Repo(), prefs: prefs);
      await c.load();
      c.preview(BuiltinPalettes.sunrise);
      expect(c.state.active.id, 'sunrise');
      expect(c.state.selectedId, Appearance.auto);
      c.endPreview();
      expect(c.state.active.id, 'lagoon');
      c.preview(BuiltinPalettes.sunrise);
      await c.selectTheme('lagoon_night');
      expect(c.state.preview, isNull);
      expect(c.state.active.id, 'lagoon_night');
      await c.close();
    },
  );

  blocTest<ThemeCubit, ThemeState>(
    'reset returns every setting to its default',
    build: () => ThemeCubit(repository: _Repo(), prefs: prefs),
    act: (c) async {
      await c.load();
      await c.setAccent(100);
      await c.setGrid(GridLayout.list);
      await c.reset();
    },
    verify: (c) => expect(c.state.appearance, const Appearance()),
  );

  blocTest<ThemeCubit, ThemeState>(
    'an unknown theme id shows the default instead',
    build: () => ThemeCubit(repository: _Repo(), prefs: prefs),
    act: (c) async {
      await c.load();
      await c.selectTheme('gone');
    },
    verify: (c) => expect(c.state.active.id, 'lagoon'),
  );
}
