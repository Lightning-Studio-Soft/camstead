import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/updates/app_updates.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/app_updates.dart';
import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

/// Settings on a computer when mycamstead.com has a newer release (ADR
/// 0109, packaging): "Update available" above About.
void main() {
  late ThemeCubit themes;

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    GetIt.I.registerSingleton<AppUpdates>(await seededUpdates(prefs));
    themes = await themeCubit(prefs);
  });
  tearDownAll(GetIt.I.reset);

  desktopGolden(
    'settings update',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      tab: 2,
      providers: [BlocProvider<ThemeCubit>.value(value: themes)],
      const SettingsScreen(),
    ),
  );
}
