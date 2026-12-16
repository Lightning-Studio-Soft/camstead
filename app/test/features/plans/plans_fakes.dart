import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/plans/domain/browser_checkout.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/plans_repository.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter_test/flutter_test.dart' show fail;

import '../account/account_fakes.dart';

/// A plans fixture (contracts/fixtures/plans), shared with the cloud.
Map<String, dynamic> plansFixture(String name) => (jsonDecode(
  File('../contracts/fixtures/plans/$name').readAsStringSync(),
) as Map).cast<String, dynamic>();

/// The fixtures' entitlements.
Entitlements fixtureEntitlements(String name) =>
    Entitlements.fromJson(plansFixture(name));

final Entitlements plusTrial = PurchaseResult.fromJson(
  plansFixture('purchase_result.json'),
).entitlements;
final Entitlements plusActive = fixtureEntitlements('entitlements_plus.json');
final Entitlements plusExpired = fixtureEntitlements(
  'entitlements_expired.json',
);
final Entitlements lifetimeExtra = fixtureEntitlements(
  'entitlements_lifetime.json',
);
final PlanOffer founderOffer = PlanOffer.fromJson(
  plansFixture('offer_founder.json'),
);
final PlanOffer closedOffer = PlanOffer.fromJson(
  plansFixture('offer_closed.json'),
);

/// Plus yearly whose renewal failed, in its grace period until Oct 26.
final Entitlements plusGrace = fixtureEntitlements('entitlements_grace.json');

/// Cloud AI monthly on Google Play, 120 GB of 600 GB used (ADR 0118).
final Entitlements cloudAi = fixtureEntitlements('entitlements_cloud_ai.json');

/// Cloud Unlimited 30 monthly in the App Store, at 84 % of its cap.
final Entitlements unlimited30 = fixtureEntitlements(
  'entitlements_cloud_unlimited30.json',
);

/// What the US App Store sells (ADR 0016's and ADR 0118's prices).
const usProducts = <String, StoreProduct>{
  PlanProducts.unlimited30Monthly: StoreProduct(
    id: PlanProducts.unlimited30Monthly,
    price: r'$4.99',
    rawPrice: 4.99,
    currencyCode: 'USD',
  ),
  PlanProducts.unlimited30Yearly: StoreProduct(
    id: PlanProducts.unlimited30Yearly,
    price: r'$49.99',
    rawPrice: 49.99,
    currencyCode: 'USD',
  ),
  PlanProducts.unlimited180Monthly: StoreProduct(
    id: PlanProducts.unlimited180Monthly,
    price: r'$9.99',
    rawPrice: 9.99,
    currencyCode: 'USD',
  ),
  PlanProducts.unlimited180Yearly: StoreProduct(
    id: PlanProducts.unlimited180Yearly,
    price: r'$99.99',
    rawPrice: 99.99,
    currencyCode: 'USD',
  ),
  PlanProducts.aiMonthly: StoreProduct(
    id: PlanProducts.aiMonthly,
    price: r'$14.99',
    rawPrice: 14.99,
    currencyCode: 'USD',
  ),
  PlanProducts.aiYearly: StoreProduct(
    id: PlanProducts.aiYearly,
    price: r'$149.99',
    rawPrice: 149.99,
    currencyCode: 'USD',
  ),
  PlanProducts.plusMonthly: StoreProduct(
    id: PlanProducts.plusMonthly,
    price: r'$2.49',
    rawPrice: 2.49,
    currencyCode: 'USD',
    freeTrial: true,
  ),
  PlanProducts.plusYearly: StoreProduct(
    id: PlanProducts.plusYearly,
    price: r'$19.99',
    rawPrice: 19.99,
    currencyCode: 'USD',
  ),
  PlanProducts.lifetime: StoreProduct(
    id: PlanProducts.lifetime,
    price: r'$79.99',
    rawPrice: 79.99,
    currencyCode: 'USD',
  ),
  PlanProducts.lifetimeFounder: StoreProduct(
    id: PlanProducts.lifetimeFounder,
    price: r'$59.99',
    rawPrice: 59.99,
    currencyCode: 'USD',
  ),
  PlanProducts.extra25: StoreProduct(
    id: PlanProducts.extra25,
    price: r'$2.49',
    rawPrice: 2.49,
    currencyCode: 'USD',
  ),
  PlanProducts.extra50: StoreProduct(
    id: PlanProducts.extra50,
    price: r'$4.99',
    rawPrice: 4.99,
    currencyCode: 'USD',
  ),
  PlanProducts.extra100: StoreProduct(
    id: PlanProducts.extra100,
    price: r'$9.99',
    rawPrice: 9.99,
    currencyCode: 'USD',
  ),
  PlanProducts.topup10: StoreProduct(
    id: PlanProducts.topup10,
    price: r'$0.99',
    rawPrice: 0.99,
    currencyCode: 'USD',
  ),
};

/// With Cloud AI Max (ADR 0123), which no store sells yet, at its approved
/// price.
const usProductsWithMax = <String, StoreProduct>{
  ...usProducts,
  PlanProducts.aiMaxMonthly: StoreProduct(
    id: PlanProducts.aiMaxMonthly,
    price: r'$24.99',
    rawPrice: 24.99,
    currencyCode: 'USD',
  ),
  PlanProducts.aiMaxYearly: StoreProduct(
    id: PlanProducts.aiMaxYearly,
    price: r'$249.99',
    rawPrice: 249.99,
    currencyCode: 'USD',
  ),
};

/// Cloud AI Max monthly (ADR 0123).
final Entitlements cloudAiMax = fixtureEntitlements(
  'entitlements_cloud_ai_max.json',
);

/// A StoreKit 2 signed transaction's shape (header.payload.signature).
const jws = 'eyJhbGciOiJFUzI1NiJ9.eyJ0cmFuc2FjdGlvbklkIjoiMSJ9.c2ln';

StorePurchase applePurchase(
  String productId, {
  StorePurchaseStatus status = StorePurchaseStatus.purchased,
  String verification = jws,
  String transactionId = '2000000740000001',
}) => StorePurchase(
  productId: productId,
  store: PurchaseStore.appStore,
  status: status,
  verification: verification,
  transactionId: transactionId,
);

/// The phone's store, driven by the test.
class FakePlanPurchases implements PlanPurchases {
  bool isAvailable = true;
  Map<String, StoreProduct> sells = usProducts;
  bool opens = true;

  /// What "Restore purchases" finds.
  List<StorePurchase> owned = const [];
  final buys = <(String, String, String?)>[];
  final finished = <StorePurchase>[];
  int restores = 0;
  final _updates = StreamController<List<StorePurchase>>.broadcast();

  /// The store reports purchases (bought, restored, canceled…).
  void report(List<StorePurchase> list) => _updates.add(list);

  @override
  PurchaseStore? get store => PurchaseStore.appStore;

  @override
  Future<bool> available() async => isAvailable;

  @override
  Future<Map<String, StoreProduct>> products(Set<String> ids) async => {
    for (final e in sells.entries)
      if (ids.contains(e.key)) e.key: e.value,
  };

  @override
  Stream<List<StorePurchase>> get updates => _updates.stream;

  @override
  Future<bool> buy(
    String productId, {
    required String accountId,
    String? replacing,
  }) async {
    buys.add((productId, accountId, replacing));
    return opens;
  }

  @override
  Future<void> restore() async {
    restores++;
    report(owned);
  }

  @override
  Future<void> finish(StorePurchase purchase) async => finished.add(purchase);
}

/// Stripe Checkout in the browser (a computer, ADR 0110), driven by the
/// test: what was opened, and the app coming back.
class FakeStripePurchases implements PlanPurchases, BrowserCheckout {
  bool opens = true;
  final opened = <Uri>[];
  final _returns = StreamController<CheckoutReturn>.broadcast();

  /// The app comes back from the browser.
  void back(CheckoutReturn r) => _returns.add(r);

  @override
  PurchaseStore? get store => PurchaseStore.stripe;

  @override
  Future<bool> available() async => true;

  @override
  Future<Map<String, StoreProduct>> products(Set<String> ids) async => {
    for (final e in usProducts.entries)
      if (ids.contains(e.key)) e.key: e.value,
  };

  @override
  Stream<List<StorePurchase>> get updates => const Stream.empty();

  @override
  Future<bool> buy(
    String productId, {
    required String accountId,
    String? replacing,
  }) async => fail('Stripe buys through the cloud: $productId');

  @override
  Future<void> restore() async => fail('nothing to restore from Stripe');

  @override
  Future<void> finish(StorePurchase purchase) async {}

  @override
  Future<bool> openPage(Uri url) async {
    opened.add(url);
    return opens;
  }

  @override
  Stream<CheckoutReturn> get returns => _returns.stream;
}

/// The cloud's plans API with canned answers.
class FakePlansRepository implements PlansRepository {
  Result<Entitlements> entitlementsResult = const Ok(Entitlements.free);
  Result<PlanOffer> offerResult = Ok(founderOffer);

  /// Answers a submitted purchase (and whether it was a restore); by
  /// default the cloud accepts it as Plus.
  // ignore: avoid_positional_boolean_parameters
  Result<PurchaseResult> Function(StorePurchase p, bool restore) onSubmit = (
    p,
    _,
  ) => Ok(PurchaseResult(productId: p.productId, entitlements: plusTrial));
  final submitted = <(StorePurchase, bool)>[];
  int entitlementCalls = 0;

  /// Stripe (ADR 0110): the Checkout page or the cloud's refusal, and the
  /// portal.
  Result<StripeUrl> checkoutResult = Ok(
    StripeUrl.fromJson(plansFixture('stripe_checkout.json')),
  );
  Result<StripeUrl> portalResult = Ok(
    StripeUrl.fromJson(plansFixture('stripe_checkout_portal.json')),
  );
  Result<StripePrices> stripePricesResult = Ok(
    StripePrices.fromJson(plansFixture('stripe_prices.json')),
  );
  final checkouts = <String>[];
  int portals = 0;

  /// Answers the next entitlement calls in turn, then [entitlementsResult].
  final entitlementsQueue = <Result<Entitlements>>[];

  @override
  Future<Result<Entitlements>> entitlements() async {
    entitlementCalls++;
    return entitlementsQueue.isNotEmpty
        ? entitlementsQueue.removeAt(0)
        : entitlementsResult;
  }

  @override
  Future<Result<StripeUrl>> stripeCheckout(String productId) async {
    checkouts.add(productId);
    return checkoutResult;
  }

  @override
  Future<Result<StripeUrl>> stripePortal() async {
    portals++;
    return portalResult;
  }

  @override
  Future<Result<PlanOffer>> offer() async => offerResult;

  @override
  Future<Result<StripePrices>> stripePrices() async => stripePricesResult;

  @override
  Future<Result<PurchaseResult>> submit(
    StorePurchase purchase, {
    required bool restore,
  }) async {
    submitted.add((purchase, restore));
    return onSubmit(purchase, restore);
  }
}

AppFailure cloudFailure(String code, int status) => AppFailure(
  status == 403 ? FailureKind.forbidden : FailureKind.unknown,
  code: code,
  status: status,
);

/// A `PlansCubit` showing `s` (screens, goldens): loads nothing.
class SeededPlans extends PlansCubit {
  SeededPlans(PlansState s)
    : super(
        repository: FakePlansRepository(),
        purchases: FakePlanPurchases(),
        account: SeededAccount(AccountState(loaded: true, account: sam)),
      ) {
    emit(s);
  }

  int loads = 0;
  final bought = <String>[];
  int restores = 0;
  int moves = 0;
  int refreshes = 0;
  int manages = 0;
  int cancels = 0;

  /// Shows [s] (an effect, a purchase under way).
  void push(PlansState s) => emit(s);

  @override
  Future<void> start() async {}

  @override
  Future<void> load() async => loads++;

  @override
  Future<void> buy(String productId) async => bought.add(productId);

  @override
  Future<void> restore() async => restores++;

  @override
  Future<void> moveHere() async => moves++;

  @override
  Future<void> refresh() async => refreshes++;

  @override
  Future<void> manage() async => manages++;

  @override
  void cancelCheckout() => cancels++;
}

/// A loaded, signed-in plan state; on a phone's App Store unless [store]
/// says (Stripe on a computer: [checkout] open in the browser).
PlansState plansState({
  Entitlements? entitlements,
  PlanOffer? offer,
  bool signedIn = true,
  String? busy,
  PurchaseStore store = PurchaseStore.appStore,
  String? checkout,
  bool noPortal = false,
  Map<String, StoreProduct>? products,
}) => PlansState(
  loaded: true,
  signedIn: signedIn,
  entitlements: signedIn ? entitlements ?? Entitlements.free : null,
  offer: offer ?? founderOffer,
  products:
      products ?? (store == PurchaseStore.stripe ? stripeProducts : usProducts),
  storeAvailable: true,
  store: store,
  busy: busy,
  checkout: checkout,
  noPortal: noPortal,
);

/// What Stripe sells on a computer: the catalogue's US prices, without a
/// free month unless the account's plan is free.
final Map<String, StoreProduct> stripeProducts = {
  for (final e in usProducts.entries)
    e.key: StoreProduct(
      id: e.key,
      price: e.value.price,
      rawPrice: e.value.rawPrice,
      currencyCode: 'USD',
      freeTrial: e.value.freeTrial,
    ),
};

/// Plus monthly bought through Stripe, in its free month.
final Entitlements plusStripe = fixtureEntitlements('entitlements_stripe.json');
