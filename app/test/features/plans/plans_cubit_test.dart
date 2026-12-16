import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../account/account_fakes.dart';
import 'plans_fakes.dart';

/// Lets the store's stream and the cloud's answers run.
Future<void> settle() async {
  for (var i = 0; i < 5; i++) {
    await Future<void>.delayed(Duration.zero);
  }
}

void main() {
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

  group('load', () {
    blocTest<PlansCubit, PlansState>(
      'signed in: the cloud entitlements, the offer and the store prices',
      setUp: () => repo.entitlementsResult = Ok(plusActive),
      build: build,
      act: (c) => c.start(),
      verify: (c) {
        final s = c.state;
        expect((s.loaded, s.signedIn), (true, true));
        expect(s.entitlements, plusActive);
        expect(s.offer, founderOffer);
        expect(s.lifetimeId, PlanProducts.lifetimeFounder);
        expect(s.products[PlanProducts.plusMonthly]?.price, r'$2.49');
        expect(s.storeAvailable, isTrue);
      },
    );

    blocTest<PlansCubit, PlansState>(
      'signed out: no entitlements asked, free shown',
      setUp: () => account = SeededAccount(const AccountState(loaded: true)),
      build: build,
      act: (c) => c.load(),
      verify: (c) {
        expect(repo.entitlementCalls, 0);
        expect(c.state.signedIn, isFalse);
        expect(c.state.entitlements, isNull);
        expect(c.state.shown, Entitlements.free);
      },
    );

    blocTest<PlansCubit, PlansState>(
      'the cloud failing keeps what was known, and says so',
      setUp: () =>
          repo.entitlementsResult = const Err(AppFailure(FailureKind.offline)),
      build: build,
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.entitlementsFailed, isTrue);
        expect(c.state.shown, Entitlements.free);
      },
    );

    blocTest<PlansCubit, PlansState>(
      'no store here: no products',
      setUp: () => store.isAvailable = false,
      build: build,
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.storeAvailable, isFalse);
        expect(c.state.products, isEmpty);
      },
    );
  });

  group('buying', () {
    test('signed out: asks to sign in, never opens the store', () async {
      account = SeededAccount(const AccountState(loaded: true));
      final c = build();
      await c.buy(PlanProducts.plusMonthly);
      expect(c.state.effect, PlansEffect.signInFirst);
      expect(store.buys, isEmpty);
      await c.close();
    });

    test(
      'opens the store with the account id, then the cloud decides',
      () async {
        final c = build();
        await c.start();
        await c.buy(PlanProducts.plusMonthly);
        expect(store.buys.single, (PlanProducts.plusMonthly, sam.id, null));
        expect(c.state.busy, PlanProducts.plusMonthly);

        final bought = applePurchase(PlanProducts.plusMonthly);
        store.report([bought]);
        await settle();
        expect(repo.submitted.single, (bought, false));
        expect(store.finished.single, bought, reason: 'finished after');
        expect(c.state.entitlements, plusTrial);
        expect(c.state.busy, isNull);
        expect(c.state.effect, PlansEffect.purchased);
        await c.close();
      },
    );

    test('a switch names what it replaces in its store group', () async {
      repo.entitlementsResult = Ok(lifetimeExtra);
      final c = build();
      await c.load();
      // Lifetime Plus with Extra relay 25 GB: a bigger size replaces it.
      await c.buy(PlanProducts.extra100);
      expect(store.buys.last, (
        PlanProducts.extra100,
        sam.id,
        PlanProducts.extra25,
      ));
      await c.close();

      repo.entitlementsResult = Ok(plusActive); // Plus monthly
      final d = build();
      await d.load();
      await d.buy(PlanProducts.plusYearly);
      expect(store.buys.last, (
        PlanProducts.plusYearly,
        sam.id,
        PlanProducts.plusMonthly,
      ));
      await d.close();

      repo.entitlementsResult = Ok(plusExpired); // ended: nothing held
      final e = build();
      await e.load();
      await e.buy(PlanProducts.plusYearly);
      expect(store.buys.last, (PlanProducts.plusYearly, sam.id, null));
      await e.close();
    });

    test('the store sheet not opening says so', () async {
      store.opens = false;
      final c = build();
      await c.buy(PlanProducts.topup10);
      expect(c.state.busy, isNull);
      expect(c.state.effect, PlansEffect.failed);
      expect(c.state.failure?.code, 'store');
      await c.close();
    });

    test('canceled in the store: nothing sent, nothing shown', () async {
      final c = build();
      await c.start();
      await c.buy(PlanProducts.plusYearly);
      store.report([
        applePurchase(
          PlanProducts.plusYearly,
          status: StorePurchaseStatus.canceled,
        ),
      ]);
      await settle();
      expect(repo.submitted, isEmpty);
      expect(c.state.busy, isNull);
      expect(c.state.effect, isNull);
      await c.close();
    });

    test('waiting on the store (Ask to Buy): pending, nothing sent', () async {
      final c = build();
      await c.start();
      store.report([
        applePurchase(
          PlanProducts.plusYearly,
          status: StorePurchaseStatus.pending,
        ),
      ]);
      await settle();
      expect(repo.submitted, isEmpty);
      expect(c.state.effect, PlansEffect.pending);
      await c.close();
    });

    test("another account's purchase waits for Move here", () async {
      repo.onSubmit = (p, restore) => restore
          ? Ok(PurchaseResult(productId: p.productId, entitlements: plusActive))
          : Err(cloudFailure('other_account', 403));
      final c = build();
      await c.start();
      final bought = applePurchase(PlanProducts.plusYearly);
      store.report([bought]);
      await settle();
      expect(c.state.effect, PlansEffect.otherAccount);
      expect(c.state.toMove, bought);
      expect(store.finished, isEmpty, reason: 'kept until moved');

      await c.moveHere();
      expect(repo.submitted.last, (bought, true));
      expect(store.finished.single, bought);
      expect(c.state.toMove, isNull);
      expect(c.state.entitlements, plusActive);
      expect(c.state.effect, PlansEffect.moved);
      await c.close();
    });

    test('"Not now" leaves it where it is', () async {
      repo.onSubmit = (p, _) => Err(cloudFailure('other_account', 403));
      final c = build();
      await c.start();
      store.report([applePurchase(PlanProducts.plusYearly)]);
      await settle();
      c.keepWhereItIs();
      expect(c.state.toMove, isNull);
      expect(repo.submitted, hasLength(1));
      await c.close();
    });

    test('a pending Play payment is not finished', () async {
      repo.onSubmit = (p, _) => Err(cloudFailure('purchase_pending', 409));
      final c = build();
      await c.start();
      store.report([applePurchase(PlanProducts.topup10)]);
      await settle();
      expect(c.state.effect, PlansEffect.pending);
      expect(store.finished, isEmpty);
      await c.close();
    });

    test('refused for good (400): finished, so it never comes back', () async {
      repo.onSubmit = (p, _) => Err(cloudFailure('bad_request', 400));
      final c = build();
      await c.start();
      store.report([applePurchase(PlanProducts.plusMonthly)]);
      await settle();
      expect(store.finished, hasLength(1));
      expect(c.state.effect, PlansEffect.failed);
      expect(
        c.state.entitlements,
        Entitlements.free,
        reason: 'nothing granted',
      );
      await c.close();
    });

    test('offline: kept, and sent again on the next load', () async {
      var online = false;
      repo.onSubmit = (p, _) => online
          ? Ok(PurchaseResult(productId: p.productId, entitlements: plusTrial))
          : const Err(AppFailure(FailureKind.offline));
      final c = build();
      await c.start();
      final bought = applePurchase(PlanProducts.plusMonthly);
      store.report([bought]);
      await settle();
      expect(store.finished, isEmpty);
      expect(c.state.effect, PlansEffect.failed);
      expect(c.state.entitlements, Entitlements.free);

      online = true;
      await c.load();
      await settle();
      expect(repo.submitted.map((s) => s.$1), [bought, bought]);
      expect(store.finished.single, bought);
      expect(c.state.entitlements, plusTrial);
      await c.close();
    });

    test('purchases are sent one at a time, in order', () async {
      final gate = Completer<void>();
      final order = <String>[];
      final c = PlansCubit(
        repository: _SlowRepo(repo, gate, order),
        purchases: store,
        account: account,
      );
      await c.start();
      store.report([
        applePurchase(PlanProducts.topup10, transactionId: 'a'),
        applePurchase(PlanProducts.extra25, transactionId: 'b'),
      ]);
      await settle();
      expect(order, [PlanProducts.topup10], reason: 'the second waits');
      gate.complete();
      await settle();
      expect(order, [PlanProducts.topup10, PlanProducts.extra25]);
      await c.close();
    });
  });

  // The owner's "Thanks you're all set ×2" (2026-12-14): StoreKit answers
  // the purchase and sends the same transaction to its updates too.
  group('one purchase, one thank-you', () {
    late List<PlansEffect> said;
    PlansCubit listening() {
      final c = build();
      said = [];
      var last = 0;
      final sub = c.stream.listen((s) {
        if (s.effect case final e? when s.effectId != last) {
          last = s.effectId;
          said.add(e);
        }
      });
      addTearDown(sub.cancel);
      addTearDown(c.close);
      return c;
    }

    test('the same transaction twice: thanked once, both finished', () async {
      final c = listening();
      await c.start();
      await c.buy(PlanProducts.aiMonthly);
      store
        ..report([applePurchase(PlanProducts.aiMonthly)])
        // Signed again, so not the same text.
        ..report([
          applePurchase(PlanProducts.aiMonthly, verification: '$jws-2'),
        ]);
      await settle();
      await settle();
      expect(said, [PlansEffect.purchased]);
      expect(store.finished, hasLength(2));
    });

    test('a background renewal says nothing, and is finished', () async {
      final c = listening();
      await c.start();
      store.report([applePurchase(PlanProducts.aiMonthly)]);
      await settle();
      expect(said, isEmpty);
      expect(c.state.entitlements, plusTrial, reason: 'the plan is shown');
      expect(store.finished, hasLength(1));
    });

    test('another plan renewing meanwhile leaves the purchase open', () async {
      final c = listening();
      await c.start();
      await c.buy(PlanProducts.aiMonthly);
      store.report([applePurchase(PlanProducts.extra25, transactionId: '1')]);
      await settle();
      expect(said, isEmpty);
      expect(c.state.busy, PlanProducts.aiMonthly);
      store.report([applePurchase(PlanProducts.aiMonthly, transactionId: '2')]);
      await settle();
      expect(said, [PlansEffect.purchased]);
      expect(c.state.busy, isNull);
    });

    test('a purchase waiting on a parent is thanked when it lands', () async {
      final c = listening();
      await c.start();
      await c.buy(PlanProducts.aiMonthly);
      store.report([
        applePurchase(
          PlanProducts.aiMonthly,
          status: StorePurchaseStatus.pending,
        ),
      ]);
      await settle();
      store.report([applePurchase(PlanProducts.aiMonthly)]);
      await settle();
      expect(said, [PlansEffect.pending, PlansEffect.purchased]);
    });

    test(
      'offline: one failure, and one thank-you once it is through',
      () async {
        var online = false;
        repo.onSubmit = (p, _) => online
            ? Ok(
                PurchaseResult(productId: p.productId, entitlements: plusTrial),
              )
            : const Err(AppFailure(FailureKind.offline));
        final c = listening();
        await c.start();
        await c.buy(PlanProducts.aiMonthly);
        store
          ..report([applePurchase(PlanProducts.aiMonthly)])
          ..report([applePurchase(PlanProducts.aiMonthly)]);
        await settle();
        await settle();
        expect(said, [PlansEffect.failed]);
        online = true;
        await c.load();
        await settle();
        expect(said, [PlansEffect.failed, PlansEffect.purchased]);
      },
    );

    test('canceled, then a renewal of it: nothing said', () async {
      final c = listening();
      await c.start();
      await c.buy(PlanProducts.aiMonthly);
      store.report([
        applePurchase(
          PlanProducts.aiMonthly,
          status: StorePurchaseStatus.canceled,
        ),
      ]);
      await settle();
      store.report([applePurchase(PlanProducts.aiMonthly)]);
      await settle();
      expect(said, isEmpty);
    });
  });

  group('restore', () {
    test('sends every purchase with restore: true and counts them', () async {
      final c = build();
      await c.start();
      store.owned = [
        applePurchase(
          PlanProducts.plusYearly,
          status: StorePurchaseStatus.restored,
          transactionId: '1',
        ),
        applePurchase(
          PlanProducts.extra25,
          status: StorePurchaseStatus.restored,
          transactionId: '2',
        ),
      ];
      await c.restore();
      expect(store.restores, 1);
      expect(repo.submitted.map((s) => s.$2), [true, true]);
      expect(c.state.restoring, isFalse);
      expect(c.state.restoredCount, 2);
      expect(c.state.effect, PlansEffect.restored);
      await c.close();
    });

    test('nothing in the store: says so', () async {
      final c = build();
      await c.start();
      await c.restore();
      expect(c.state.effect, PlansEffect.nothingToRestore);
      await c.close();
    });

    test('signed out: asks to sign in first', () async {
      account = SeededAccount(const AccountState(loaded: true));
      final c = build();
      await c.restore();
      expect(store.restores, 0);
      expect(c.state.effect, PlansEffect.signInFirst);
      await c.close();
    });

    test('the cloud failing every one: failed', () async {
      repo.onSubmit = (p, _) => const Err(AppFailure(FailureKind.offline));
      final c = build();
      await c.start();
      store.owned = [
        applePurchase(
          PlanProducts.lifetime,
          status: StorePurchaseStatus.restored,
        ),
      ];
      await c.restore();
      expect(c.state.effect, PlansEffect.failed);
      expect(c.state.failure?.kind, FailureKind.offline);
      await c.close();
    });
  });

  test('signing out clears the entitlements; signing in loads them', () async {
    final real = AccountCubit(
      repository: FakeAccountRepository()..stored = sam,
    );
    await real.load();
    repo.entitlementsResult = Ok(plusActive);
    final c = PlansCubit(repository: repo, purchases: store, account: real);
    await c.start();
    expect(c.state.entitlements, plusActive);
    await real.signOut();
    await settle();
    expect(c.state.signedIn, isFalse);
    expect(c.state.entitlements, isNull);
    await c.close();
    await real.close();
  });
}

/// Holds the first purchase until [gate] opens, recording the order.
class _SlowRepo extends FakePlansRepository {
  _SlowRepo(this.inner, this.gate, this.order);

  final FakePlansRepository inner;
  final Completer<void> gate;
  final List<String> order;

  @override
  Future<Result<PurchaseResult>> submit(
    StorePurchase purchase, {
    required bool restore,
  }) async {
    order.add(purchase.productId);
    if (order.length == 1) await gate.future;
    return await inner.submit(purchase, restore: restore);
  }
}
