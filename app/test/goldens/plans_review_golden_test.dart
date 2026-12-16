import 'package:alchemist/alchemist.dart' show precacheImages;
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_offer.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/screens/plus_screen.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/plans/plans_fakes.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Settings → Camstead Plus for a free account while the cloud offers
/// Cloud AI, open on each cloud bundle's tab (ADR 0118; Cloud AI Max where
/// the store sells it, ADR 0123): the App Review screenshots of the bundles
/// are cut from these (docs/qa/2026-10-13-store-review/README.md).
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    final offer = AiOffer(FakeAiCloud(available: true));
    await offer.refresh();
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
      ..registerSingleton<PlansCubit>(SeededPlans(plansState()))
      ..registerSingleton<AiOffer>(offer);
  });
  tearDownAll(GetIt.I.reset);

  for (final tab in [
    PlanTab.unlimited30,
    PlanTab.unlimited180,
    PlanTab.ai,
    PlanTab.aiMax,
  ]) {
    final products = tab == PlanTab.aiMax ? usProductsWithMax : null;
    screenGolden(
      'plans review ${tab.name}',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 844),
        providers: [
          BlocProvider<PlansCubit>(
            create: (_) => SeededPlans(plansState(products: products)),
          ),
        ],
        const PlusView(),
      ),
      // Each scenario's tab, as a tap would choose it.
      pump: (tester) async {
        await precacheImages(tester);
        final tabs = find.byKey(Key('plans.tab.${tab.name}'));
        for (var i = 0; i < tabs.evaluate().length; i++) {
          await tester.ensureVisible(tabs.at(i));
          await tester.tap(tabs.at(i), warnIfMissed: false);
        }
        await tester.pumpAndSettle();
      },
    );
  }
}
