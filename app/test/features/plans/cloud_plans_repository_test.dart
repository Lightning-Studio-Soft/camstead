import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/plans/data/cloud_plans_repository.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import '../account/account_fakes.dart';
import 'plans_fakes.dart';

void main() {
  late FakeCloud cloud;
  late CloudPlansRepository repo;

  setUp(() {
    cloud = FakeCloud((r) => (404, null));
    repo = CloudPlansRepository(
      dio: Dio(BaseOptions(baseUrl: 'https://api.example'))
        ..httpClientAdapter = cloud,
    );
  });

  test('entitlements come from GET /v1/me/entitlements', () async {
    cloud.handler = (r) => (200, plansFixture('entitlements_plus.json'));
    final e = (await repo.entitlements()).valueOrNull!;
    expect(cloud.requests.single.path, '/v1/me/entitlements');
    expect(e.plan, Plan.plus);
  });

  test('the offer is asked without the account token', () async {
    cloud.handler = (r) => (200, plansFixture('offer_founder.json'));
    final o = (await repo.offer()).valueOrNull!;
    final req = cloud.requests.single;
    expect((req.method, req.path), ('GET', '/v1/plans/offer'));
    expect(req.extra['auth'], isFalse);
    expect(o.founder?.left, 988);
  });

  test('an App Store purchase posts its JWS to /v1/purchases/apple', () async {
    cloud.handler = (r) => (200, plansFixture('purchase_result.json'));
    final r = await repo.submit(
      applePurchase(PlanProducts.plusMonthly),
      restore: false,
    );
    final req = cloud.requests.single;
    expect((req.method, req.path), ('POST', '/v1/purchases/apple'));
    expect(req.data, {'signedTransaction': jws, 'restore': false});
    expect(r.valueOrNull?.entitlements.state, PlanState.trial);
  });

  test('a Play purchase posts our id and its token, restored', () async {
    cloud.handler = (r) => (200, plansFixture('purchase_result.json'));
    await repo.submit(
      const StorePurchase(
        productId: PlanProducts.plusYearly,
        store: PurchaseStore.googlePlay,
        status: StorePurchaseStatus.restored,
        verification: 'play-token',
      ),
      restore: true,
    );
    final req = cloud.requests.single;
    expect(req.path, '/v1/purchases/google');
    expect(req.data, {
      'productId': PlanProducts.plusYearly,
      'purchaseToken': 'play-token',
      'restore': true,
    });
  });

  test("another account's purchase: 403 other_account", () async {
    cloud.handler = (r) => (403, plansFixture('error_other_account.json'));
    final r = await repo.submit(
      applePurchase(PlanProducts.plusYearly),
      restore: false,
    );
    final f = r.failureOrNull!;
    expect(
      (f.code, f.status, f.kind),
      ('other_account', 403, FailureKind.forbidden),
    );
  });

  group('Stripe (ADR 0110)', () {
    test('Checkout posts the fixture request and answers its URL', () async {
      cloud.handler = (r) => (200, plansFixture('stripe_checkout.json'));
      final r = await repo.stripeCheckout(PlanProducts.plusMonthly);
      final req = cloud.requests.single;
      expect((req.method, req.path), ('POST', '/v1/purchases/stripe/checkout'));
      expect(req.data, plansFixture('stripe_checkout_request.json'));
      expect(
        r.valueOrNull?.url,
        Uri.parse(plansFixture('stripe_checkout.json')['url'] as String),
      );
    });

    test('the portal posts no body and answers its URL', () async {
      cloud.handler = (r) => (200, plansFixture('stripe_checkout_portal.json'));
      final r = await repo.stripePortal();
      final req = cloud.requests.single;
      expect((req.method, req.path), ('POST', '/v1/purchases/stripe/portal'));
      expect(req.data, isNull);
      expect(r.valueOrNull?.url.host, 'billing.stripe.com');
    });

    test('409 plan_elsewhere carries its code', () async {
      cloud.handler = (r) => (409, plansFixture('error_plan_elsewhere.json'));
      final f = (await repo.stripeCheckout(PlanProducts.plusYearly))
          .failureOrNull!;
      expect((f.code, f.status), ('plan_elsewhere', 409));
    });

    test(
      '404 from a self-hosted helper, and before a first Checkout',
      () async {
        cloud.handler = (r) => (404, null);
        expect(
          (await repo.stripeCheckout('plus.monthly')).failureOrNull?.status,
          404,
        );
        expect((await repo.stripePortal()).failureOrNull?.status, 404);
      },
    );
  });

  test('a pending Play payment: 409 purchase_pending', () async {
    cloud.handler = (r) => (
      409,
      {
        'error': {'code': 'purchase_pending', 'message': 'Pending'},
      },
    );
    final r = await repo.submit(
      applePurchase(PlanProducts.topup10),
      restore: false,
    );
    expect(r.failureOrNull?.code, 'purchase_pending');
  });
}
