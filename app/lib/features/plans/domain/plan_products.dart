import 'package:camstead/features/plans/domain/entitlements.dart';

/// What the stores sell (`contracts/plans.md` → The catalogue,
/// `contracts/purchases.md` → Products in the stores). Our ids are the App
/// Store's; Google Play sells subscriptions as base plans of one product.
abstract final class PlanProducts {
  static const plusMonthly = 'plus.monthly';
  static const plusYearly = 'plus.yearly';
  static const lifetime = 'plus.lifetime';
  static const lifetimeFounder = 'plus.lifetime.founder';
  static const extra25 = 'relay.extra.25';
  static const extra50 = 'relay.extra.50';
  static const extra100 = 'relay.extra.100';
  static const topup10 = 'relay.topup.10';

  // The cloud bundles (ADR 0118): each includes Plus; no free month.
  static const unlimited30Monthly = 'cloud.unlimited.30.monthly';
  static const unlimited30Yearly = 'cloud.unlimited.30.yearly';
  static const unlimited180Monthly = 'cloud.unlimited.180.monthly';
  static const unlimited180Yearly = 'cloud.unlimited.180.yearly';
  static const aiMonthly = 'cloud.ai.monthly';
  static const aiYearly = 'cloud.ai.yearly';

  // Cloud AI Max (ADR 0123): approved by the owner, not on sale yet. The app
  // asks each store for it and shows it only where the store has it
  // (`PlansState.sellsAiMax`).
  static const aiMaxMonthly = 'cloud.ai.max.monthly';
  static const aiMaxYearly = 'cloud.ai.max.yearly';

  static const List<String> extras = [extra25, extra50, extra100];

  /// Every bundle product, cheapest first.
  static const List<String> bundles = [
    unlimited30Monthly,
    unlimited30Yearly,
    unlimited180Monthly,
    unlimited180Yearly,
    aiMonthly,
    aiYearly,
    aiMaxMonthly,
    aiMaxYearly,
  ];

  /// A bundle's product, monthly or yearly.
  static String bundle(CloudTier tier, {required bool yearly}) =>
      switch ((tier, yearly)) {
        (CloudTier.unlimited30, false) => unlimited30Monthly,
        (CloudTier.unlimited30, true) => unlimited30Yearly,
        (CloudTier.unlimited180, false) => unlimited180Monthly,
        (CloudTier.unlimited180, true) => unlimited180Yearly,
        (CloudTier.ai, false) => aiMonthly,
        (CloudTier.ai, true) => aiYearly,
        (CloudTier.aiMax, false) => aiMaxMonthly,
        (CloudTier.aiMax, true) => aiMaxYearly,
      };

  /// The bundle a product id sells, if it's one.
  static CloudTier? tierOf(String? id) => switch (id) {
    unlimited30Monthly || unlimited30Yearly => CloudTier.unlimited30,
    unlimited180Monthly || unlimited180Yearly => CloudTier.unlimited180,
    aiMonthly || aiYearly => CloudTier.ai,
    aiMaxMonthly || aiMaxYearly => CloudTier.aiMax,
    _ => null,
  };

  /// Rank in the Plus family (ADR 0118): Plus 0, Unlimited 30 1,
  /// Unlimited 180 2, Cloud AI 3, Cloud AI Max 4. Monthly and yearly share a level.
  static int level(String? id) => switch (tierOf(id)) {
    CloudTier.unlimited30 => 1,
    CloudTier.unlimited180 => 2,
    CloudTier.ai => 3,
    CloudTier.aiMax => 4,
    null => 0,
  };

  /// Plus and relay (cloud recording tiers, `recording.tier.<cents>`, are
  /// priced by the plan builder and bought one at a time).
  static const Set<String> all = {
    plusMonthly,
    plusYearly,
    lifetime,
    lifetimeFounder,
    extra25,
    extra50,
    extra100,
    topup10,
    ...bundles,
  };

  /// One GB as the relay counts it.
  static const gb = 1000000000;

  /// Relay a top-up adds (never expires).
  static const int topupBytes = 10 * gb;

  /// Auto-renewing subscriptions (the rest are one-time).
  static bool isSubscription(String id) =>
      id == plusMonthly ||
      id == plusYearly ||
      tierOf(id) != null ||
      id.startsWith('relay.extra.') ||
      id.startsWith('recording.tier.');

  /// Bought again and again (top-ups): consumed once the cloud credited it.
  static bool isConsumable(String id) => id.startsWith('relay.topup.');

  /// Extra relay a month for an Extra relay product, else 0.
  static int extraBytes(String id) => switch (id) {
    extra25 => 25 * gb,
    extra50 => 50 * gb,
    extra100 => 100 * gb,
    _ => 0,
  };

  /// The Extra relay product that adds [bytes] a month, if any.
  static String? extraFor(int bytes) =>
      extras.where((id) => extraBytes(id) == bytes).firstOrNull;

  /// Products that replace each other in a store's subscription group
  /// (Plus monthly and yearly and the cloud bundles; the Extra relay sizes).
  static String? group(String id) => switch (id) {
    plusMonthly || plusYearly => 'plus',
    _ when tierOf(id) != null => 'plus',
    _ when id.startsWith('relay.extra.') => 'relay.extra',
    _ when id.startsWith('recording.tier.') => 'recording',
    _ => null,
  };
}

/// What Stripe sells (ADR 0110, `contracts/purchases.md` → Products in
/// Stripe), at the US prices in cents: the cloud doesn't send prices, and
/// Checkout shows the price with its tax before anything is paid.
/// `test/features/plans/stripe_catalogue_test.dart` keeps it equal to the
/// contract. Cloud recording tiers aren't sold through Stripe yet.
///
/// These are also what the app shows when the cloud can't say its prices, so
/// Cloud AI Max joins them once Stripe has it (ADR 0123): until then it would
/// be offered offline and refused at Checkout.
abstract final class StripeCatalogue {
  static const currency = 'USD';

  static const Map<String, int> usCents = {
    PlanProducts.plusMonthly: 249,
    PlanProducts.plusYearly: 1999,
    PlanProducts.lifetime: 7999,
    PlanProducts.lifetimeFounder: 5999,
    PlanProducts.extra25: 249,
    PlanProducts.extra50: 499,
    PlanProducts.extra100: 999,
    PlanProducts.topup10: 99,
    PlanProducts.unlimited30Monthly: 499,
    PlanProducts.unlimited30Yearly: 4999,
    PlanProducts.unlimited180Monthly: 999,
    PlanProducts.unlimited180Yearly: 9999,
    PlanProducts.aiMonthly: 1499,
    PlanProducts.aiYearly: 14999,
  };

  /// [id] can be bought through Stripe once it has a price, from the cloud or
  /// here: the whole catalogue, without the recording tiers.
  static bool sells(String id) => PlanProducts.all.contains(id);
}

/// Where an id of ours lives on Google Play: a one-time product, or a base
/// plan (and the offer with the free month) of a subscription.
class PlayProduct {
  const PlayProduct(this.productId, {this.basePlanId, this.offerId});

  final String productId;
  final String? basePlanId;

  /// The offer to prefer when the account can still get it.
  final String? offerId;

  bool get isSubscription => basePlanId != null;

  static const _plus = 'plus';
  static const _extra = 'relay.extra';

  /// Our id on Play.
  static PlayProduct of(String id) => switch (id) {
    PlanProducts.plusMonthly => const PlayProduct(
      _plus,
      basePlanId: 'monthly',
      offerId: 'free-month',
    ),
    PlanProducts.plusYearly => const PlayProduct(_plus, basePlanId: 'yearly'),
    PlanProducts.extra25 => const PlayProduct(_extra, basePlanId: '25gb'),
    PlanProducts.extra50 => const PlayProduct(_extra, basePlanId: '50gb'),
    PlanProducts.extra100 => const PlayProduct(_extra, basePlanId: '100gb'),
    // The bundles: a subscription each, base plans monthly and yearly.
    _ when PlanProducts.tierOf(id) != null => PlayProduct(
      id.substring(0, id.lastIndexOf('.')),
      basePlanId: id.substring(id.lastIndexOf('.') + 1),
    ),
    // Recording tiers (phase 4b): one subscription, a base plan per price.
    _ when id.startsWith('recording.tier.') => PlayProduct(
      'recording',
      basePlanId: 'tier-${id.substring('recording.tier.'.length)}',
    ),
    _ => PlayProduct(id),
  };

  /// Our id for a Play product (and base plan); null for one we don't sell.
  static String? ourId(String productId, [String? basePlanId]) {
    if (basePlanId == null) {
      return PlanProducts.all.contains(productId) &&
              !PlanProducts.isSubscription(productId)
          ? productId
          : null;
    }
    if (productId == 'recording' && basePlanId.startsWith('tier-')) {
      return 'recording.tier.${basePlanId.substring(5)}';
    }
    for (final id in PlanProducts.all) {
      final p = of(id);
      if (p.productId == productId && p.basePlanId == basePlanId) return id;
    }
    return null;
  }

  /// A Play subscription's id when only the product is known (a restored
  /// purchase doesn't say its base plan): the cloud reads the real plan
  /// from the Play Developer API.
  static String? familyId(String productId) => switch (productId) {
    _plus => PlanProducts.plusMonthly,
    _extra => PlanProducts.extra25,
    // Any tier of the family will do: the cloud reads the base plan.
    'recording' => 'recording.tier.129',
    'cloud.unlimited.30' ||
    'cloud.unlimited.180' ||
    'cloud.ai' ||
    'cloud.ai.max' => '$productId.monthly',
    _ => PlanProducts.all.contains(productId) ? productId : null,
  };
}
