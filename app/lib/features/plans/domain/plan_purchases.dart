import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:equatable/equatable.dart';

/// The store this device buys from.
enum PurchaseStore {
  appStore,
  googlePlay,

  /// Stripe Checkout in the browser (computers, ADR 0110). It reports no
  /// [StorePurchase]: the cloud hears from Stripe (`BrowserCheckout`).
  stripe,
}

/// A product as the phone's store sells it (localized price).
class StoreProduct extends Equatable {
  const StoreProduct({
    required this.id,
    required this.price,
    this.title = '',
    this.rawPrice = 0,
    this.currencyCode = '',
    this.freeTrial = false,
  });

  /// Our id (`plus.monthly`, `recording.tier.129`…).
  final String id;
  final String title;

  /// Formatted by the store ("$2.49", "2,49 €").
  final String price;
  final double rawPrice;
  final String currencyCode;

  /// This store account can still get a free trial (Plus's free month).
  final bool freeTrial;

  @override
  List<Object?> get props => [
    id,
    title,
    price,
    rawPrice,
    currencyCode,
    freeTrial,
  ];
}

enum StorePurchaseStatus {
  /// Waiting on the store (Ask to Buy, a slow payment): nothing to send yet.
  pending,
  purchased,

  /// From "Restore purchases".
  restored,
  canceled,
  error,
}

/// What the store says about one purchase. Purchased and restored ones go
/// to the cloud, which decides; the store's transaction is finished only
/// after the cloud has it ([PlanPurchases.finish]).
class StorePurchase extends Equatable {
  const StorePurchase({
    required this.productId,
    required this.store,
    required this.status,
    this.verification = '',
    this.transactionId,
    this.errorCode,
    this.handle,
  });

  /// Our id, as well as the store tells (a restored Play subscription only
  /// names its family: `PlayProduct.familyId`).
  final String productId;
  final PurchaseStore store;
  final StorePurchaseStatus status;

  /// App Store: StoreKit 2's signed transaction (JWS). Google Play: the
  /// purchase token.
  final String verification;

  /// App Store transaction id; Play order id.
  final String? transactionId;

  /// The store's error code ([StorePurchaseStatus.error]).
  final String? errorCode;

  /// The store's own object, needed to finish it (not compared).
  final Object? handle;

  /// What to send to the cloud for this purchase.
  Object toRequest({required bool restore}) => switch (store) {
    PurchaseStore.appStore when _isJws(verification) => ApplePurchaseRequest(
      signedTransaction: verification,
      restore: restore,
    ),
    PurchaseStore.appStore => ApplePurchaseRequest(
      transactionId: transactionId ?? '',
      restore: restore,
    ),
    PurchaseStore.googlePlay => GooglePurchaseRequest(
      productId: productId,
      purchaseToken: verification,
      restore: restore,
    ),
    PurchaseStore.stripe => throw UnsupportedError(
      'Stripe purchases reach the cloud from Stripe, not from the app',
    ),
  };

  /// A JWS starts with its base64url JSON header (`{"` is `eyJ`); an
  /// App Store receipt (StoreKit 1) is base64 DER (`MII…`).
  static bool _isJws(String s) => s.startsWith('eyJ');

  @override
  List<Object?> get props => [
    productId,
    store,
    status,
    verification,
    transactionId,
    errorCode,
  ];
}

/// Buying through the phone's store (App Store, Google Play), whatever the
/// product: Plus and relay today, cloud recording tiers later. The app
/// never grants anything from here: what was bought goes to the cloud
/// (`contracts/purchases.md`), and the cloud's entitlements are the truth.
abstract interface class PlanPurchases {
  /// The store this device uses; null where there is none (tests, builds
  /// without Camstead cloud).
  PurchaseStore? get store;

  /// The store can take payments here.
  Future<bool> available();

  /// The products the store sells here, by our id (missing ones aren't on
  /// sale in this store or country).
  Future<Map<String, StoreProduct>> products(Set<String> ids);

  /// Every purchase the store reports: bought now, restored, finished
  /// elsewhere, renewed while the app was closed.
  Stream<List<StorePurchase>> get updates;

  /// Opens the store's purchase sheet for [productId], tied to the account
  /// ([accountId], a UUID: Apple's `appAccountToken`, Play's
  /// `obfuscatedAccountId`). The outcome arrives on [updates]. On Play, a
  /// subscription replaces the one owned in its group ([replacing], else
  /// found by the store). False when the sheet couldn't open.
  Future<bool> buy(
    String productId, {
    required String accountId,
    String? replacing,
  });

  /// Asks the store for this store account's purchases; they arrive on
  /// [updates] as [StorePurchaseStatus.restored].
  Future<void> restore();

  /// Tells the store the purchase was delivered (StoreKit's finish, Play's
  /// acknowledge; the cloud also acknowledges and consumes on Play).
  Future<void> finish(StorePurchase purchase);
}

/// No store (tests; a computer without the plugins).
class UnavailablePlanPurchases implements PlanPurchases {
  const UnavailablePlanPurchases();

  @override
  PurchaseStore? get store => null;

  @override
  Future<bool> available() async => false;

  @override
  Future<Map<String, StoreProduct>> products(Set<String> ids) async => const {};

  @override
  Stream<List<StorePurchase>> get updates => const Stream.empty();

  @override
  Future<bool> buy(
    String productId, {
    required String accountId,
    String? replacing,
  }) async => false;

  @override
  Future<void> restore() async {}

  @override
  Future<void> finish(StorePurchase purchase) async {}
}
