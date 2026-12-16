import 'dart:async';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/links/incoming_links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/plans/data/cloud_plans_repository.dart';
import 'package:camstead/features/plans/data/hub_plan_sync.dart';
import 'package:camstead/features/plans/data/store_plan_purchases.dart';
import 'package:camstead/features/plans/data/stripe_plan_purchases.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/plans_repository.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:get_it/get_it.dart';

/// Plus, Lifetime Plus and relay (ADR 0016, contracts/purchases.md), with
/// the account (hidden without `CLOUD_URL`): the App Store or Play on
/// phones, Stripe Checkout on computers (ADR 0110). Tests may register
/// their own [PlansRepository] and [PlanPurchases] first.
void registerPlans(GetIt getIt) {
  if (!getIt.isRegistered<PlansRepository>()) {
    getIt.registerLazySingleton<PlansRepository>(
      () => CloudPlansRepository(dio: getIt<CloudApi>().dio),
    );
  }
  if (!getIt.isRegistered<PlanPurchases>()) {
    getIt.registerLazySingleton<PlanPurchases>(() {
      final caps = PlatformCaps.current;
      if (caps.storePurchases) return StorePlanPurchases();
      if (caps.stripeCheckout) {
        return StripePlanPurchases(
          fetchPrices: () => getIt<PlansRepository>().stripePrices(),
          // Registered by bootstrap on computers; read once a Checkout opens.
          links: () => getIt.isRegistered<IncomingLinks>()
              ? getIt<IncomingLinks>().taken
              : const Stream.empty(),
        );
      }
      return const UnavailablePlanPurchases();
    });
  }
  getIt.registerLazySingleton<PlansCubit>(
    () => PlansCubit(
      repository: getIt(),
      purchases: getIt(),
      account: getIt<AccountCubit>(),
    )..start().ignore(),
    dispose: (c) => unawaited(c.close()),
  );
  // The hubs hear of every plan change (started by bootstrap).
  getIt.registerLazySingleton<HubPlanSync>(
    () => HubPlanSync(
      sessions: getIt<HubSessions>(),
      plans: getIt<PlansCubit>(),
      account: getIt<AccountCubit>(),
      prefs: getIt<LocalPrefs>(),
      clock: getIt<AppClock>().clock,
    ),
    dispose: (s) => unawaited(s.dispose()),
  );
}
