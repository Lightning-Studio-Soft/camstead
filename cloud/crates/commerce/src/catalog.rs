//! What can be bought (`contracts/plans.md` → The catalogue,
//! `contracts/purchases.md` → Products in the stores) and what each gives.
//!
//! Cloud recording (`recording.tier.<cents>`, phase 4b, ADR 0029) is one
//! subscription group of price points ([`Kind::Recording`]); its rows ride
//! the same [`crate::rows::EntRow`] and give nothing here: the account's
//! plans (`camstead-recording`) read the paid tier as their budget.

use camstead_domain::plans::{CloudTier, GB};
use camstead_domain::recording::TIERS_CENTS;

/// What an entitlement row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Plus, monthly or yearly.
    Plus,
    /// Lifetime Plus (regular or Founder).
    Lifetime,
    /// Extra relay, a monthly add-on.
    Extra,
    /// A relay top-up (a consumable: no row, a balance).
    Topup,
    /// Cloud recording, a monthly price point.
    Recording,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Plus => "plus",
            Kind::Lifetime => "lifetime",
            Kind::Extra => "extra",
            Kind::Topup => "topup",
            Kind::Recording => "recording",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "plus" => Kind::Plus,
            "lifetime" => Kind::Lifetime,
            "extra" => Kind::Extra,
            "topup" => Kind::Topup,
            "recording" => Kind::Recording,
            _ => return None,
        })
    }
}

/// `recording.tier.<cents>`, one per price point (`TIERS_CENTS` order).
const RECORDING_IDS: [&str; 28] = [
    "recording.tier.129",
    "recording.tier.149",
    "recording.tier.199",
    "recording.tier.249",
    "recording.tier.299",
    "recording.tier.349",
    "recording.tier.399",
    "recording.tier.449",
    "recording.tier.499",
    "recording.tier.599",
    "recording.tier.699",
    "recording.tier.799",
    "recording.tier.899",
    "recording.tier.999",
    "recording.tier.1199",
    "recording.tier.1499",
    "recording.tier.1999",
    "recording.tier.2499",
    "recording.tier.2999",
    "recording.tier.3499",
    "recording.tier.3999",
    "recording.tier.4499",
    "recording.tier.4999",
    "recording.tier.5999",
    "recording.tier.6999",
    "recording.tier.7999",
    "recording.tier.8999",
    "recording.tier.9999",
];

/// Google Play: subscription `recording`, base plans `tier-<cents>` (base plan
/// ids are lowercase letters, digits and hyphens).
pub const PLAY_RECORDING: &str = "recording";
const RECORDING_BASE_PLANS: [&str; 28] = [
    "tier-129",
    "tier-149",
    "tier-199",
    "tier-249",
    "tier-299",
    "tier-349",
    "tier-399",
    "tier-449",
    "tier-499",
    "tier-599",
    "tier-699",
    "tier-799",
    "tier-899",
    "tier-999",
    "tier-1199",
    "tier-1499",
    "tier-1999",
    "tier-2499",
    "tier-2999",
    "tier-3499",
    "tier-3999",
    "tier-4499",
    "tier-4999",
    "tier-5999",
    "tier-6999",
    "tier-7999",
    "tier-8999",
    "tier-9999",
];

fn tier_index(cents: u32) -> Option<usize> {
    TIERS_CENTS.iter().position(|t| *t == cents)
}

/// Every cloud recording tier.
pub fn recording_tiers() -> impl Iterator<Item = Product> {
    TIERS_CENTS.iter().map(|c| Product::Recording(*c))
}

/// A store product.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Product {
    PlusMonthly,
    PlusYearly,
    Lifetime,
    LifetimeFounder,
    /// Extra relay, GB a month (25, 50 or 100).
    Extra(u32),
    /// 10 GB of relay that never expires.
    Topup10,
    /// Cloud recording at a price point (cents a month, `TIERS_CENTS`).
    Recording(u32),
    /// A cloud bundle (ADR 0118), monthly (`false`) or yearly (`true`). A
    /// higher level of Plus: its rows are [`Kind::Plus`].
    Cloud(CloudTier, bool),
}

pub const PLUS_MONTHLY: &str = "plus.monthly";
pub const PLUS_YEARLY: &str = "plus.yearly";
pub const PLUS_LIFETIME: &str = "plus.lifetime";
pub const PLUS_LIFETIME_FOUNDER: &str = "plus.lifetime.founder";
pub const RELAY_EXTRA_25: &str = "relay.extra.25";
pub const RELAY_EXTRA_50: &str = "relay.extra.50";
pub const RELAY_EXTRA_100: &str = "relay.extra.100";
pub const RELAY_TOPUP_10: &str = "relay.topup.10";

/// The cloud bundles (ADR 0118): `cloud.<tier>.<monthly|yearly>`.
pub const CLOUD_IDS: [(CloudTier, bool, &str); 8] = [
    (CloudTier::Unlimited30, false, "cloud.unlimited.30.monthly"),
    (CloudTier::Unlimited30, true, "cloud.unlimited.30.yearly"),
    (
        CloudTier::Unlimited180,
        false,
        "cloud.unlimited.180.monthly",
    ),
    (CloudTier::Unlimited180, true, "cloud.unlimited.180.yearly"),
    (CloudTier::Ai, false, "cloud.ai.monthly"),
    (CloudTier::Ai, true, "cloud.ai.yearly"),
    (CloudTier::AiMax, false, "cloud.ai.max.monthly"),
    (CloudTier::AiMax, true, "cloud.ai.max.yearly"),
];

/// Google Play: one subscription per bundle, base plans `monthly` and
/// `yearly`.
pub fn play_cloud(tier: CloudTier) -> &'static str {
    match tier {
        CloudTier::Unlimited30 => "cloud.unlimited.30",
        CloudTier::Unlimited180 => "cloud.unlimited.180",
        CloudTier::Ai => "cloud.ai",
        CloudTier::AiMax => "cloud.ai.max",
    }
}

/// Every cloud bundle product.
pub fn cloud_products() -> impl Iterator<Item = Product> {
    CLOUD_IDS.iter().map(|(t, y, _)| Product::Cloud(*t, *y))
}

/// US prices in cents (ADR 0118), for the fake store and the tests; the
/// stores and Stripe hold the real ones.
pub fn cloud_cents(tier: CloudTier, yearly: bool) -> u32 {
    match (tier, yearly) {
        (CloudTier::Unlimited30, false) => 499,
        (CloudTier::Unlimited30, true) => 4999,
        (CloudTier::Unlimited180, false) => 999,
        (CloudTier::Unlimited180, true) => 9999,
        (CloudTier::Ai, false) => 1499,
        (CloudTier::Ai, true) => 14999,
        // Approved (ADR 0123): no store sells it yet.
        (CloudTier::AiMax, false) => 2499,
        (CloudTier::AiMax, true) => 24999,
    }
}

/// The free month: Plus monthly only. The bundles have no free trial
/// (2026-12-04, ADR 0118). One per account: only while
/// it never had Plus, a bundle or Lifetime Plus.
pub const BUNDLE_FREE_MONTH: bool = false;

pub fn has_free_month(product: Product) -> bool {
    match product {
        Product::PlusMonthly => true,
        Product::Cloud(_, false) => BUNDLE_FREE_MONTH,
        _ => false,
    }
}

/// Google Play subscriptions; their base plans are our products.
pub const PLAY_PLUS: &str = "plus";
pub const PLAY_RELAY_EXTRA: &str = "relay.extra";

/// Monthly relay per plan (ADR 0015, ADR 0016).
pub const FREE_MONTHLY_BYTES: u64 = GB;
pub const PLUS_MONTHLY_BYTES: u64 = 20 * GB;
pub const LIFETIME_MONTHLY_BYTES: u64 = 5 * GB;
pub const TOPUP_BYTES: u64 = 10 * GB;

/// What a plan or top-up bought in a store's sandbox (TestFlight, Play's
/// testers, App Review) gives in production at most (`contracts/plans.md`
/// "Sandbox purchases"): enough to try every feature, little to cost.
pub const SANDBOX_RELAY_BYTES: u64 = 2 * GB;
pub const SANDBOX_TOPUP_BYTES: u64 = GB;
pub const SANDBOX_STORAGE_BYTES: u64 = camstead_domain::recording::SANDBOX_STORAGE_BYTES;
pub const SANDBOX_AI_EVENTS_PER_DAY: u32 = 20;

/// The Founder price: the first 1,000 buyers or the first 90 days.
pub const FOUNDER_LIMIT: u32 = 1_000;
pub const FOUNDER_DAYS: i64 = 90;

/// Every product, for listings and tests.
pub const ALL: [Product; 8] = [
    Product::PlusMonthly,
    Product::PlusYearly,
    Product::Lifetime,
    Product::LifetimeFounder,
    Product::Extra(25),
    Product::Extra(50),
    Product::Extra(100),
    Product::Topup10,
];

impl Product {
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            PLUS_MONTHLY => Product::PlusMonthly,
            PLUS_YEARLY => Product::PlusYearly,
            PLUS_LIFETIME => Product::Lifetime,
            PLUS_LIFETIME_FOUNDER => Product::LifetimeFounder,
            RELAY_EXTRA_25 => Product::Extra(25),
            RELAY_EXTRA_50 => Product::Extra(50),
            RELAY_EXTRA_100 => Product::Extra(100),
            RELAY_TOPUP_10 => Product::Topup10,
            other => {
                if let Some((t, y, _)) = CLOUD_IDS.iter().find(|(_, _, id)| *id == other) {
                    return Some(Product::Cloud(*t, *y));
                }
                let cents = camstead_domain::recording::tier_cents(other)?;
                Product::Recording(cents)
            }
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Product::PlusMonthly => PLUS_MONTHLY,
            Product::PlusYearly => PLUS_YEARLY,
            Product::Lifetime => PLUS_LIFETIME,
            Product::LifetimeFounder => PLUS_LIFETIME_FOUNDER,
            Product::Extra(100) => RELAY_EXTRA_100,
            Product::Extra(50) => RELAY_EXTRA_50,
            Product::Extra(_) => RELAY_EXTRA_25,
            Product::Topup10 => RELAY_TOPUP_10,
            // Only tiers are ever made (`from_id`, `recording_tiers`).
            Product::Recording(c) => RECORDING_IDS[tier_index(c).unwrap_or(0)],
            Product::Cloud(t, y) => CLOUD_IDS
                .iter()
                .find(|(ct, cy, _)| *ct == t && *cy == y)
                .map(|(_, _, id)| *id)
                .unwrap_or(PLUS_MONTHLY),
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Product::PlusMonthly | Product::PlusYearly | Product::Cloud(..) => Kind::Plus,
            Product::Lifetime | Product::LifetimeFounder => Kind::Lifetime,
            Product::Extra(_) => Kind::Extra,
            Product::Topup10 => Kind::Topup,
            Product::Recording(_) => Kind::Recording,
        }
    }

    pub fn is_subscription(self) -> bool {
        matches!(self.kind(), Kind::Plus | Kind::Extra | Kind::Recording)
    }

    /// Extra relay a month.
    pub fn extra_bytes(self) -> u64 {
        match self {
            Product::Extra(gb) => u64::from(gb) * GB,
            _ => 0,
        }
    }

    /// The nominal period, for the fake store when no expiry is given.
    pub fn period_secs(self) -> Option<i64> {
        match self {
            Product::PlusYearly | Product::Cloud(_, true) => Some(365 * 86_400),
            Product::PlusMonthly
            | Product::Extra(_)
            | Product::Recording(_)
            | Product::Cloud(_, false) => Some(30 * 86_400),
            _ => None,
        }
    }

    /// Google Play's product id and base plan for this product.
    pub fn play(self) -> (&'static str, Option<&'static str>) {
        match self {
            Product::PlusMonthly => (PLAY_PLUS, Some("monthly")),
            Product::PlusYearly => (PLAY_PLUS, Some("yearly")),
            Product::Extra(100) => (PLAY_RELAY_EXTRA, Some("100gb")),
            Product::Extra(50) => (PLAY_RELAY_EXTRA, Some("50gb")),
            Product::Extra(_) => (PLAY_RELAY_EXTRA, Some("25gb")),
            Product::Cloud(t, y) => (play_cloud(t), Some(if y { "yearly" } else { "monthly" })),
            Product::Recording(c) => (
                PLAY_RECORDING,
                Some(RECORDING_BASE_PLANS[tier_index(c).unwrap_or(0)]),
            ),
            other => (other.id(), None),
        }
    }

    /// Our product for a Play subscription and base plan.
    pub fn from_play(product_id: &str, base_plan: &str) -> Option<Self> {
        Some(match (product_id, base_plan) {
            (PLAY_PLUS, "monthly") => Product::PlusMonthly,
            (PLAY_PLUS, "yearly") => Product::PlusYearly,
            (PLAY_RELAY_EXTRA, "25gb") => Product::Extra(25),
            (PLAY_RELAY_EXTRA, "50gb") => Product::Extra(50),
            (PLAY_RELAY_EXTRA, "100gb") => Product::Extra(100),
            (p, "monthly" | "yearly") if CloudTier::ALL.iter().any(|t| play_cloud(*t) == p) => {
                let t = CloudTier::ALL.into_iter().find(|t| play_cloud(*t) == p)?;
                Product::Cloud(t, base_plan == "yearly")
            }
            (PLAY_RECORDING, base) => {
                let i = RECORDING_BASE_PLANS.iter().position(|b| *b == base)?;
                Product::Recording(TIERS_CENTS[i])
            }
            _ => return None,
        })
    }

    /// The cloud bundle this product is, if any.
    pub fn cloud_tier(self) -> Option<CloudTier> {
        match self {
            Product::Cloud(t, _) => Some(t),
            _ => None,
        }
    }

    /// Rank among Plus-kind products (Plus and Lifetime 0; bundles 1–4).
    pub fn level(self) -> u8 {
        self.cloud_tier().map(CloudTier::level).unwrap_or(0)
    }

    /// A cloud recording tier's cents a month.
    pub fn recording_cents(self) -> Option<u32> {
        match self {
            Product::Recording(c) => Some(c),
            _ => None,
        }
    }
}

/// A plan's relay a month (the free one for anything that isn't a plan).
pub fn plan_monthly_bytes(kind: Kind) -> u64 {
    match kind {
        Kind::Plus => PLUS_MONTHLY_BYTES,
        Kind::Lifetime => LIFETIME_MONTHLY_BYTES,
        Kind::Extra | Kind::Topup | Kind::Recording => FREE_MONTHLY_BYTES,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_product_round_trips_through_its_ids() {
        for p in ALL.into_iter().chain(recording_tiers()) {
            assert_eq!(Product::from_id(p.id()), Some(p), "{p:?}");
            let (play, base) = p.play();
            match base {
                Some(b) => assert_eq!(Product::from_play(play, b), Some(p)),
                None => assert_eq!(play, p.id()),
            }
        }
        assert_eq!(Product::from_id("plus"), None);
        assert_eq!(Product::from_play(PLAY_PLUS, "weekly"), None);
    }

    #[test]
    fn recording_tiers_are_subscriptions_of_their_own_group() {
        assert_eq!(recording_tiers().count(), TIERS_CENTS.len());
        let t = Product::from_id("recording.tier.599").unwrap();
        assert_eq!(t, Product::Recording(599));
        assert_eq!(t.id(), camstead_domain::recording::product_id(599));
        assert_eq!((t.kind(), t.is_subscription()), (Kind::Recording, true));
        assert_eq!(t.play(), (PLAY_RECORDING, Some("tier-599")));
        assert_eq!(t.recording_cents(), Some(599));
        assert_eq!(t.extra_bytes(), 0);
        assert_eq!(
            Product::from_id("recording.tier.600"),
            None,
            "not a price point"
        );
        assert_eq!(Product::from_play(PLAY_RECORDING, "tier-600"), None);
        assert_eq!(plan_monthly_bytes(Kind::Recording), FREE_MONTHLY_BYTES);
        assert_eq!(Kind::parse("recording"), Some(Kind::Recording));
    }

    #[test]
    fn cloud_bundles_are_plus_levels_with_their_own_play_subscriptions() {
        assert_eq!(cloud_products().count(), 8);
        for p in cloud_products() {
            assert_eq!(Product::from_id(p.id()), Some(p), "{p:?}");
            let (play, base) = p.play();
            assert_eq!(Product::from_play(play, base.unwrap()), Some(p));
            assert_eq!(p.kind(), Kind::Plus);
            assert!(p.is_subscription());
            assert_eq!(p.extra_bytes(), 0);
        }
        let u30 = Product::from_id("cloud.unlimited.30.monthly").unwrap();
        assert_eq!(u30, Product::Cloud(CloudTier::Unlimited30, false));
        assert_eq!(u30.play(), ("cloud.unlimited.30", Some("monthly")));
        assert_eq!(u30.period_secs(), Some(30 * 86_400));
        let ai = Product::from_id("cloud.ai.yearly").unwrap();
        assert_eq!((ai.level(), ai.cloud_tier()), (3, Some(CloudTier::Ai)));
        assert_eq!(ai.period_secs(), Some(365 * 86_400));
        let max = Product::from_id("cloud.ai.max.monthly").unwrap();
        assert_eq!(
            (max.level(), max.play()),
            (4, ("cloud.ai.max", Some("monthly")))
        );
        assert_eq!(Product::PlusYearly.level(), 0);
        assert_eq!(Product::from_play("cloud.ai", "weekly"), None);
        assert_eq!(
            Product::from_play(PLAY_PLUS, "monthly"),
            Some(Product::PlusMonthly)
        );
        assert_eq!(cloud_cents(CloudTier::Unlimited180, true), 9999);
        assert!(has_free_month(Product::PlusMonthly));
        assert!(!has_free_month(Product::PlusYearly));
        assert!(!has_free_month(Product::Cloud(CloudTier::Ai, true)));
        assert!(
            !has_free_month(Product::Cloud(CloudTier::Unlimited30, false)),
            "no bundle trial (ADR 0118)"
        );
    }

    #[test]
    fn what_each_gives() {
        assert!(Product::PlusMonthly.is_subscription());
        assert!(Product::Extra(50).is_subscription());
        assert!(!Product::LifetimeFounder.is_subscription());
        assert!(!Product::Topup10.is_subscription());
        assert_eq!(Product::Extra(100).extra_bytes(), 100 * GB);
        assert_eq!(Product::PlusYearly.extra_bytes(), 0);
        assert_eq!(plan_monthly_bytes(Kind::Plus), 20 * GB);
        assert_eq!(plan_monthly_bytes(Kind::Lifetime), 5 * GB);
        assert_eq!(Kind::parse(Kind::Extra.as_str()), Some(Kind::Extra));
    }
}
