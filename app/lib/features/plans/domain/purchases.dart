import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:equatable/equatable.dart';

/// The Founder price of Lifetime Plus while it lasts (`GET /v1/plans/offer`).
class FounderOffer extends Equatable {
  const FounderOffer({required this.left, this.endsAt});

  factory FounderOffer.fromJson(Map<String, dynamic> j) => FounderOffer(
    left: (j['left'] as num).toInt(),
    endsAt: switch (j['endsAt']) {
      final String s => DateTime.parse(s),
      _ => null,
    },
  );

  /// Founder purchases left of the first 1,000.
  final int left;

  /// When the 90 days end; null until the launch date is known.
  final DateTime? endsAt;

  @override
  List<Object?> get props => [left, endsAt];
}

/// Which Lifetime Plus the app sells now.
class PlanOffer extends Equatable {
  const PlanOffer({required this.lifetimeProductId, this.founder});

  factory PlanOffer.fromJson(Map<String, dynamic> j) => PlanOffer(
    lifetimeProductId:
        j['lifetimeProductId'] as String? ?? PlanProducts.lifetime,
    founder: switch (j['founder']) {
      final Map<String, dynamic> f => FounderOffer.fromJson(f),
      _ => null,
    },
  );

  /// Before the cloud answered: the regular price.
  static const regular = PlanOffer(lifetimeProductId: PlanProducts.lifetime);

  final String lifetimeProductId;
  final FounderOffer? founder;

  @override
  List<Object?> get props => [lifetimeProductId, founder];
}

/// The cloud's answer to a purchase (`PurchaseResult`).
class PurchaseResult extends Equatable {
  const PurchaseResult({required this.productId, required this.entitlements});

  factory PurchaseResult.fromJson(Map<String, dynamic> j) => PurchaseResult(
    productId: j['productId'] as String,
    entitlements: Entitlements.fromJson(
      j['entitlements'] as Map<String, dynamic>,
    ),
  );

  final String productId;
  final Entitlements entitlements;

  @override
  List<Object?> get props => [productId, entitlements];
}

/// `POST /v1/purchases/apple`: StoreKit 2's signed transaction, or its id
/// for the cloud to fetch from the App Store Server API.
class ApplePurchaseRequest extends Equatable {
  const ApplePurchaseRequest({
    this.signedTransaction,
    this.transactionId,
    this.restore = false,
  }) : assert(
         signedTransaction != null || transactionId != null,
         'one of signedTransaction or transactionId',
       );

  final String? signedTransaction;
  final String? transactionId;
  final bool restore;

  Map<String, dynamic> toJson() => {
    'signedTransaction': ?signedTransaction,
    'transactionId': ?transactionId,
    'restore': restore,
  };

  @override
  List<Object?> get props => [signedTransaction, transactionId, restore];
}

/// `POST /v1/purchases/google`: our product id and Play's purchase token.
class GooglePurchaseRequest extends Equatable {
  const GooglePurchaseRequest({
    required this.productId,
    required this.purchaseToken,
    this.restore = false,
  });

  final String productId;
  final String purchaseToken;
  final bool restore;

  Map<String, dynamic> toJson() => {
    'productId': productId,
    'purchaseToken': purchaseToken,
    'restore': restore,
  };

  @override
  List<Object?> get props => [productId, purchaseToken, restore];
}

/// `POST /v1/purchases/stripe/checkout` (ADR 0110): the product to buy.
class StripeCheckoutRequest extends Equatable {
  const StripeCheckoutRequest(this.productId);

  final String productId;

  Map<String, dynamic> toJson() => {'productId': productId};

  @override
  List<Object?> get props => [productId];
}

/// A Stripe page to open in the browser (`StripeUrl`): Checkout, or the
/// Customer Portal.
class StripeUrl extends Equatable {
  const StripeUrl(this.url);

  factory StripeUrl.fromJson(Map<String, dynamic> j) =>
      StripeUrl(Uri.parse(j['url'] as String));

  final Uri url;

  @override
  List<Object?> get props => [url];
}

/// `GET /v1/plans/stripe/prices`: active Stripe catalogue prices in minor
/// units of [currency], keyed by our product id.
class StripePrices extends Equatable {
  const StripePrices({required this.currency, required this.prices});

  factory StripePrices.fromJson(Map<String, dynamic> j) => StripePrices(
    currency: (j['currency'] as String? ?? 'USD').toUpperCase(),
    prices: switch (j['prices']) {
      final Map<String, dynamic> m => {
        for (final e in m.entries)
          if (e.value case final num n) e.key: n.toInt(),
      },
      _ => const {},
    },
  );

  final String currency;
  final Map<String, int> prices;

  @override
  List<Object?> get props => [currency, prices];
}
