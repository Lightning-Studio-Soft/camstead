import 'dart:async';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:flutter/foundation.dart' show visibleForTesting;
import 'package:in_app_purchase/in_app_purchase.dart';
import 'package:in_app_purchase_android/billing_client_wrappers.dart';
import 'package:in_app_purchase_android/in_app_purchase_android.dart';
import 'package:in_app_purchase_storekit/store_kit_2_wrappers.dart';

/// [PlanPurchases] over `in_app_purchase`: StoreKit 2 on iOS (the plugin's
/// default since 0.4: `serverVerificationData` is the transaction's JWS,
/// `applicationUserName` becomes `appAccountToken` when it's a UUID), Play
/// Billing on Android (`applicationUserName` is `obfuscatedAccountId`;
/// Plus and Extra relay are base plans of the `plus` and `relay.extra`
/// subscriptions, `PlayProduct`).
class StorePlanPurchases implements PlanPurchases {
  StorePlanPurchases({InAppPurchase? iap})
    : _iap = iap ?? InAppPurchase.instance;

  final InAppPurchase _iap;

  /// What [products] found, to buy from: the store's object and, on Play,
  /// the offer to buy (the free month when the account can still get it).
  final _details = <String, (ProductDetails, String?)>{};

  /// Play: the base plan bought last per subscription, so the purchase
  /// that comes back (which names only the subscription) maps to our id.
  final _bought = <String, String>{};

  @override
  PurchaseStore? get store => !PlatformCaps.current.storePurchases
      ? null
      : PlatformCaps.current.isIOS
      ? PurchaseStore.appStore
      : PurchaseStore.googlePlay;

  @override
  Future<bool> available() async {
    if (store == null) return false;
    try {
      return await _iap.isAvailable();
    } on Object catch (e) {
      Log.w('plans', 'store unavailable', e);
      return false;
    }
  }

  @override
  Future<Map<String, StoreProduct>> products(Set<String> ids) async {
    final s = store;
    if (s == null) return const {};
    final query = s == PurchaseStore.googlePlay
        ? {for (final id in ids) PlayProduct.of(id).productId}
        : ids;
    final ProductDetailsResponse response;
    try {
      response = await _iap.queryProductDetails(query);
    } on Object catch (e) {
      Log.w('plans', 'products failed', e);
      return const {};
    }
    if (response.error case final IAPError e) {
      Log.w('plans', 'products: ${e.code} ${e.message}');
    }
    final out = <String, StoreProduct>{};
    for (final d in response.productDetails) {
      final found = s == PurchaseStore.googlePlay
          ? _fromPlay(d)
          : await _fromAppStore(d);
      if (found == null || !ids.contains(found.$1.id)) continue;
      final (product, offerToken) = found;
      // Play lists a base plan and each of its offers: keep the free
      // month's offer when there is one.
      final had = out[product.id];
      if (had != null && had.freeTrial && !product.freeTrial) continue;
      out[product.id] = product;
      _details[product.id] = (d, offerToken);
    }
    return out;
  }

  Future<(StoreProduct, String?)?> _fromAppStore(ProductDetails d) async {
    var trial = false;
    if (d.id == PlanProducts.plusMonthly) {
      try {
        trial = await SK2Product.isIntroductoryOfferEligible(d.id);
      } on Object catch (e) {
        Log.w('plans', 'intro offer eligibility', e);
      }
    }
    return (
      StoreProduct(
        id: d.id,
        title: d.title,
        price: d.price,
        rawPrice: d.rawPrice,
        currencyCode: d.currencyCode,
        freeTrial: trial,
      ),
      null,
    );
  }

  (StoreProduct, String?)? _fromPlay(ProductDetails d) {
    if (d is! GooglePlayProductDetails) return null;
    final index = d.subscriptionIndex;
    if (index == null) {
      final id = PlayProduct.ourId(d.id);
      if (id == null) return null;
      return (
        StoreProduct(
          id: id,
          title: d.title,
          price: d.price,
          rawPrice: d.rawPrice,
          currencyCode: d.currencyCode,
        ),
        null,
      );
    }
    final offer = d.productDetails.subscriptionOfferDetails![index];
    final id = PlayProduct.ourId(d.id, offer.basePlanId);
    if (id == null) return null;
    final wanted = PlayProduct.of(id).offerId;
    // An offer other than ours (a promotion we didn't make): skip it.
    if (offer.offerId != null && offer.offerId != wanted) return null;
    // The recurring price is the last phase (the free month comes first).
    final recurring = offer.pricingPhases.last;
    return (
      StoreProduct(
        id: id,
        title: d.title,
        price: recurring.formattedPrice,
        rawPrice: recurring.priceAmountMicros / 1000000,
        currencyCode: recurring.priceCurrencyCode,
        freeTrial: offer.offerId != null && offer.offerId == wanted,
      ),
      offer.offerIdToken,
    );
  }

  @override
  Stream<List<StorePurchase>> get updates => _iap.purchaseStream.map(
    (list) => [for (final d in list) ?_toStorePurchase(d)],
  );

  StorePurchase? _toStorePurchase(PurchaseDetails d) {
    final s = store;
    if (s == null) return null;
    final status = switch (d.status) {
      PurchaseStatus.pending => StorePurchaseStatus.pending,
      PurchaseStatus.purchased => StorePurchaseStatus.purchased,
      PurchaseStatus.restored => StorePurchaseStatus.restored,
      PurchaseStatus.canceled => StorePurchaseStatus.canceled,
      PurchaseStatus.error => StorePurchaseStatus.error,
    };
    final productId = s == PurchaseStore.googlePlay
        ? _bought[d.productID] ??
              PlayProduct.familyId(d.productID) ??
              d.productID
        : d.productID;
    return StorePurchase(
      productId: productId,
      store: s,
      status: status,
      verification: d.verificationData.serverVerificationData,
      transactionId: d.purchaseID,
      errorCode: d.error?.code,
      handle: d,
    );
  }

  @override
  Future<bool> buy(
    String productId, {
    required String accountId,
    String? replacing,
  }) async {
    if (!_details.containsKey(productId)) await products({productId});
    final found = _details[productId];
    if (found == null) return false;
    final (details, offerToken) = found;
    final PurchaseParam param;
    if (store == PurchaseStore.googlePlay) {
      final play = PlayProduct.of(productId);
      final previous = replacing ?? _bought[play.productId];
      // Plus and the bundles are one family in several Play subscriptions
      // (ADR 0118): replace the one the account holds.
      final from =
          previous != null &&
              PlanProducts.group(previous) == PlanProducts.group(productId)
          ? PlayProduct.of(previous).productId
          : play.productId;
      final old = play.isSubscription ? await _ownedOnPlay(from) : null;
      if (play.isSubscription) _bought[play.productId] = productId;
      param = GooglePlayPurchaseParam(
        productDetails: details,
        applicationUserName: accountId,
        offerToken: offerToken,
        changeSubscriptionParam: old == null
            ? null
            : ChangeSubscriptionParam(
                oldPurchaseDetails: old,
                replacementMode: replacement(
                  from: previous ?? '',
                  to: productId,
                ),
              ),
      );
    } else {
      // StoreKit 2: a UUID here is the transaction's appAccountToken.
      param = PurchaseParam(
        productDetails: details,
        applicationUserName: accountId,
      );
    }
    try {
      // Top-ups are consumed by the cloud once it credited them (Play),
      // or by finishing the transaction (StoreKit).
      return PlanProducts.isConsumable(productId)
          ? await _iap.buyConsumable(purchaseParam: param, autoConsume: false)
          : await _iap.buyNonConsumable(purchaseParam: param);
    } on Object catch (e) {
      Log.w('plans', 'buy $productId failed to start', e);
      return false;
    }
  }

  /// The Play subscription owned in [playProductId], to replace.
  Future<GooglePlayPurchaseDetails?> _ownedOnPlay(String playProductId) async {
    try {
      final past = await _iap
          .getPlatformAddition<InAppPurchaseAndroidPlatformAddition>()
          .queryPastPurchases();
      return past.pastPurchases
          .where((p) => p.productID == playProductId)
          .firstOrNull;
    } on Object catch (e) {
      Log.w('plans', 'past purchases', e);
      return null;
    }
  }

  /// Plus monthly and yearly are one level: the switch waits for the
  /// renewal. A bigger Extra relay or a higher cloud bundle starts now
  /// (prorated), a smaller one at renewal (`contracts/purchases.md`).
  @visibleForTesting
  static ReplacementMode replacement({
    required String from,
    required String to,
  }) {
    final up =
        PlanProducts.extraBytes(to) > PlanProducts.extraBytes(from) ||
        PlanProducts.level(to) > PlanProducts.level(from);
    return up ? ReplacementMode.withTimeProration : ReplacementMode.deferred;
  }

  @override
  Future<void> restore() => _iap.restorePurchases();

  @override
  Future<void> finish(StorePurchase purchase) async {
    final d = purchase.handle;
    if (d is! PurchaseDetails) return;
    // Restored StoreKit transactions are already finished; Play's are
    // acknowledged by the cloud (completing again is a no-op there).
    if (!d.pendingCompletePurchase) return;
    try {
      await _iap.completePurchase(d);
    } on Object catch (e) {
      Log.w('plans', 'finish failed', e);
    }
  }
}
