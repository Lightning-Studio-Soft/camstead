//! Entitlement rows and the `Entitlements` they add up to
//! (`contracts/plans.md`). One row per store purchase (subscription or
//! Lifetime Plus): rows are only ever moved or updated, and the view is
//! computed when it's read, against the injected clock, so an expiry needs
//! no job.

use camstead_domain::ai::AiLimits;
use camstead_domain::plans::{
    CloudTier, Entitlements, Features, Plan, PlanState, RecordingEntitlement, RelayEntitlement,
    Store,
};

use crate::catalog::{
    FREE_MONTHLY_BYTES, Kind, Product, SANDBOX_AI_EVENTS_PER_DAY, SANDBOX_RELAY_BYTES,
    SANDBOX_STORAGE_BYTES, plan_monthly_bytes,
};

/// Where a purchase came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoreName {
    Apple,
    Google,
    /// Stripe Checkout (ADR 0110): rows keyed by the subscription id
    /// (`sub_…`) or, for one-time products, the payment intent (`pi_…`).
    Stripe,
    /// Granted by us (the App Review account): `store: null` on the wire.
    Promo,
}

impl StoreName {
    pub fn as_str(self) -> &'static str {
        match self {
            StoreName::Apple => "apple",
            StoreName::Google => "google",
            StoreName::Stripe => "stripe",
            StoreName::Promo => "promo",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "apple" => StoreName::Apple,
            "google" => StoreName::Google,
            "stripe" => StoreName::Stripe,
            "promo" => StoreName::Promo,
            _ => return None,
        })
    }

    pub fn wire(self) -> Option<Store> {
        match self {
            StoreName::Apple => Some(Store::Apple),
            StoreName::Google => Some(Store::Google),
            StoreName::Stripe => Some(Store::Stripe),
            StoreName::Promo => None,
        }
    }
}

/// How long billing retry / account hold lasts at most when no
/// notification ends it (Apple retries for 60 days, Play holds up to 30).
pub const HOLD_SECS: i64 = 60 * 86_400;

/// One purchase on an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntRow {
    pub kind: Kind,
    pub product_id: String,
    pub store: StoreName,
    /// Apple's original transaction id, or the SHA-256 of a Play token.
    pub original_id: String,
    pub started_at: i64,
    /// The end of the paid period; `None` for Lifetime Plus.
    pub expires_at: Option<i64>,
    pub renews: bool,
    /// Plus's free month.
    pub trial: bool,
    /// A renewal failed and the store still grants access until then.
    pub grace_until: Option<i64>,
    /// Billing retry / account hold: the plan works like free until then.
    pub hold_until: Option<i64>,
    pub refunded_at: Option<i64>,
    /// Replaced by a later purchase (a Play plan change).
    pub replaced: bool,
    /// When the store signed the data this row was last set from (Apple's
    /// `signedDate`; when Play was read): older data never rolls it back.
    pub source_at: i64,
    pub updated_at: i64,
    /// Bought in a store's sandbox (its last transaction said so).
    pub sandbox: bool,
}

impl EntRow {
    pub fn product(&self) -> Option<Product> {
        Product::from_id(&self.product_id)
    }

    /// The cloud bundle this row sells (ADR 0118), if any.
    pub fn cloud_tier(&self) -> Option<CloudTier> {
        self.product().and_then(Product::cloud_tier)
    }

    /// Rank among plans: a bundle's level, 0 for Plus and Lifetime Plus.
    pub fn level(&self) -> u8 {
        self.product().map(Product::level).unwrap_or(0)
    }

    /// The row's state now (`contracts/purchases.md` → Store notifications).
    pub fn state(&self, now: i64) -> PlanState {
        if self.refunded_at.is_some() {
            return PlanState::Refunded;
        }
        if self.replaced {
            return PlanState::Expired;
        }
        if self.kind == Kind::Lifetime {
            return PlanState::Active;
        }
        if self.grace_until.is_some_and(|g| g > now) {
            return PlanState::Grace;
        }
        if self.expires_at.is_some_and(|e| e > now) {
            return if self.trial {
                PlanState::Trial
            } else {
                PlanState::Active
            };
        }
        if self.hold_until.is_some_and(|h| h > now) {
            return PlanState::Hold;
        }
        PlanState::Expired
    }

    /// Gives what it sells now (`hold`, `expired`, `refunded` don't).
    pub fn paid(&self, now: i64) -> bool {
        matches!(
            self.state(now),
            PlanState::Active | PlanState::Trial | PlanState::Grace
        )
    }

    /// The store keeps trying to renew it.
    pub fn renewing(&self, now: i64) -> bool {
        self.renews
            && self.kind != Kind::Lifetime
            && matches!(
                self.state(now),
                PlanState::Active | PlanState::Trial | PlanState::Grace | PlanState::Hold
            )
    }
}

/// The row the plan comes from: the highest paid bundle (ADR 0118), then a
/// paid Lifetime Plus, then a paid Plus (the latest expiry at each level),
/// then the most recent of the rest (an expired or refunded plan still says
/// so).
fn plan_row(rows: &[EntRow], now: i64) -> Option<&EntRow> {
    let plans = rows
        .iter()
        .filter(|r| matches!(r.kind, Kind::Plus | Kind::Lifetime));
    let paid = plans.clone().filter(|r| r.paid(now)).max_by_key(|r| {
        (
            r.level(),
            r.kind == Kind::Lifetime,
            r.expires_at.unwrap_or(i64::MAX),
            r.updated_at,
        )
    });
    paid.or_else(|| plans.max_by_key(|r| (!r.replaced, r.updated_at, r.source_at)))
}

/// The account's cloud recording subscription (`contracts/recording.md`):
/// the paid tier with the latest expiry, else the most recent tier row (a
/// lapsed one still says so). Its tier is the plans' budget.
pub fn recording_subscription(
    rows: &[EntRow],
    now: i64,
) -> Option<camstead_domain::recording::RecordingSubscription> {
    let tiers = rows.iter().filter(|r| r.kind == Kind::Recording);
    let row = tiers
        .clone()
        .filter(|r| r.paid(now))
        .max_by_key(|r| (r.expires_at.unwrap_or(i64::MAX), r.updated_at))
        .or_else(|| tiers.max_by_key(|r| (!r.replaced, r.updated_at, r.source_at)))?;
    Some(camstead_domain::recording::RecordingSubscription {
        product: row.product_id.clone(),
        state: row.state(now),
        store: row.store.wire(),
        renews: row.renewing(now),
        expires_at: row
            .expires_at
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
        sandbox: row.sandbox,
    })
}

/// The best paid cloud bundle (ADR 0118): Lifetime Plus with a bundle
/// still has it; `None` on hold, expired or refunded.
pub fn cloud_tier(rows: &[EntRow], now: i64) -> Option<CloudTier> {
    rows.iter()
        .filter(|r| r.kind == Kind::Plus && r.paid(now))
        .filter_map(EntRow::cloud_tier)
        .max()
}

/// Whether the account has ever had Plus or Lifetime Plus in any store
/// (expired and refunded rows still count against a free trial).
pub fn has_had_plan(rows: &[EntRow]) -> bool {
    rows.iter()
        .any(|r| matches!(r.kind, Kind::Plus | Kind::Lifetime))
}

/// What the account's rows and top-ups give now.
/// [`entitlements`] in production: what sandbox purchases give is capped
/// (`contracts/plans.md` "Sandbox purchases").
pub fn entitlements_in(rows: &[EntRow], topup_bytes: u64, now: i64, prod: bool) -> Entitlements {
    let mut e = entitlements(rows, topup_bytes, now);
    if !prod {
        return e;
    }
    let paid = |r: &&EntRow| r.paid(now) && r.kind != Kind::Recording;
    if rows.iter().filter(paid).any(|r| r.sandbox) {
        let real = entitlements(
            &rows
                .iter()
                .filter(|r| !r.sandbox)
                .cloned()
                .collect::<Vec<_>>(),
            topup_bytes,
            now,
        );
        let relay = |e: &Entitlements| e.relay.monthly_bytes + e.relay.extra_bytes;
        if relay(&e) > relay(&real).max(SANDBOX_RELAY_BYTES) {
            e.relay.monthly_bytes = relay(&real).max(SANDBOX_RELAY_BYTES);
            e.relay.extra_bytes = 0;
        }
        if e.cloud != real.cloud {
            if let Some(c) = e.cloud.as_mut() {
                c.cap_bytes = c.cap_bytes.min(SANDBOX_STORAGE_BYTES);
            }
            e.features.ai_events_per_day = e
                .features
                .ai_events_per_day
                .min(SANDBOX_AI_EVENTS_PER_DAY.max(real.features.ai_events_per_day));
            // Max costs us no more than Cloud AI does (its spend ceiling
            // follows the questions: `AiLimits::of`).
            e.features.ai_questions_per_day = e.features.ai_questions_per_day.min(
                AiLimits::CLOUD_AI
                    .questions
                    .max(real.features.ai_questions_per_day),
            );
        }
    }
    e
}

pub fn entitlements(rows: &[EntRow], topup_bytes: u64, now: i64) -> Entitlements {
    let paid_plan = |kind: Kind| rows.iter().any(|r| r.kind == kind && r.paid(now));
    let monthly_bytes = [Kind::Plus, Kind::Lifetime]
        .into_iter()
        .filter(|k| paid_plan(*k))
        .map(plan_monthly_bytes)
        .max()
        .unwrap_or(FREE_MONTHLY_BYTES);
    let extra_bytes = rows
        .iter()
        .filter(|r| r.kind == Kind::Extra && r.paid(now))
        .filter_map(|r| r.product().map(Product::extra_bytes))
        .max()
        .unwrap_or(0);
    let relay = RelayEntitlement {
        monthly_bytes,
        extra_bytes,
        topup_bytes,
    };
    let cloud = cloud_tier(rows, now);
    let features = if paid_plan(Kind::Plus) || paid_plan(Kind::Lifetime) {
        Features::paid(cloud)
    } else {
        Features::FREE
    };
    let stripe_customer = rows.iter().any(|r| r.store == StoreName::Stripe);
    let trial_eligible = !has_had_plan(rows);
    match plan_row(rows, now) {
        None => Entitlements {
            stripe_customer,
            trial_eligible,
            relay,
            ..Entitlements::free()
        },
        Some(r) => Entitlements {
            plan: match r.kind {
                Kind::Lifetime => Plan::Lifetime,
                _ => Plan::Plus,
            },
            state: r.state(now),
            store: r.store.wire(),
            renews: r.renewing(now),
            expires_at: match r.kind {
                Kind::Lifetime => None,
                _ => r
                    .expires_at
                    .and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
            },
            product_id: Some(r.product_id.clone()),
            grace_until: (r.state(now) == PlanState::Grace)
                .then_some(r.grace_until)
                .flatten()
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
            stripe_customer,
            trial_eligible,
            relay,
            features,
            recording: RecordingEntitlement::default(),
            cloud: cloud.map(CloudTier::plan),
        },
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use camstead_domain::plans::GB;

    use super::*;

    pub const NOW: i64 = 1_791_590_400; // 2026-10-10T00:00:00Z
    const DAY: i64 = 86_400;

    pub fn row(product: Product, original_id: &str) -> EntRow {
        EntRow {
            kind: product.kind(),
            product_id: product.id().into(),
            store: StoreName::Apple,
            original_id: original_id.into(),
            started_at: NOW - DAY,
            expires_at: product.period_secs().map(|p| NOW - DAY + p),
            renews: product.is_subscription(),
            trial: false,
            grace_until: None,
            hold_until: None,
            refunded_at: None,
            replaced: false,
            source_at: NOW - DAY,
            updated_at: NOW - DAY,
            sandbox: false,
        }
    }

    #[test]
    fn recording_tiers_give_a_budget_not_a_plan() {
        assert_eq!(recording_subscription(&[], NOW), None);
        let tier = row(Product::Recording(349), "rec1");
        let rows = [tier.clone(), row(Product::Extra(25), "x1")];
        // A recording tier isn't Plus: the plan stays free.
        let e = entitlements(&rows, 0, NOW);
        assert_eq!(e.plan, Plan::Free);
        let s = recording_subscription(&rows, NOW).unwrap();
        assert_eq!(
            (s.product.as_str(), s.state, s.renews),
            ("recording.tier.349", PlanState::Active, true)
        );
        assert_eq!(s.budget_cents(), 349);
        // An upgrade on Play replaces the old row: the new tier counts.
        let mut old = tier.clone();
        old.replaced = true;
        let mut up = row(Product::Recording(799), "rec2");
        up.updated_at = NOW;
        assert_eq!(
            recording_subscription(&[old, up], NOW).unwrap().product,
            "recording.tier.799"
        );
        // Lapsed: still named, not paid.
        let mut lapsed = tier;
        lapsed.refunded_at = Some(NOW);
        let s = recording_subscription(&[lapsed], NOW).unwrap();
        assert_eq!(s.state, PlanState::Refunded);
        assert!(!s.is_paid());
    }

    #[test]
    fn nothing_bought_is_free_with_its_topups() {
        let e = entitlements(&[], 0, NOW);
        assert_eq!(e, Entitlements::free());
        let e = entitlements(&[], 30 * GB, NOW);
        assert_eq!(e.relay.topup_bytes, 30 * GB);
        assert_eq!((e.plan, e.state), (Plan::Free, PlanState::Active));
    }

    #[test]
    fn states_follow_the_rows_dates() {
        let mut r = row(Product::PlusMonthly, "o1");
        assert_eq!(r.state(NOW), PlanState::Active);
        r.trial = true;
        assert_eq!(r.state(NOW), PlanState::Trial);
        r.trial = false;
        // The renewal failed: grace first, then hold, then expired.
        r.expires_at = Some(NOW - 10);
        r.grace_until = Some(NOW + 16 * DAY);
        r.hold_until = Some(NOW + 60 * DAY);
        assert_eq!(r.state(NOW), PlanState::Grace);
        assert!(r.paid(NOW) && r.renewing(NOW));
        assert_eq!(r.state(NOW + 17 * DAY), PlanState::Hold);
        assert!(!r.paid(NOW + 17 * DAY) && r.renewing(NOW + 17 * DAY));
        assert_eq!(r.state(NOW + 61 * DAY), PlanState::Expired);
        assert!(!r.renewing(NOW + 61 * DAY));
        r.refunded_at = Some(NOW);
        assert_eq!(r.state(NOW), PlanState::Refunded);
        let mut l = row(Product::Lifetime, "l1");
        assert_eq!((l.state(NOW), l.renewing(NOW)), (PlanState::Active, false));
        l.replaced = true;
        assert_eq!(l.state(NOW), PlanState::Expired);
    }

    #[test]
    fn plus_gives_its_relay_and_features_until_it_ends() {
        let plus = row(Product::PlusYearly, "o1");
        let e = entitlements(std::slice::from_ref(&plus), 0, NOW);
        assert_eq!(
            (e.plan, e.state, e.renews),
            (Plan::Plus, PlanState::Active, true)
        );
        assert_eq!(e.store, Some(Store::Apple));
        assert_eq!(e.relay.monthly_bytes, 20 * GB);
        assert_eq!(e.features, Features::PLUS);
        assert_eq!(
            (e.product_id.as_deref(), e.grace_until),
            (Some("plus.yearly"), None)
        );
        // A failed renewal: grace, with its end.
        let mut failing = plus.clone();
        failing.grace_until = Some(NOW + 3 * DAY);
        let e = entitlements(std::slice::from_ref(&failing), 0, NOW);
        assert_eq!(e.state, PlanState::Grace);
        assert_eq!(e.grace_until.map(|t| t.timestamp()), Some(NOW + 3 * DAY));
        assert_eq!(
            e.expires_at.map(|t| t.timestamp()),
            Some(NOW - DAY + 365 * DAY)
        );
        // A year on: expired, free relay and features, the plan still named.
        let later = NOW + 400 * DAY;
        let e = entitlements(&[plus], 5 * GB, later);
        assert_eq!(
            (e.plan, e.state, e.renews),
            (Plan::Plus, PlanState::Expired, false)
        );
        assert_eq!(e.relay.monthly_bytes, GB);
        assert_eq!(e.relay.topup_bytes, 5 * GB);
        assert_eq!(e.features, Features::FREE);
        assert!(!e.is_paid());
    }

    #[test]
    fn a_bundle_is_plus_and_more_and_wins_over_lifetime() {
        use camstead_domain::plans::CloudTier;
        let u30 = row(Product::Cloud(CloudTier::Unlimited30, false), "b1");
        let e = entitlements(std::slice::from_ref(&u30), 0, NOW);
        assert_eq!(
            (e.plan, e.state, e.product_id.as_deref()),
            (
                Plan::Plus,
                PlanState::Active,
                Some("cloud.unlimited.30.monthly")
            )
        );
        assert_eq!(e.features, Features::PLUS, "Plus's benefits, no AI");
        assert_eq!(e.relay.monthly_bytes, 20 * GB);
        let cloud = e.cloud.unwrap();
        assert_eq!(
            (cloud.tier, cloud.retention_days, cloud.cap_bytes),
            (CloudTier::Unlimited30, 30, 250 * GB)
        );
        assert!(!e.trial_eligible, "a bundle counts as having had Plus");

        // Cloud AI turns on the AI entitlement.
        let ai = row(Product::Cloud(CloudTier::Ai, true), "b2");
        let e = entitlements(std::slice::from_ref(&ai), 0, NOW);
        assert!(e.features.ai && e.allows(camstead_domain::plans::Feature::Ai));
        assert_eq!(e.features.ai_events_per_day, 500);
        assert_eq!(e.cloud.unwrap().retention_days, 180);

        // With Lifetime Plus (and Plus elsewhere), the bundle shows.
        let rows = [
            row(Product::PlusYearly, "p1"),
            row(Product::LifetimeFounder, "l1"),
            u30.clone(),
        ];
        let e = entitlements(&rows, 0, NOW);
        assert_eq!(e.product_id.as_deref(), Some("cloud.unlimited.30.monthly"));
        assert_eq!(e.cloud.unwrap().tier, CloudTier::Unlimited30);

        // The bundle lapses: Lifetime Plus is back, without the cloud.
        let mut lapsed = u30;
        lapsed.expires_at = Some(NOW - 1);
        let e = entitlements(&[rows[1].clone(), lapsed.clone()], 0, NOW);
        assert_eq!(
            (e.plan, e.cloud, e.features.ai),
            (Plan::Lifetime, None, false)
        );
        // Alone, a lapsed bundle says so and gives nothing.
        let e = entitlements(&[lapsed], 0, NOW);
        assert_eq!(
            (e.plan, e.state, e.cloud),
            (Plan::Plus, PlanState::Expired, None)
        );
        assert!(!e.allows(camstead_domain::plans::Feature::HubBackup));
    }

    #[test]
    fn cloud_ai_max_wins_over_cloud_ai_and_raises_the_days_limits() {
        use camstead_domain::plans::CloudTier;
        let ai = row(Product::Cloud(CloudTier::Ai, false), "b1");
        let max = row(Product::Cloud(CloudTier::AiMax, false), "b2");
        for rows in [[ai.clone(), max.clone()], [max.clone(), ai.clone()]] {
            let e = entitlements(&rows, 0, NOW);
            assert_eq!(e.cloud.map(|c| c.tier), Some(CloudTier::AiMax));
            assert_eq!(e.product_id.as_deref(), Some("cloud.ai.max.monthly"));
            assert_eq!(AiLimits::of(&e), Some(AiLimits::MAX));
        }
        // Lapsed: back to Cloud AI's.
        let mut lapsed = max;
        lapsed.expires_at = Some(NOW - 1);
        let e = entitlements(&[ai, lapsed], 0, NOW);
        assert_eq!(AiLimits::of(&e), Some(AiLimits::CLOUD_AI));
    }

    #[test]
    fn a_sandbox_max_costs_no_more_than_a_sandbox_cloud_ai() {
        use camstead_domain::plans::CloudTier;
        let mut max = row(Product::Cloud(CloudTier::AiMax, false), "b1");
        max.sandbox = true;
        let e = entitlements_in(&[max.clone()], 0, NOW, true);
        let limits = AiLimits::of(&e).unwrap();
        assert_eq!(limits.descriptions, SANDBOX_AI_EVENTS_PER_DAY);
        assert_eq!(limits.questions, AiLimits::CLOUD_AI.questions);
        assert_eq!(limits.spend_nano_usd, AiLimits::CLOUD_AI.spend_nano_usd);
        // Beside a real Cloud AI it takes nothing away.
        let ai = row(Product::Cloud(CloudTier::Ai, false), "b2");
        let e = entitlements_in(&[max.clone(), ai], 0, NOW, true);
        assert_eq!(AiLimits::of(&e), Some(AiLimits::CLOUD_AI));
        // Outside production a test purchase is the whole plan.
        let e = entitlements_in(&[max], 0, NOW, false);
        assert_eq!(AiLimits::of(&e), Some(AiLimits::MAX));
    }

    #[test]
    fn lifetime_wins_but_keeps_the_bigger_relay() {
        let rows = [
            row(Product::PlusMonthly, "o1"),
            row(Product::LifetimeFounder, "l1"),
        ];
        let e = entitlements(&rows, 0, NOW);
        assert_eq!(
            (e.plan, e.expires_at, e.renews),
            (Plan::Lifetime, None, false)
        );
        assert_eq!(e.relay.monthly_bytes, 20 * GB);
        // Lifetime alone: 5 GB.
        let e = entitlements(&rows[1..], 0, NOW);
        assert_eq!(e.relay.monthly_bytes, 5 * GB);
        // A refunded Lifetime Plus with a live Plus: Plus.
        let mut refunded = rows[1].clone();
        refunded.refunded_at = Some(NOW);
        let e = entitlements(&[rows[0].clone(), refunded.clone()], 0, NOW);
        assert_eq!((e.plan, e.state), (Plan::Plus, PlanState::Active));
        // Refunded alone: says so, and gives the free entitlements.
        refunded.updated_at = NOW;
        let e = entitlements(&[refunded], 0, NOW);
        assert_eq!((e.plan, e.state), (Plan::Lifetime, PlanState::Refunded));
        assert_eq!((e.relay.monthly_bytes, e.features), (GB, Features::FREE));
    }

    #[test]
    fn extra_relay_adds_to_any_plan_while_paid() {
        let mut extra = row(Product::Extra(50), "x1");
        let e = entitlements(std::slice::from_ref(&extra), 0, NOW);
        assert_eq!(
            (e.plan, e.relay.monthly_bytes, e.relay.extra_bytes),
            (Plan::Free, GB, 50 * GB)
        );
        assert_eq!(e.features, Features::FREE, "Extra relay isn't Plus");
        extra.expires_at = Some(NOW - 1);
        let e = entitlements(&[extra], 0, NOW);
        assert_eq!(e.relay.extra_bytes, 0);
    }

    /// One account with Plus from the App Store and from Stripe (bought on
    /// a phone, then on the desktop): the plan shows the row that runs
    /// longest, and its store.
    #[test]
    fn apple_and_stripe_on_one_account_show_the_latest_expiry() {
        let apple = row(Product::PlusMonthly, "o1");
        let mut stripe = row(Product::PlusYearly, "sub_1");
        stripe.store = StoreName::Stripe;
        let rows = [apple.clone(), stripe.clone()];
        let e = entitlements(&rows, 0, NOW);
        assert_eq!(
            (e.store, e.product_id.as_deref()),
            (Some(Store::Stripe), Some("plus.yearly"))
        );
        // Once the yearly one lapses (refunded) the Apple one shows.
        let mut refunded = stripe.clone();
        refunded.refunded_at = Some(NOW);
        let e = entitlements(&[apple.clone(), refunded], 0, NOW);
        assert_eq!(
            (e.store, e.state, e.product_id.as_deref()),
            (Some(Store::Apple), PlanState::Active, Some("plus.monthly"))
        );
        // A later Apple expiry wins over Stripe's.
        let mut long_apple = apple;
        long_apple.expires_at = Some(NOW + 400 * DAY);
        let e = entitlements(&[long_apple, stripe], 0, NOW);
        assert_eq!(e.store, Some(Store::Apple));
        assert_eq!(StoreName::parse("stripe"), Some(StoreName::Stripe));
        assert_eq!(StoreName::Stripe.as_str(), "stripe");
    }

    #[test]
    fn a_promo_has_no_store() {
        let mut p = row(Product::PlusMonthly, "app_review");
        p.store = StoreName::Promo;
        p.renews = false;
        let e = entitlements(&[p], 0, NOW);
        assert_eq!((e.plan, e.store, e.renews), (Plan::Plus, None, false));
    }
}
