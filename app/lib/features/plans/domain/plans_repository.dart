import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/purchases.dart';

/// Camstead cloud's side of plans (`contracts/purchases.md`). Every call
/// but [offer] needs a signed-in account.
abstract interface class PlansRepository {
  /// `GET /v1/me/entitlements`.
  Future<Result<Entitlements>> entitlements();

  /// `GET /v1/plans/offer` (no account needed).
  Future<Result<PlanOffer>> offer();

  /// `GET /v1/plans/stripe/prices` (no account needed).
  Future<Result<StripePrices>> stripePrices();

  /// Sends a store purchase to the cloud, which checks it with the store.
  /// [restore] moves a subscription or Lifetime Plus to this account.
  /// Failures carry the cloud's code: `other_account` (403),
  /// `purchase_pending` (409), `bad_request` (400, permanent).
  Future<Result<PurchaseResult>> submit(
    StorePurchase purchase, {
    required bool restore,
  });

  /// `POST /v1/purchases/stripe/checkout` (ADR 0110): a Checkout page for
  /// [productId], to open in the browser. Failures carry the cloud's code:
  /// `plan_elsewhere` (409, it renews in the App Store or Google Play),
  /// `conflict` (409, it renews through Stripe already, or Lifetime Plus
  /// is held), `bad_request` (400, not sold through Stripe), 502 (Stripe
  /// isn't set up on this cloud), 404 (a self-hosted helper sells nothing).
  Future<Result<StripeUrl>> stripeCheckout(String productId);

  /// `POST /v1/purchases/stripe/portal`: Stripe's Customer Portal. 404
  /// before the account's first Checkout, and on a self-hosted helper.
  Future<Result<StripeUrl>> stripePortal();
}
