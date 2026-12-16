import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/about_screen.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/account/account_fakes.dart';
import '../features/plans/plans_fakes.dart';
import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

/// The Settings tab in a build with Camstead cloud (Account first), and
/// About (the app's mark, the website's legal pages).
void main() {
  late ThemeCubit themes;

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    GetIt.I
      ..unregister<Env>()
      ..registerSingleton<Env>(
        const Env(
          name: 'test',
          devMenu: true,
          demoLiveEvents: false,
          cloudUrl: 'https://api.example',
        ),
      )
      ..registerSingleton<AccountCubit>(
        SeededAccount(AccountState(loaded: true, account: sam)),
      )
      ..registerSingleton<PlansCubit>(
        SeededPlans(plansState(entitlements: plusTrial)),
      );
    themes = await themeCubit(prefs);
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [BlocProvider<ThemeCubit>.value(value: themes)],
      const SettingsScreen(),
    ),
  );

  screenGolden(
    'about',
    (spec, scale) => phone(spec: spec, scale: scale, const AboutScreen()),
  );
}
