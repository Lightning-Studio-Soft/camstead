import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_offer.dart';
import 'package:camstead/features/plans/data/store_plan_purchases.dart';
import 'package:camstead/features/plans/domain/ai_plans.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/screens/plus_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:in_app_purchase_android/billing_client_wrappers.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import '../account/account_fakes.dart';
import 'plans_fakes.dart';

/// The cloud bundles (ADR 0118): their entitlements, products, store
/// mechanics, the cubit's switches and the Tapo-style plan picker.
/// The tabs scroll when they don't fit.
Future<void> _tapTab(WidgetTester tester, String tab) async {
  final at = find.byKey(Key('plans.tab.$tab'));
  await tester.ensureVisible(at);
  await tester.pump();
  await tester.tap(at);
}

void main() {
  group('entitlements', () {
    test('Cloud AI: the bundle, AI, its storage, and Plus with it', () {
      final e = cloudAi;
      expect(e.plan, Plan.plus);
      expect(e.cloud?.tier, CloudTier.ai);
      expect(e.cloud?.retentionDays, 180);
      expect(e.cloud?.capBytes, 600 * PlanProducts.gb);
      expect((e.features.ai, e.features.aiEventsPerDay), (true, 500));
      expect(e.allows(PlanFeature.ai), isTrue);
      expect(e.allows(PlanFeature.hubBackup), isTrue);
      expect(e.storage?.level, StorageLevel.ok);
      expect(e.storage?.fraction, closeTo(0.2, 0.001));
      expect(e.paidCloud, e.cloud);
    });

    test('Unlimited 30 has no AI; a plan on hold allows nothing', () {
      expect(unlimited30.cloud?.tier, CloudTier.unlimited30);
      expect(unlimited30.allows(PlanFeature.ai), isFalse);
      expect(unlimited30.storage?.level, StorageLevel.warn);
      final held = Entitlements.fromJson({
        ...plansFixture('entitlements_cloud_ai.json'),
        'state': 'hold',
      });
      expect(held.allows(PlanFeature.ai), isFalse);
      expect(held.paidCloud, isNull);
      expect(Entitlements.free.cloud, isNull);
      expect(plusActive.cloud, isNull, reason: 'older payloads: no bundle');
      expect(plusActive.features.ai, isFalse);
    });
  });

  group('products', () {
    test('ids, levels and the one Plus family', () {
      expect(
        PlanProducts.bundle(CloudTier.unlimited180, yearly: true),
        'cloud.unlimited.180.yearly',
      );
      expect(PlanProducts.tierOf('cloud.ai.monthly'), CloudTier.ai);
      expect(PlanProducts.tierOf(PlanProducts.plusMonthly), isNull);
      expect(
        [for (final id in PlanProducts.bundles) PlanProducts.level(id)],
        [1, 1, 2, 2, 3, 3, 4, 4],
      );
      expect(PlanProducts.level(PlanProducts.plusYearly), 0);
      for (final id in PlanProducts.bundles) {
        expect(PlanProducts.isSubscription(id), isTrue, reason: id);
        expect(PlanProducts.group(id), 'plus', reason: id);
        expect(PlanProducts.all, contains(id));
      }
    });

    // ADR 0123: approved, not on sale yet.
    test('Cloud AI Max ranks on top, with no price until a store has it', () {
      for (final id in ['cloud.ai.max.monthly', 'cloud.ai.max.yearly']) {
        expect(PlanProducts.bundles, contains(id));
        expect(StripeCatalogue.usCents, isNot(contains(id)));
        expect(PlanProducts.tierOf(id), CloudTier.aiMax);
        expect(PlanProducts.level(id), 4);
      }
      expect(
        PlanProducts.bundle(CloudTier.aiMax, yearly: true),
        PlanProducts.aiMaxYearly,
      );
      final p = PlayProduct.of(PlanProducts.aiMaxYearly);
      expect((p.productId, p.basePlanId), ('cloud.ai.max', 'yearly'));
      expect(
        PlayProduct.ourId('cloud.ai.max', 'yearly'),
        PlanProducts.aiMaxYearly,
      );
      expect(PlayProduct.familyId('cloud.ai.max'), PlanProducts.aiMaxMonthly);
    });

    test("Max's entitlements: Cloud AI with max, and its limits", () {
      final max = Entitlements.fromJson(
        plansFixture('entitlements_cloud_ai_max.json'),
      );
      expect(max.paidCloud!.tier, CloudTier.aiMax);
      expect(max.allows(PlanFeature.ai), isTrue);
      expect(max.features.aiEventsPerDay, AiPlans.max.descriptionsPerDay);
      expect(max.features.aiQuestionsPerDay, AiPlans.max.questionsPerDay);
      final ai = Entitlements.fromJson(
        plansFixture('entitlements_cloud_ai.json'),
      );
      expect(ai.paidCloud!.tier, CloudTier.ai);
      expect(ai.features.aiEventsPerDay, AiPlans.ai.descriptionsPerDay);
      expect(ai.features.aiQuestionsPerDay, AiPlans.ai.questionsPerDay);
      // A hub hears of the change.
      expect(max.hubTerms, isNot(ai.hubTerms));
    });

    test('Google Play: a subscription each, base plans monthly, yearly', () {
      final p = PlayProduct.of(PlanProducts.unlimited30Yearly);
      expect(
        (p.productId, p.basePlanId, p.offerId),
        ('cloud.unlimited.30', 'yearly', null),
      );
      expect(PlayProduct.of(PlanProducts.aiMonthly).productId, 'cloud.ai');
      expect(
        PlayProduct.ourId('cloud.unlimited.180', 'monthly'),
        PlanProducts.unlimited180Monthly,
      );
      expect(PlayProduct.familyId('cloud.ai'), PlanProducts.aiMonthly);
    });

    test('Stripe sells them at the contract prices, with no free month', () {
      final prices = (plansFixture('stripe_prices.json')['prices'] as Map)
          .cast<String, int>();
      for (final id in PlanProducts.bundles) {
        expect(StripeCatalogue.sells(id), isTrue, reason: id);
        // Cloud AI Max has neither until Stripe sells it.
        expect(StripeCatalogue.usCents[id], prices[id], reason: id);
      }
      expect(StripeCatalogue.sells('recording.tier.129'), isFalse);
    });

    test('Play replacements: up now (prorated), down at the renewal', () {
      ReplacementMode mode(String from, String to) =>
          StorePlanPurchases.replacement(from: from, to: to);
      expect(
        mode(PlanProducts.plusMonthly, PlanProducts.unlimited30Monthly),
        ReplacementMode.withTimeProration,
      );
      expect(
        mode(PlanProducts.unlimited30Yearly, PlanProducts.aiMonthly),
        ReplacementMode.withTimeProration,
      );
      expect(
        mode(PlanProducts.aiMonthly, PlanProducts.unlimited180Monthly),
        ReplacementMode.deferred,
      );
      expect(
        mode(PlanProducts.unlimited30Monthly, PlanProducts.unlimited30Yearly),
        ReplacementMode.deferred,
        reason: 'monthly and yearly share a level',
      );
      expect(
        mode(PlanProducts.aiYearly, PlanProducts.plusMonthly),
        ReplacementMode.deferred,
      );
    });
  });

  group('the cubit', () {
    late FakePlansRepository repo;
    late FakePlanPurchases store;
    late AccountCubit account;

    setUp(() {
      repo = FakePlansRepository();
      store = FakePlanPurchases();
      account = SeededAccount(AccountState(loaded: true, account: sam));
    });

    PlansCubit build() =>
        PlansCubit(repository: repo, purchases: store, account: account);

    test(
      'Plus to a bundle, and a bundle to another, name the old one',
      () async {
        repo.entitlementsResult = Ok(plusActive);
        var c = build();
        await c.load();
        expect(c.state.products[PlanProducts.aiYearly]?.price, r'$149.99');
        await c.buy(PlanProducts.unlimited30Monthly);
        expect(store.buys.last, (
          PlanProducts.unlimited30Monthly,
          sam.id,
          PlanProducts.plusMonthly,
        ));
        await c.close();

        repo.entitlementsResult = Ok(cloudAi);
        c = build();
        await c.load();
        await c.buy(PlanProducts.plusYearly);
        expect(store.buys.last, (
          PlanProducts.plusYearly,
          sam.id,
          PlanProducts.aiMonthly,
        ));
        await c.close();
      },
    );

    test('a new account buys a bundle with nothing to replace', () async {
      final c = build();
      await c.load();
      await c.buy(PlanProducts.unlimited180Yearly);
      expect(store.buys.single, (
        PlanProducts.unlimited180Yearly,
        sam.id,
        null,
      ));
      await c.close();
    });
  });

  group('the plan picker', () {
    setUp(() {
      CsToastController.global.reset();
      GetIt.I.registerSingleton<AppClock>(AppClock(testClock));
    });
    tearDown(GetIt.I.reset);

    Future<SeededPlans> pump(
      WidgetTester tester,
      PlansState s, {
      bool aiOffered = true,
    }) async {
      // The cloud offers Cloud AI (key and `ai/enabled`, ADR 0116) or not.
      final offer = AiOffer(FakeAiCloud(available: aiOffered));
      await offer.refresh();
      GetIt.I.registerSingleton<AiOffer>(offer);
      tester.view
        ..physicalSize = const Size(1170, 9000)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final cubit = SeededPlans(s);
      await tester.pumpWidget(
        themedApp(
          const PlusView(),
          providers: [BlocProvider<PlansCubit>.value(value: cubit)],
        ),
      );
      await tester.pumpAndSettle();
      return cubit;
    }

    Finder subscribe() => find.byKey(const Key('plans.subscribe'));

    testWidgets('opens on Unlimited 30, recommended; yearly and Subscribe', (
      tester,
    ) async {
      final cubit = await pump(tester, plansState());
      expect(find.byKey(const Key('plans.bundle.unlimited30')), findsOneWidget);
      expect(find.text('Recommended'), findsOneWidget);
      expect(find.text('Fair use: 250 GB of cloud storage'), findsOneWidget);
      expect(find.text(r'$4.99/month. Cancel anytime.'), findsOneWidget);
      expect(find.text('Save 17%'), findsOneWidget);
      expect(
        find.descendant(of: subscribe(), matching: find.text('Subscribe')),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const Key('plans.price.yearly')));
      await tester.pumpAndSettle();
      expect(find.text(r'$49.99/year. Cancel anytime.'), findsOneWidget);
      await tester.tap(subscribe());
      expect(cubit.bought, [PlanProducts.unlimited30Yearly]);
      // No free trial on a bundle (ADR 0118): no "Try free" in the picker.
      expect(
        find.descendant(
          of: find.byKey(const Key('plans.bundle.unlimited30')),
          matching: find.text('1 month free'),
        ),
        findsNothing,
      );
    });

    testWidgets('Unlimited 180 and Cloud AI: their lines and prices', (
      tester,
    ) async {
      final cubit = await pump(tester, plansState());
      await _tapTab(tester, 'unlimited180');
      await tester.pumpAndSettle();
      expect(find.text('Recommended'), findsNothing);
      expect(find.text(r'$9.99/month. Cancel anytime.'), findsOneWidget);
      expect(find.text('Fair use: 600 GB of cloud storage'), findsOneWidget);
      await _tapTab(tester, 'ai');
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('plans.bundle.ai')), findsOneWidget);
      expect(find.text(r'$14.99/month. Cancel anytime.'), findsOneWidget);
      await tester.tap(subscribe());
      expect(cubit.bought, [PlanProducts.aiMonthly]);
    });

    testWidgets('Cloud AI not offered: no tab, no line, Free stays', (
      tester,
    ) async {
      await pump(tester, plansState(), aiOffered: false);
      expect(find.byKey(const Key('plans.tab.ai')), findsNothing);
      expect(find.byKey(const Key('plans.tab.unlimited180')), findsOneWidget);
      expect(find.text('Cloud AI on your events'), findsNothing);
      await _tapTab(tester, 'free');
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('plans.free')), findsOneWidget);
      expect(find.text('Cloud AI on your events'), findsNothing);
    });

    testWidgets('Cloud AI offered: its tab and its line', (tester) async {
      await pump(tester, plansState());
      expect(find.byKey(const Key('plans.tab.ai')), findsOneWidget);
      expect(find.text('Cloud AI on your events'), findsOneWidget);
    });

    testWidgets('Cloud AI held but no longer offered: its tab stays', (
      tester,
    ) async {
      await pump(tester, plansState(entitlements: cloudAi), aiOffered: false);
      expect(find.byKey(const Key('plans.tab.ai')), findsOneWidget);
      expect(find.byKey(const Key('plans.bundle.ai')), findsOneWidget);
    });

    testWidgets('Free lists what everyone gets, with nothing to buy', (
      tester,
    ) async {
      await pump(tester, plansState());
      await _tapTab(tester, 'free');
      await tester.pumpAndSettle();
      for (final line in [
        'Live view, home and away',
        'Alerts with pictures',
        '24/7 recording on your hub',
        'Unlimited cameras',
        'Local AI: detection, search',
      ]) {
        expect(
          find.descendant(
            of: find.byKey(const Key('plans.free')),
            matching: find.text(line),
          ),
          findsOneWidget,
          reason: line,
        );
      }
      expect(subscribe(), findsNothing);
      expect(find.text('More plans'), findsOneWidget);
    });

    // Local AI is free on every hub (ADR 0113): a bundle says it keeps
    // everything in Free, and lists no free feature under its price.
    testWidgets('a bundle keeps everything in Free, local AI not sold', (
      tester,
    ) async {
      await pump(tester, plansState());
      for (final tab in ['unlimited30', 'unlimited180', 'ai']) {
        await _tapTab(tester, tab);
        await tester.pumpAndSettle();
        final bundle = find.byKey(Key('plans.bundle.$tab'));
        expect(
          find.descendant(
            of: bundle,
            matching: find.text('Everything in Free'),
          ),
          findsOneWidget,
          reason: tab,
        );
        for (final free in [
          'Local AI: detection, search',
          'Live view, home and away',
          '24/7 recording on your hub',
        ]) {
          expect(
            find.descendant(of: bundle, matching: find.text(free)),
            findsNothing,
            reason: '$tab: $free',
          );
        }
      }
    });

    testWidgets('Cloud AI held: its tab, Current, and the storage bar', (
      tester,
    ) async {
      // Cloud AI renews in Google Play: on a Play phone it switches here.
      final cubit = await pump(
        tester,
        plansState(entitlements: cloudAi, store: PurchaseStore.googlePlay),
      );
      expect(find.byKey(const Key('plans.bundle.ai')), findsOneWidget);
      expect(
        find.descendant(of: subscribe(), matching: find.text('Current')),
        findsOneWidget,
      );
      expect(find.byKey(const Key('plans.storage')), findsOneWidget);
      expect(find.text('120 GB of 600 GB'), findsOneWidget);
      await _tapTab(tester, 'unlimited30');
      await tester.pumpAndSettle();
      expect(
        find.descendant(of: subscribe(), matching: find.text('Switch')),
        findsOneWidget,
      );
      await tester.tap(subscribe());
      expect(cubit.bought, [PlanProducts.unlimited30Monthly]);
    });

    testWidgets('a bundle renewing in another store: no switch here', (
      tester,
    ) async {
      final cubit = await pump(tester, plansState(entitlements: cloudAi));
      await _tapTab(tester, 'unlimited30');
      await tester.pumpAndSettle();
      expect(
        tester.widget<CsButton>(subscribe()).onPressed,
        isNull,
        reason: 'Google Play owns it; an App Store phone cannot replace it',
      );
      await tester.tap(subscribe());
      expect(cubit.bought, isEmpty);
    });

    testWidgets('near the cap: amber, Almost full', (tester) async {
      await pump(tester, plansState(entitlements: unlimited30));
      expect(find.text('Almost full'), findsOneWidget);
      expect(find.text('210 GB of 250 GB'), findsOneWidget);
    });
  });
}
