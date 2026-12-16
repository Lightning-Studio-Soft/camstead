import 'package:alchemist/alchemist.dart' show PumpAction;
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/screens/get_more_sheet.dart';
import 'package:camstead/features/plans/presentation/screens/plus_screen.dart';
import 'package:camstead/features/plans/presentation/widgets/cloud_plans.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/plans/plans_fakes.dart';
import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// A real (not demo) hub on Camstead cloud, at its relay limit; this phone
/// is its owner.
class _CloudHub extends FakeHubRepository {
  _CloudHub({super.relay}) : super(clock: testClock, bundle: DiskBundle());

  @override
  bool get isDemo => false;
}

class _SeededLive extends LiveCubit {
  _SeededLive(HubRepository hub, LiveState s)
    : super(
        hub: hub,
        engine: FakeLiveEngine(),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: s.cameraId,
      ) {
    emit(s);
  }
}

/// Phase 4a (ADR 0016, contracts/purchases.md): Settings → Plus in every
/// state the cloud can answer, the "Get more" sheet, and live view at the
/// relay limit with "Get more" (and after buying).
void main() {
  final limitedRelay = RelayStatus(
    state: RelayState.limited,
    usedBytes: 1004000000,
    limitBytes: 1000000000,
    resetsAt: DateTime.utc(2026, 11),
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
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
      ..registerSingleton<PlansCubit>(SeededPlans(plansState()));
  });
  tearDownAll(GetIt.I.reset);

  void plusGolden(String name, PlansState s) => screenGolden(
    name,
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 3200),
      providers: [BlocProvider<PlansCubit>(create: (_) => SeededPlans(s))],
      const PlusView(),
    ),
  );

  plusGolden('plus free', plansState());

  // The cloud bundles (ADR 0118): the picker opens on the account's bundle
  // (Current), its storage bar above; at the cap the bar turns red.
  plusGolden(
    'plans cloud ai',
    plansState(
      entitlements: cloudAi,
      offer: closedOffer,
      store: PurchaseStore.googlePlay,
    ),
  );
  plusGolden(
    'plans unlimited 30 full',
    plansState(entitlements: unlimited30Full(), offer: closedOffer),
  );
  // Each tab of the picker on its own; Max's where the store sells it.
  for (final tab in PlanTab.values) {
    final s = plansState(
      products: tab == PlanTab.aiMax ? usProductsWithMax : null,
    );
    screenGolden(
      'plans tab ${tab.name}',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 1100),
        providers: [BlocProvider<PlansCubit>(create: (_) => SeededPlans(s))],
        Material(
          type: MaterialType.transparency,
          child: SingleChildScrollView(
            padding: const EdgeInsets.all(CsSpace.screen),
            // Every tab, Cloud AI's too: as when the cloud offers it.
            child: CloudPlansPicker(state: s, initial: tab, aiOffered: true),
          ),
        ),
      ),
    );
  }
  // The tabs on the narrowest phone: one text size, scrolled to Max.
  screenGolden(
    'plans tabs narrow',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(320, 560),
      providers: [
        BlocProvider<PlansCubit>(
          create: (_) => SeededPlans(plansState(products: usProductsWithMax)),
        ),
      ],
      Scaffold(
        body: SingleChildScrollView(
          padding: const EdgeInsets.all(CsSpace.screen),
          child: CloudPlansPicker(
            state: plansState(products: usProductsWithMax),
            initial: PlanTab.aiMax,
            aiOffered: true,
          ),
        ),
      ),
    ),
  );
  // Tablets and desktops (ADR 0108): a page of its own, centered.
  wideGolden(
    'plus',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      providers: [
        BlocProvider<PlansCubit>(create: (_) => SeededPlans(plansState())),
      ],
      const PlusView(),
    ),
  );
  plusGolden(
    'plus signed out',
    plansState(
      signedIn: false,
      offer: PlanOffer.fromJson(plansFixture('offer_founder_unstarted.json')),
    ),
  );
  plusGolden(
    'plus trial',
    plansState(entitlements: plusTrial, offer: closedOffer),
  );
  plusGolden(
    'plus grace',
    plansState(entitlements: plusGrace, offer: closedOffer),
  );
  plusGolden(
    'plus expired',
    plansState(entitlements: plusExpired, offer: closedOffer),
  );
  plusGolden(
    'plus lifetime',
    plansState(entitlements: lifetimeExtra, offer: closedOffer),
  );

  // Stripe (ADR 0110). A phone with a plan bought on a computer: its
  // status, "change it on your computer", no link and no switching.
  plusGolden(
    'plus stripe phone',
    plansState(entitlements: plusStripe, offer: closedOffer),
  );
  // A computer, in a narrow window: Manage and Refresh in place of Restore,
  // and "Finish in your browser" while Checkout is open.
  // A purchase under way has a spinner that never settles.
  PumpAction? spinning(PlansState s) =>
      s.checkout == null ? null : precacheThenPump(8);
  void stripeGolden(String name, PlansState s) => screenGolden(
    name,
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 2600),
      providers: [BlocProvider<PlansCubit>(create: (_) => SeededPlans(s))],
      const PlusView(),
    ),
    pump: spinning(s),
  );
  stripeGolden(
    'plus stripe',
    plansState(
      store: PurchaseStore.stripe,
      entitlements: plusStripe,
      offer: closedOffer,
    ),
  );
  stripeGolden(
    'plus stripe waiting',
    plansState(store: PurchaseStore.stripe, checkout: PlanProducts.plusMonthly),
  );
  // Computers' windows: two columns.
  for (final (name, s) in [
    ('plus', plansState(store: PurchaseStore.stripe)),
    (
      'plus waiting',
      plansState(
        store: PurchaseStore.stripe,
        checkout: PlanProducts.plusYearly,
      ),
    ),
    (
      'plus stripe',
      plansState(
        store: PurchaseStore.stripe,
        entitlements: plusStripe,
        offer: closedOffer,
      ),
    ),
  ]) {
    desktopGolden(
      name,
      (w) => wide(
        spec: w.spec,
        scale: w.scale,
        size: w.size,
        providers: [BlocProvider<PlansCubit>(create: (_) => SeededPlans(s))],
        const PlusView(),
      ),
      pump: spinning(s),
    );
  }

  screenGolden(
    'plans get more',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<PlansCubit>(create: (_) => SeededPlans(plansState())),
      ],
      Scaffold(
        body: Align(
          alignment: Alignment.bottomCenter,
          child: Builder(
            builder: (context) => Material(
              color: context.cs.colors.surfaceRaised,
              child: SingleChildScrollView(
                child: CsSheet(
                  title: 'Get more relay',
                  child: GetMoreView(relay: limitedRelay),
                ),
              ),
            ),
          ),
        ),
      ),
    ),
  );

  final cameras = DemoHub.cameras(testNow);
  for (final (name, back) in [
    ('plans camera view get more', false),
    ('plans camera view relay back', true),
  ]) {
    final hub = _CloudHub(relay: limitedRelay);
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 1100),
        providers: [
          BlocProvider<LiveCubit>(
            create: (_) => _SeededLive(
              hub,
              LiveState(
                cameraId: DemoHub.livingId,
                camera: cameras.first,
                phase: LivePhase.failed,
                relayBack: back,
                failure: const AppFailure(
                  FailureKind.relayLimit,
                  code: 'relay_limit',
                ),
              ),
            ),
          ),
        ],
        CameraView(hub: hub),
      ),
      pump: precacheThenPump(8),
    );
  }
}

/// Unlimited 30 past its cap: the main stream paused (ADR 0118).
Entitlements unlimited30Full() {
  final j = plansFixture('entitlements_cloud_unlimited30.json');
  final recording = (j['recording'] as Map).cast<String, Object?>();
  return Entitlements.fromJson({
    ...j,
    'recording': {
      ...recording,
      'storage': const {
        'usedBytes': 251 * PlanProducts.gb,
        'capBytes': 250 * PlanProducts.gb,
        'level': 'full',
        'measuredAt': '2026-12-04T06:00:00Z',
      },
    },
  });
}
