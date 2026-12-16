import 'dart:io';

import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:flutter_test/flutter_test.dart';

import 'plans_fakes.dart';

/// contracts/purchases.md: every fixture in contracts/fixtures/plans that
/// the app sends or reads, asserted against the cloud's JSON.
void main() {
  group('requests serialize exactly as the fixtures', () {
    test('Apple, StoreKit 2 signed transaction', () {
      final f = plansFixture('purchase_apple_request.json');
      final r = applePurchase(
        PlanProducts.plusMonthly,
        verification: f['signedTransaction'] as String,
      ).toRequest(restore: false);
      expect(r, isA<ApplePurchaseRequest>());
      expect((r as ApplePurchaseRequest).toJson(), f);
    });

    test('Apple, a transaction id to restore (no JWS)', () {
      final f = plansFixture('purchase_apple_restore_request.json');
      final r = applePurchase(
        PlanProducts.plusMonthly,
        status: StorePurchaseStatus.restored,
        verification: 'MIIT…base64 app receipt',
        transactionId: f['transactionId'] as String,
      ).toRequest(restore: true);
      expect((r as ApplePurchaseRequest).toJson(), f);
    });

    test('Google, our product id and the purchase token', () {
      final f = plansFixture('purchase_google_request.json');
      final r = StorePurchase(
        productId: f['productId'] as String,
        store: PurchaseStore.googlePlay,
        status: StorePurchaseStatus.purchased,
        verification: f['purchaseToken'] as String,
        transactionId: 'GPA.3333-0000-0000-00000',
      ).toRequest(restore: false);
      expect((r as GooglePurchaseRequest).toJson(), f);
    });
  });

  test('PurchaseResult reads the product and the entitlements', () {
    final r = PurchaseResult.fromJson(plansFixture('purchase_result.json'));
    expect(r.productId, PlanProducts.plusMonthly);
    expect(r.entitlements.plan, Plan.plus);
    expect(r.entitlements.state, PlanState.trial);
    expect(r.entitlements.productId, PlanProducts.plusMonthly);
    expect(r.entitlements.isPaid, isTrue);
    expect(r.entitlements.relay.monthlyBytes, 20 * PlanProducts.gb);
  });

  group('offers', () {
    test('Founder price with its end', () {
      final o = PlanOffer.fromJson(plansFixture('offer_founder.json'));
      expect(o.lifetimeProductId, PlanProducts.lifetimeFounder);
      expect(
        o.founder,
        FounderOffer(left: 988, endsAt: DateTime.utc(2027, 1, 10)),
      );
    });

    test('Founder price before the launch date is known', () {
      final o = PlanOffer.fromJson(
        plansFixture('offer_founder_unstarted.json'),
      );
      expect(o.founder, const FounderOffer(left: 1000));
    });

    test('closed: the regular price', () {
      final o = PlanOffer.fromJson(plansFixture('offer_closed.json'));
      expect(o, PlanOffer.regular);
    });
  });

  group('entitlements', () {
    test('an expired Plus works like free and keeps its top-ups', () {
      expect(plusExpired.plan, Plan.plus);
      expect(plusExpired.state, PlanState.expired);
      expect(plusExpired.store, PlanStore.google);
      expect(plusExpired.isPaid, isFalse);
      expect(plusExpired.relay.monthlyBytes, PlanProducts.gb);
      expect(plusExpired.relay.topupBytes, 3 * PlanProducts.gb);
      expect(plusExpired.features, const PlanFeatures());
    });

    test('Lifetime Plus has no end and adds Extra relay', () {
      expect(lifetimeExtra.plan, Plan.lifetime);
      expect(lifetimeExtra.expiresAt, isNull);
      expect(lifetimeExtra.isPaid, isTrue);
      expect(lifetimeExtra.relay.monthlyBytes, 5 * PlanProducts.gb);
      expect(
        PlanProducts.extraFor(lifetimeExtra.relay.extraBytes),
        PlanProducts.extra25,
      );
    });
  });

  test('error_other_account is the code the app offers "Move here" for', () {
    final f = plansFixture('error_other_account.json');
    expect((f['error'] as Map)['code'], 'other_account');
  });

  test('every plans fixture is in the manifest, as the cloud checks', () {
    final manifest = plansFixture('manifest.json');
    final files = Directory('../contracts/fixtures/plans')
        .listSync()
        .map((f) => f.uri.pathSegments.last)
        .where((n) => n.endsWith('.json') && n != 'manifest.json');
    expect(files.where((f) => !manifest.containsKey(f)), isEmpty);
    expect(
      manifest.keys.where(
        (f) => !File('../contracts/fixtures/plans/$f').existsSync(),
      ),
      isEmpty,
    );
  });

  group('Stripe (ADR 0110, built in phase 6b)', () {
    test('checkout names one of our products and answers a URL', () {
      final r = plansFixture('stripe_checkout_request.json');
      expect(r.keys, ['productId']);
      expect(PlanProducts.all, contains(r['productId']));
      for (final name in [
        'stripe_checkout.json',
        'stripe_checkout_portal.json',
      ]) {
        final u = Uri.parse(plansFixture(name)['url'] as String);
        expect(u.scheme, 'https', reason: name);
      }
    });

    test('plan_elsewhere: the plan renews in another store', () {
      final f = plansFixture('error_plan_elsewhere.json');
      expect((f['error'] as Map)['code'], 'plan_elsewhere');
    });

    test('entitlements bought with Stripe read their store', () {
      final e = fixtureEntitlements('entitlements_stripe.json');
      expect((e.store, e.plan, e.isPaid), (PlanStore.stripe, Plan.plus, true));
      expect((e.stripeCustomer, e.trialEligible), (true, false));
      expect(
        (Entitlements.free.stripeCustomer, Entitlements.free.trialEligible),
        (false, true),
      );
    });
  });

  group('Play products', () {
    test('our ids map to Play products and base plans, and back', () {
      for (final id in PlanProducts.all) {
        final p = PlayProduct.of(id);
        expect(PlayProduct.ourId(p.productId, p.basePlanId), id, reason: id);
      }
      expect(PlayProduct.of(PlanProducts.plusMonthly).offerId, 'free-month');
      expect(PlayProduct.of(PlanProducts.extra100).basePlanId, '100gb');
      expect(PlayProduct.of(PlanProducts.topup10).isSubscription, isFalse);
      expect(PlayProduct.ourId('plus', 'weekly'), isNull);
      expect(PlayProduct.ourId('somebody.else'), isNull);
    });

    test('a restored subscription names only its family', () {
      expect(PlayProduct.familyId('plus'), PlanProducts.plusMonthly);
      expect(PlayProduct.familyId('relay.extra'), PlanProducts.extra25);
      expect(
        PlayProduct.familyId(PlanProducts.lifetime),
        PlanProducts.lifetime,
      );
    });

    test('recording tiers (phase 4b) are subscriptions of one product', () {
      final p = PlayProduct.of('recording.tier.129');
      expect((p.productId, p.basePlanId), ('recording', 'tier-129'));
      expect(PlayProduct.ourId('recording', 'tier-129'), 'recording.tier.129');
      expect(PlanProducts.isSubscription('recording.tier.129'), isTrue);
      expect(PlanProducts.group('recording.tier.129'), 'recording');
    });
  });
}
