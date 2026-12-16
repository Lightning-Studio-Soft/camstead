import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/plans/domain/browser_checkout.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../account/account_fakes.dart';
import 'plans_cubit_test.dart' show settle;
import 'plans_fakes.dart';

/// Stripe Checkout on a computer (ADR 0110): buying opens the cloud's page
/// in the browser, then waits until the cloud shows it bought; the app
/// coming back (a link, the window's focus) or Refresh asks again.
void main() {
  late FakePlansRepository repo;
  late FakeStripePurchases browser;
  late AccountCubit account;

  setUp(() {
    repo = FakePlansRepository();
    browser = FakeStripePurchases();
    account = SeededAccount(AccountState(loaded: true, account: sam));
  });

  PlansCubit build() => PlansCubit(
    repository: repo,
    purchases: browser,
    account: account,
    linkRetries: const [Duration.zero, Duration.zero],
  );

  /// Loaded, then Checkout for [product] opened.
  Future<void> waiting(
    PlansCubit c, [
    String product = PlanProducts.plusMonthly,
  ]) async {
    await c.start();
    await c.buy(product);
    expect(c.state.checkout, product);
  }

  group('buy', () {
    blocTest<PlansCubit, PlansState>(
      "opens the cloud's Checkout page, then waits for the browser",
      build: build,
      act: (c) async {
        await c.start();
        await c.buy(PlanProducts.plusYearly);
      },
      verify: (c) {
        expect(repo.checkouts, [PlanProducts.plusYearly]);
        expect(browser.opened.single.host, 'checkout.stripe.com');
        final s = c.state;
        expect(
          (s.checkout, s.busy, s.buying),
          (PlanProducts.plusYearly, null, true),
        );
        expect(s.effect, isNull);
        expect(s.stripe, isTrue);
      },
    );

    blocTest<PlansCubit, PlansState>(
      'busy while the cloud makes the page',
      build: build,
      act: (c) async {
        await c.start();
        await c.buy(PlanProducts.topup10);
      },
      verify: (c) {
        // busy, then the checkout open in the browser.
        expect(c.state.checkout, PlanProducts.topup10);
      },
      expect: () => [
        isA<PlansState>().having((s) => s.loaded, 'loaded', true),
        isA<PlansState>().having((s) => s.busy, 'busy', PlanProducts.topup10),
        isA<PlansState>()
            .having((s) => s.busy, 'busy', null)
            .having((s) => s.checkout, 'checkout', PlanProducts.topup10),
      ],
    );

    blocTest<PlansCubit, PlansState>(
      'signed out: sign in first, nothing asked',
      setUp: () => account = SeededAccount(const AccountState(loaded: true)),
      build: build,
      act: (c) => c.buy(PlanProducts.plusMonthly),
      verify: (c) {
        expect(c.state.effect, PlansEffect.signInFirst);
        expect(repo.checkouts, isEmpty);
      },
    );

    blocTest<PlansCubit, PlansState>(
      "cloud recording tiers aren't in Stripe yet: not sold, nothing asked",
      build: build,
      act: (c) async {
        await c.start();
        await c.buy('recording.tier.129');
      },
      verify: (c) {
        expect(c.state.effect, PlansEffect.notSold);
        expect(c.state.failure?.code, PlansCodes.notSold);
        expect(repo.checkouts, isEmpty);
      },
    );

    blocTest<PlansCubit, PlansState>(
      "the browser didn't open: failed, not waiting",
      setUp: () => browser.opens = false,
      build: build,
      act: (c) async {
        await c.start();
        await c.buy(PlanProducts.plusMonthly);
      },
      verify: (c) {
        expect(c.state.checkout, isNull);
        expect(c.state.effect, PlansEffect.failed);
        expect(c.state.failure?.code, PlansCodes.browser);
      },
    );

    blocTest<PlansCubit, PlansState>(
      'a second buy while one waits does nothing',
      build: build,
      act: (c) async {
        await waiting(c);
        await c.buy(PlanProducts.plusYearly);
      },
      verify: (c) => expect(repo.checkouts, [PlanProducts.plusMonthly]),
    );
  });

  group("the cloud's refusals", () {
    final cases = <(String, AppFailure, PlansEffect)>[
      (
        'plan_elsewhere: it renews in the App Store or Google Play',
        cloudFailure('plan_elsewhere', 409),
        PlansEffect.planElsewhere,
      ),
      (
        'conflict: it renews through Stripe already',
        cloudFailure('conflict', 409),
        PlansEffect.alreadyYours,
      ),
      (
        "502: Stripe isn't set up on this cloud",
        cloudFailure('provider_error', 502),
        PlansEffect.notSold,
      ),
      (
        '404: a self-hosted helper sells nothing',
        const AppFailure(FailureKind.notFound, status: 404),
        PlansEffect.notSold,
      ),
      (
        '400: a product Stripe does not sell',
        cloudFailure('bad_request', 400),
        PlansEffect.notSold,
      ),
      ('offline', const AppFailure(FailureKind.offline), PlansEffect.failed),
    ];
    for (final (name, failure, effect) in cases) {
      blocTest<PlansCubit, PlansState>(
        name,
        setUp: () => repo.checkoutResult = Err(failure),
        build: build,
        act: (c) async {
          await c.start();
          await c.buy(PlanProducts.plusYearly);
        },
        verify: (c) {
          final s = c.state;
          expect(
            (s.effect, s.failure, s.busy, s.checkout),
            (effect, failure, null, null),
          );
          expect(browser.opened, isEmpty);
        },
      );
    }

    test('plan_elsewhere is the fixture the cloud sends', () {
      final code =
          (plansFixture('error_plan_elsewhere.json')['error'] as Map)['code'];
      expect(code, 'plan_elsewhere');
    });
  });

  group('coming back from the browser', () {
    blocTest<PlansCubit, PlansState>(
      'the window comes forward, Plus is there: bought, Manage shows',
      build: build,
      act: (c) async {
        await waiting(c);
        repo.entitlementsResult = Ok(plusStripe);
        browser.back(CheckoutReturn.focus);
        await settle();
      },
      verify: (c) {
        final s = c.state;
        expect(s.effect, PlansEffect.purchased);
        expect(s.checkout, isNull);
        expect(s.entitlements, plusStripe);
        expect((s.stripeBought, s.canManage), (true, true));
      },
    );

    blocTest<PlansCubit, PlansState>(
      'the window comes forward before paying: still waiting, quietly',
      build: build,
      act: (c) async {
        await waiting(c);
        final calls = repo.entitlementCalls;
        browser.back(CheckoutReturn.focus);
        await settle();
        expect(repo.entitlementCalls, calls + 1, reason: 'asked once');
      },
      verify: (c) {
        expect(c.state.checkout, PlanProducts.plusMonthly);
        expect(c.state.effect, isNull);
      },
    );

    blocTest<PlansCubit, PlansState>(
      "the done page's link: asks again while the webhook is on its way",
      build: build,
      act: (c) async {
        await waiting(c);
        repo.entitlementsQueue.addAll([
          const Ok(Entitlements.free),
          const Ok(Entitlements.free),
          Ok(plusStripe),
        ]);
        browser.back(CheckoutReturn.link);
        await settle();
      },
      verify: (c) {
        expect(repo.entitlementsQueue, isEmpty);
        expect(c.state.effect, PlansEffect.purchased);
        expect(c.state.checkout, isNull);
      },
    );

    blocTest<PlansCubit, PlansState>(
      "the done page's link, and the cloud never shows it: still waiting",
      build: build,
      act: (c) async {
        await waiting(c);
        final calls = repo.entitlementCalls;
        browser.back(CheckoutReturn.link);
        await settle();
        expect(repo.entitlementCalls, calls + 3, reason: 'once, then twice');
      },
      verify: (c) => expect(c.state.checkout, PlanProducts.plusMonthly),
    );

    blocTest<PlansCubit, PlansState>(
      "the canceled page's link: no longer waiting, nothing said",
      build: build,
      act: (c) async {
        await waiting(c);
        browser.back(CheckoutReturn.canceled);
        await settle();
      },
      verify: (c) {
        expect(c.state.checkout, isNull);
        expect(c.state.effect, isNull);
      },
    );

    blocTest<PlansCubit, PlansState>(
      'a top-up lands when its 10 GB are there',
      setUp: () => repo.entitlementsResult = Ok(plusStripe),
      build: build,
      act: (c) async {
        await waiting(c, PlanProducts.topup10);
        repo.entitlementsResult = Ok(
          Entitlements.fromJson({
            ...plansFixture('entitlements_stripe.json'),
            'relay': const {
              'monthlyBytes': 20000000000,
              'extraBytes': 25000000000,
              'topupBytes': 10000000000,
            },
          }),
        );
        browser.back(CheckoutReturn.focus);
        await settle();
      },
      verify: (c) => expect(c.state.effect, PlansEffect.purchased),
    );

    blocTest<PlansCubit, PlansState>(
      'not waiting: the link after the portal reloads the plan',
      build: build,
      act: (c) async {
        await c.start();
        await c.manage();
        final calls = repo.entitlementCalls;
        browser.back(CheckoutReturn.focus);
        await settle();
        expect(repo.entitlementCalls, calls, reason: 'the screens do focus');
        browser.back(CheckoutReturn.link);
        await settle();
        expect(repo.entitlementCalls, calls + 1);
      },
    );
  });

  group('Refresh and Cancel', () {
    blocTest<PlansCubit, PlansState>(
      'Refresh while waiting, nothing yet: says so, still waiting',
      build: build,
      act: (c) async {
        await waiting(c);
        await c.refresh();
      },
      verify: (c) {
        expect(c.state.effect, PlansEffect.notYet);
        expect(c.state.checkout, PlanProducts.plusMonthly);
        expect(c.state.refreshing, isFalse);
      },
    );

    blocTest<PlansCubit, PlansState>(
      'Refresh while waiting, paid: bought',
      build: build,
      act: (c) async {
        await waiting(c);
        repo.entitlementsResult = Ok(plusStripe);
        await c.refresh();
      },
      verify: (c) {
        expect(c.state.checkout, isNull);
        expect(c.state.entitlements, plusStripe);
        expect(c.state.refreshing, isFalse);
      },
      // The purchase's toast, then Refresh done (no second toast).
      expect: () => containsAllInOrder(<Matcher>[
        isA<PlansState>().having(
          (s) => s.effect,
          'effect',
          PlansEffect.purchased,
        ),
        isA<PlansState>()
            .having((s) => s.refreshing, 'refreshing', false)
            .having((s) => s.effect, 'effect', null),
      ]),
    );

    blocTest<PlansCubit, PlansState>(
      'Refresh with nothing open: the plan as the cloud has it',
      build: build,
      act: (c) async {
        await c.start();
        repo.entitlementsResult = Ok(plusStripe);
        await c.refresh();
      },
      verify: (c) {
        expect(c.state.entitlements, plusStripe);
        expect(c.state.effect, PlansEffect.refreshed);
      },
    );

    blocTest<PlansCubit, PlansState>(
      "Restore on a computer is Refresh: Stripe purchases don't move",
      build: build,
      act: (c) async {
        await c.start();
        await c.restore();
      },
      verify: (c) => expect(c.state.effect, PlansEffect.refreshed),
    );

    blocTest<PlansCubit, PlansState>(
      'Cancel stops waiting; a payment made later shows on the next load',
      build: build,
      act: (c) async {
        await waiting(c);
        c.cancelCheckout();
        expect(c.state.checkout, isNull);
        repo.entitlementsResult = Ok(plusStripe);
        await c.load();
      },
      verify: (c) {
        expect(c.state.entitlements, plusStripe);
        expect(c.state.buying, isFalse);
      },
    );
  });

  group('Manage: the Customer Portal', () {
    blocTest<PlansCubit, PlansState>(
      'opens the portal in the browser',
      setUp: () => repo.entitlementsResult = Ok(plusStripe),
      build: build,
      act: (c) async {
        await c.start();
        expect(c.state.canManage, isTrue);
        await c.manage();
      },
      verify: (c) {
        expect(repo.portals, 1);
        expect(browser.opened.single.host, 'billing.stripe.com');
        expect(c.state.portalOpening, isFalse);
        expect(c.state.effect, isNull);
      },
    );

    blocTest<PlansCubit, PlansState>(
      '404: nothing bought through Stripe yet, so Manage hides',
      setUp: () {
        repo
          ..entitlementsResult = Ok(plusStripe)
          ..portalResult = const Err(
            AppFailure(FailureKind.notFound, code: 'not_found', status: 404),
          );
      },
      build: build,
      act: (c) async {
        await c.start();
        await c.manage();
      },
      verify: (c) {
        expect(c.state.effect, PlansEffect.nothingToManage);
        expect((c.state.noPortal, c.state.canManage), (true, false));
        expect(browser.opened, isEmpty);
      },
    );

    blocTest<PlansCubit, PlansState>(
      '502: failed, Manage stays',
      setUp: () {
        repo
          ..entitlementsResult = Ok(plusStripe)
          ..portalResult = Err(cloudFailure('provider_error', 502));
      },
      build: build,
      act: (c) async {
        await c.start();
        await c.manage();
      },
      verify: (c) {
        expect(c.state.effect, PlansEffect.failed);
        expect(c.state.canManage, isTrue);
      },
    );

    test('shown for a Stripe customer or a Checkout done', () {
      PlansState s(Entitlements e, {bool bought = false}) => plansState(
        entitlements: e,
        store: PurchaseStore.stripe,
      ).copyWith(stripeBought: bought);
      expect(s(Entitlements.free).canManage, isFalse);
      expect(s(Entitlements.free, bought: true).canManage, isTrue);
      expect(s(plusStripe).canManage, isTrue);
      expect(
        s(lifetimeExtra).canManage,
        isFalse,
        reason: 'Apple Lifetime + Apple Extra has no Stripe customer',
      );
      final appleLifeWithStripeExtra = Entitlements(
        plan: lifetimeExtra.plan,
        state: lifetimeExtra.state,
        store: lifetimeExtra.store,
        productId: lifetimeExtra.productId,
        stripeCustomer: true,
        relay: lifetimeExtra.relay,
        features: lifetimeExtra.features,
      );
      expect(s(appleLifeWithStripeExtra).canManage, isTrue);
      expect(
        plansState(entitlements: plusStripe).canManage,
        isFalse,
        reason: 'never on a phone',
      );
    });
  });

  group('the free month and the account', () {
    blocTest<PlansCubit, PlansState>(
      'a free plan shows the free month on Monthly',
      build: build,
      act: (c) => c.start(),
      verify: (c) =>
          expect(c.state.products[PlanProducts.plusMonthly]?.freeTrial, isTrue),
    );

    blocTest<PlansCubit, PlansState>(
      'an account that had Plus gets none',
      setUp: () => repo.entitlementsResult = Ok(plusExpired),
      build: build,
      act: (c) => c.start(),
      verify: (c) => expect(
        c.state.products[PlanProducts.plusMonthly]?.freeTrial,
        isFalse,
      ),
    );

    blocTest<PlansCubit, PlansState>(
      'another account: no Checkout waiting, Manage asked again',
      setUp: () => repo.portalResult = const Err(
        AppFailure(FailureKind.notFound, status: 404),
      ),
      build: build,
      act: (c) async {
        await waiting(c);
        await c.manage();
        expect(c.state.noPortal, isTrue);
        (account as SeededAccount).push(
          AccountState(
            loaded: true,
            account: Account(id: 'other', createdAt: sam.createdAt),
          ),
        );
        await settle();
      },
      verify: (c) {
        expect(c.state.checkout, isNull);
        expect(c.state.noPortal, isFalse);
      },
    );
  });

  group('checkoutLanded', () {
    test('Plus: a Stripe subscription that renews now', () {
      expect(
        checkoutLanded(PlanProducts.plusMonthly, Entitlements.free, plusStripe),
        isTrue,
      );
      expect(
        checkoutLanded(PlanProducts.plusMonthly, plusStripe, plusStripe),
        isFalse,
      );
      // Plus from the App Store isn't a Stripe purchase.
      expect(
        checkoutLanded(PlanProducts.plusMonthly, Entitlements.free, plusActive),
        isFalse,
      );
      // Cancelled for the period's end, then bought again.
      final cancelled = Entitlements.fromJson({
        ...plansFixture('entitlements_stripe.json'),
        'renews': false,
      });
      expect(
        checkoutLanded(PlanProducts.plusMonthly, cancelled, plusStripe),
        isTrue,
      );
    });

    test('Lifetime Plus, Extra relay and a top-up', () {
      expect(
        checkoutLanded(PlanProducts.lifetimeFounder, plusStripe, lifetimeExtra),
        isTrue,
      );
      expect(
        checkoutLanded(PlanProducts.extra25, Entitlements.free, plusStripe),
        isTrue,
      );
      expect(
        checkoutLanded(PlanProducts.extra50, Entitlements.free, plusStripe),
        isFalse,
      );
      expect(
        checkoutLanded(PlanProducts.topup10, plusStripe, plusStripe),
        isFalse,
      );
      expect(
        checkoutLanded(PlanProducts.topup10, plusStripe, plusExpired),
        isTrue,
        reason: '3 GB of top-ups now',
      );
    });
  });
}
