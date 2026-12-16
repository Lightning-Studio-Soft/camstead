//! What an account's plan gives it (`contracts/plans.md`, ADR 0016):
//! `GET /v1/me/entitlements`. The cloud decides every number here.

use serde::{Deserialize, Serialize};

use crate::Timestamp;
use crate::ai::AiLimits;

/// One GB as the relay counts it (decimal, as Cloudflare bills).
pub const GB: u64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Free,
    Plus,
    /// Lifetime Plus.
    Lifetime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanState {
    Active,
    /// Plus's free month.
    Trial,
    /// A renewal failed; the store retries and the plan still works.
    Grace,
    /// The store stopped retrying; the plan works like free until paid.
    Hold,
    Expired,
    Refunded,
}

/// Where the plan was bought. Apps older than ADR 0110 read an unknown
/// store (`stripe`) as `null` and still show the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Store {
    Apple,
    Google,
    /// Stripe Checkout, from the desktop app or the website (ADR 0110).
    Stripe,
}

/// Relay bytes (ADR 0015, ADR 0016).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayEntitlement {
    /// The plan's monthly relay, reset each calendar month (UTC).
    pub monthly_bytes: u64,
    /// Extra relay added each month.
    pub extra_bytes: u64,
    /// Top-ups left: never expire, used after the month's allowance.
    pub topup_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Features {
    pub hub_backup: bool,
    pub settings_sync: bool,
    pub alert_history_days: u32,
    pub higher_alert_limits: bool,
    /// Cloud AI (ADR 0118): what the AI features need. Left out when
    /// `false`; older payloads read as `false`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ai: bool,
    /// Events a day the cloud may describe with AI (0 without `ai`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub ai_events_per_day: u32,
    /// "Ask" questions a day (0 without `ai`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub ai_questions_per_day: u32,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

impl Features {
    pub const FREE: Features = Features {
        hub_backup: false,
        settings_sync: false,
        // Free keeps the last day of alerts (ADR 0016, amendment 2026-12-04).
        alert_history_days: 1,
        higher_alert_limits: false,
        ai: false,
        ai_events_per_day: 0,
        ai_questions_per_day: 0,
    };
    /// Plus and Lifetime Plus (and every cloud bundle, which includes Plus).
    pub const PLUS: Features = Features {
        hub_backup: true,
        settings_sync: true,
        alert_history_days: 30,
        higher_alert_limits: true,
        ai: false,
        ai_events_per_day: 0,
        ai_questions_per_day: 0,
    };

    /// What a paid plan gives: Plus's features, with AI on Cloud AI.
    pub fn paid(tier: Option<CloudTier>) -> Features {
        match tier.and_then(CloudTier::ai_limits) {
            Some(l) => Features {
                ai: true,
                ai_events_per_day: l.descriptions,
                ai_questions_per_day: l.questions,
                ..Features::PLUS
            },
            None => Features::PLUS,
        }
    }
}

/// A paid feature a route can require ([`Entitlements::allows`]): the
/// gating API other crates use (additive; new features get a variant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    HubBackup,
    SettingsSync,
    AlertHistory,
    HigherAlertLimits,
    /// Cloud AI (descriptions, the daily summary, chat).
    Ai,
}

/// The cloud bundles (ADR 0118): event recording on every camera of the
/// account's homes, with Plus's benefits. Higher tiers include lower ones.
///
/// Cloud AI Max is `ai` on the wire, with `max: true` beside it
/// ([`CloudPlan`]): apps up to 1.0.6 read a tier they don't know as no
/// bundle at all. Written alone (what a recording document keeps), it reads
/// back as `ai`, whose recording is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "WireTier", from = "WireTier")]
pub enum CloudTier {
    /// Cloud Unlimited 30: event clips kept 30 days.
    Unlimited30,
    /// Cloud Unlimited 180: main stream 30 days, sub stream 180 days.
    Unlimited180,
    /// Cloud AI: Unlimited 180 and AI.
    Ai,
    /// Cloud AI Max (ADR 0123, not on sale yet): Cloud AI with higher daily limits.
    AiMax,
}

/// A tier's name on the wire.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum WireTier {
    Unlimited30,
    Unlimited180,
    Ai,
}

impl From<CloudTier> for WireTier {
    fn from(t: CloudTier) -> Self {
        match t {
            CloudTier::Unlimited30 => WireTier::Unlimited30,
            CloudTier::Unlimited180 => WireTier::Unlimited180,
            CloudTier::Ai | CloudTier::AiMax => WireTier::Ai,
        }
    }
}

impl From<WireTier> for CloudTier {
    fn from(t: WireTier) -> Self {
        match t {
            WireTier::Unlimited30 => CloudTier::Unlimited30,
            WireTier::Unlimited180 => CloudTier::Unlimited180,
            WireTier::Ai => CloudTier::Ai,
        }
    }
}

impl CloudTier {
    pub const ALL: [CloudTier; 4] = [
        CloudTier::Unlimited30,
        CloudTier::Unlimited180,
        CloudTier::Ai,
        CloudTier::AiMax,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CloudTier::Unlimited30 => "unlimited30",
            CloudTier::Unlimited180 => "unlimited180",
            CloudTier::Ai => "ai",
            CloudTier::AiMax => "aimax",
        }
    }

    /// Rank in the store's group: higher is an upgrade (Plus is 0).
    pub fn level(self) -> u8 {
        match self {
            CloudTier::Unlimited30 => 1,
            CloudTier::Unlimited180 => 2,
            CloudTier::Ai => 3,
            CloudTier::AiMax => 4,
        }
    }

    /// The tier as a stored or sent document names it, where Cloud AI Max
    /// is Cloud AI ([`CloudPlan`] carries its `max`).
    pub fn named(self) -> Self {
        WireTier::from(self).into()
    }

    /// How long the oldest clips are kept (the sub stream on 180 and AI).
    pub fn retention_days(self) -> u32 {
        match self {
            CloudTier::Unlimited30 => 30,
            CloudTier::Unlimited180 | CloudTier::Ai | CloudTier::AiMax => 180,
        }
    }

    /// How long main-stream clips are kept.
    pub fn main_retention_days(self) -> u32 {
        30
    }

    /// The fair-use storage cap.
    pub fn cap_bytes(self) -> u64 {
        match self {
            CloudTier::Unlimited30 => 250 * GB,
            CloudTier::Unlimited180 | CloudTier::Ai | CloudTier::AiMax => 600 * GB,
        }
    }

    /// What its Cloud AI may use a day; `None` on the tiers without AI.
    pub fn ai_limits(self) -> Option<AiLimits> {
        match self {
            CloudTier::Unlimited30 | CloudTier::Unlimited180 => None,
            CloudTier::Ai => Some(AiLimits::CLOUD_AI),
            CloudTier::AiMax => Some(AiLimits::MAX),
        }
    }

    /// `cloud` in the entitlements.
    pub fn plan(self) -> CloudPlan {
        CloudPlan {
            tier: self,
            retention_days: self.retention_days(),
            main_retention_days: self.main_retention_days(),
            cap_bytes: self.cap_bytes(),
        }
    }
}

/// `cloud` in the entitlements: the paid bundle's terms (ADR 0118). The
/// storage it uses is `recording.storage`. Cloud AI Max goes out as `tier`
/// `ai` with `max: true`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "CloudPlanWire", from = "CloudPlanWire")]
pub struct CloudPlan {
    pub tier: CloudTier,
    pub retention_days: u32,
    pub main_retention_days: u32,
    pub cap_bytes: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CloudPlanWire {
    tier: CloudTier,
    #[serde(default, skip_serializing_if = "is_false")]
    max: bool,
    retention_days: u32,
    main_retention_days: u32,
    cap_bytes: u64,
}

impl From<CloudPlan> for CloudPlanWire {
    fn from(p: CloudPlan) -> Self {
        Self {
            tier: p.tier,
            max: p.tier == CloudTier::AiMax,
            retention_days: p.retention_days,
            main_retention_days: p.main_retention_days,
            cap_bytes: p.cap_bytes,
        }
    }
}

impl From<CloudPlanWire> for CloudPlan {
    fn from(w: CloudPlanWire) -> Self {
        Self {
            tier: match w.tier {
                CloudTier::Ai if w.max => CloudTier::AiMax,
                t => t,
            },
            retention_days: w.retention_days,
            main_retention_days: w.main_retention_days,
            cap_bytes: w.cap_bytes,
        }
    }
}

/// `GET /v1/homes/plan` (hub-signed, `contracts/plans.md` "The hub's
/// view"): what the hub's owner may use, so the hub can turn the cloud AI
/// features on or off. The hub's own local AI never needs it (rule 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubPlan {
    pub plan: Plan,
    pub state: PlanState,
    /// [`Feature::Ai`] now: Cloud AI, paid (active, trial or grace).
    pub ai: bool,
    /// Events a day the cloud describes (0 without `ai`).
    pub ai_events_per_day: u32,
    /// The paid bundle's terms; `None` without one or when it isn't paid.
    pub cloud: Option<CloudPlan>,
}

impl HubPlan {
    pub fn of(e: &Entitlements) -> Self {
        let ai = e.allows(Feature::Ai);
        Self {
            plan: e.plan,
            state: e.state,
            ai,
            ai_events_per_day: if ai { e.features.ai_events_per_day } else { 0 },
            cloud: e.paid_cloud(),
        }
    }
}

/// Cloud recording plans (phase 4b, `contracts/recording.md`): one per
/// camera, the total and the recording subscription.
pub use crate::recording::RecordingEntitlement;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "EntitlementsWire")]
pub struct Entitlements {
    pub plan: Plan,
    pub state: PlanState,
    pub store: Option<Store>,
    pub renews: bool,
    #[serde(with = "crate::relay::millis::option")]
    pub expires_at: Option<Timestamp>,
    /// The plan's product (`plus.monthly`, `plus.yearly`, `plus.lifetime`,
    /// `plus.lifetime.founder`); `None` for free.
    pub product_id: Option<String>,
    /// While `grace`: when the store stops retrying.
    #[serde(with = "crate::relay::millis::option")]
    pub grace_until: Option<Timestamp>,
    /// The account has a Stripe customer or purchase (the Customer Portal
    /// opens for it).
    pub stripe_customer: bool,
    /// Plus monthly's free month is still available to this account (never
    /// had Plus or Lifetime Plus in any store).
    pub trial_eligible: bool,
    pub relay: RelayEntitlement,
    pub features: Features,
    pub recording: RecordingEntitlement,
    /// The paid cloud bundle (ADR 0118), `None` without one. Left out when
    /// `None`; older payloads read as `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud: Option<CloudPlan>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntitlementsWire {
    plan: Plan,
    state: PlanState,
    store: Option<Store>,
    renews: bool,
    #[serde(with = "crate::relay::millis::option")]
    expires_at: Option<Timestamp>,
    #[serde(default)]
    product_id: Option<String>,
    #[serde(default, with = "crate::relay::millis::option")]
    grace_until: Option<Timestamp>,
    #[serde(default)]
    stripe_customer: Option<bool>,
    #[serde(default)]
    trial_eligible: Option<bool>,
    relay: RelayEntitlement,
    features: Features,
    #[serde(default)]
    recording: RecordingEntitlement,
    #[serde(default)]
    cloud: Option<CloudPlan>,
}

impl From<EntitlementsWire> for Entitlements {
    fn from(w: EntitlementsWire) -> Self {
        Self {
            plan: w.plan,
            state: w.state,
            store: w.store,
            renews: w.renews,
            expires_at: w.expires_at,
            product_id: w.product_id,
            grace_until: w.grace_until,
            stripe_customer: w.stripe_customer.unwrap_or(w.store == Some(Store::Stripe)),
            trial_eligible: w.trial_eligible.unwrap_or(w.plan == Plan::Free),
            relay: w.relay,
            features: w.features,
            recording: w.recording,
            cloud: w.cloud,
        }
    }
}

impl Entitlements {
    /// An account with nothing bought, and every account on a self-hosted
    /// helper.
    pub fn free() -> Self {
        Entitlements {
            plan: Plan::Free,
            state: PlanState::Active,
            store: None,
            renews: false,
            expires_at: None,
            product_id: None,
            grace_until: None,
            stripe_customer: false,
            trial_eligible: true,
            relay: RelayEntitlement {
                monthly_bytes: GB,
                extra_bytes: 0,
                topup_bytes: 0,
            },
            features: Features::FREE,
            recording: RecordingEntitlement::default(),
            cloud: None,
        }
    }

    /// Whether the paid features apply now: a paid plan in a state where it
    /// still works (`hold`, `expired` and `refunded` work like free).
    pub fn is_paid(&self) -> bool {
        self.plan != Plan::Free
            && matches!(
                self.state,
                PlanState::Active | PlanState::Trial | PlanState::Grace
            )
    }

    /// The gating API (ADR 0118): whether the account may use `feature`
    /// now. A plan on `hold`, `expired` or `refunded` allows nothing paid.
    pub fn allows(&self, feature: Feature) -> bool {
        if !self.is_paid() {
            return false;
        }
        let f = &self.features;
        match feature {
            Feature::HubBackup => f.hub_backup,
            Feature::SettingsSync => f.settings_sync,
            Feature::AlertHistory => f.alert_history_days > 0,
            Feature::HigherAlertLimits => f.higher_alert_limits,
            Feature::Ai => f.ai,
        }
    }

    /// The paid bundle while it's paid (`None` on hold, expired, refunded).
    pub fn paid_cloud(&self) -> Option<CloudPlan> {
        self.cloud.filter(|_| self.is_paid())
    }
}

// ---- purchases (contracts/purchases.md) ------------------------------------

/// `POST /v1/purchases/apple`: a StoreKit 2 signed transaction, or a
/// transaction id the cloud looks up with the App Store Server API.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplePurchase {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_transaction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    /// "Restore purchases": move the purchase to this account.
    #[serde(default)]
    pub restore: bool,
}

/// `POST /v1/purchases/google`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePurchase {
    /// Our product id (`plus.yearly`), not Play's base plan.
    pub product_id: String,
    pub purchase_token: String,
    #[serde(default)]
    pub restore: bool,
}

/// `POST /v1/purchases/stripe/checkout` (ADR 0110): the product to buy
/// through Stripe Checkout. A Lifetime Plus id buys whichever Lifetime
/// Plus `GET /v1/plans/offer` sells now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripeCheckoutRequest {
    pub product_id: String,
}

/// What `POST /v1/purchases/stripe/checkout` and `…/stripe/portal`
/// answer: a page hosted by Stripe for the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripeUrl {
    pub url: String,
}

/// `GET /v1/plans/stripe/prices`: the active prices in Stripe (minor units
/// of `currency`, keyed by our product id).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StripePrices {
    pub currency: String,
    pub prices: std::collections::BTreeMap<String, i64>,
}

/// What both purchase routes answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseResult {
    pub product_id: String,
    pub entitlements: Entitlements,
}

/// `GET /v1/plans/offer`: which Lifetime Plus is on sale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanOffer {
    pub lifetime_product_id: String,
    pub founder: Option<FounderOffer>,
}

/// The Founder price while it lasts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FounderOffer {
    /// Founder purchases left.
    pub left: u32,
    /// When the 90 days end; `None` until the window starts.
    #[serde(with = "crate::relay::millis::option")]
    pub ends_at: Option<Timestamp>,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    use super::*;

    fn round_trip<T: Serialize + DeserializeOwned>(raw: &str) -> T {
        let parsed: T = serde_json::from_str(raw).unwrap();
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            serde_json::from_str::<Value>(raw).unwrap(),
            "round trip of {raw}"
        );
        parsed
    }

    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!("../../../../contracts/fixtures/plans/", $name))
        };
    }

    #[test]
    fn cloud_ai_caps_described_events_at_the_cloud_ai_cap() {
        // Owner, 2026-12-05: 500 described events a day plus a $0.30 daily
        // spend ceiling (ADR 0116 §8); the plan says the same number.
        let ai = Features::paid(Some(CloudTier::Ai));
        assert_eq!((ai.ai, ai.ai_events_per_day), (true, 500));
        assert_eq!(AiLimits::CLOUD_AI.descriptions, 500);
        assert_eq!(AiLimits::CLOUD_AI.spend_nano_usd, 300_000_000);
        // Cloud AI Max (ADR 0123): the same bundle with more AI a day.
        let max = Features::paid(Some(CloudTier::AiMax));
        assert_eq!(
            (max.ai_events_per_day, max.ai_questions_per_day),
            (2_000, 200)
        );
        assert_eq!(AiLimits::MAX.spend_nano_usd, 500_000_000);
        let u180 = Features::paid(Some(CloudTier::Unlimited180));
        assert_eq!((u180.ai, u180.ai_events_per_day), (false, 0));
    }

    #[test]
    fn free_round_trips_and_matches_free() {
        let e: Entitlements = round_trip(fixture!("entitlements_free.json"));
        assert_eq!(e, Entitlements::free());
        assert!(!e.is_paid());
    }

    #[test]
    fn plus_round_trips() {
        let e: Entitlements = round_trip(fixture!("entitlements_plus.json"));
        assert_eq!(e.plan, Plan::Plus);
        assert_eq!(e.store, Some(Store::Apple));
        assert_eq!(e.relay.monthly_bytes, 20 * GB);
        assert_eq!(e.relay.topup_bytes, 10 * GB);
        assert_eq!(e.features, Features::PLUS);
        assert!(e.is_paid());
    }

    #[test]
    fn purchase_requests_round_trip() {
        let a: ApplePurchase = round_trip(fixture!("purchase_apple_request.json"));
        assert!(a.signed_transaction.is_some() && a.transaction_id.is_none() && !a.restore);
        let r: ApplePurchase = round_trip(fixture!("purchase_apple_restore_request.json"));
        assert_eq!(r.transaction_id.as_deref(), Some("2000000740000001"));
        assert!(r.restore && r.signed_transaction.is_none());
        let g: GooglePurchase = round_trip(fixture!("purchase_google_request.json"));
        assert_eq!(g.product_id, "plus.yearly");
        // `restore` may be left out.
        let g: GooglePurchase =
            serde_json::from_str(r#"{"productId":"relay.topup.10","purchaseToken":"t"}"#).unwrap();
        assert!(!g.restore);
    }

    #[test]
    fn purchase_result_and_offers_round_trip() {
        let p: PurchaseResult = round_trip(fixture!("purchase_result.json"));
        assert_eq!(
            (p.product_id.as_str(), p.entitlements.state),
            ("plus.monthly", PlanState::Trial)
        );
        let o: PlanOffer = round_trip(fixture!("offer_founder.json"));
        assert_eq!(o.founder.as_ref().map(|f| f.left), Some(988));
        assert!(o.founder.unwrap().ends_at.is_some());
        let o: PlanOffer = round_trip(fixture!("offer_founder_unstarted.json"));
        assert_eq!(o.founder.unwrap().ends_at, None);
        let o: PlanOffer = round_trip(fixture!("offer_closed.json"));
        assert_eq!(
            (o.lifetime_product_id.as_str(), o.founder),
            ("plus.lifetime", None)
        );
    }

    #[test]
    fn expired_and_lifetime_round_trip() {
        let e: Entitlements = round_trip(fixture!("entitlements_expired.json"));
        assert_eq!(
            (e.plan, e.state, e.store),
            (Plan::Plus, PlanState::Expired, Some(Store::Google))
        );
        assert_eq!(e.features, Features::FREE);
        assert_eq!((e.relay.monthly_bytes, e.relay.topup_bytes), (GB, 3 * GB));
        assert!(!e.is_paid());
        assert_eq!(e.product_id.as_deref(), Some("plus.monthly"));
        let l: Entitlements = round_trip(fixture!("entitlements_lifetime.json"));
        assert_eq!(
            (l.plan, l.expires_at, l.renews),
            (Plan::Lifetime, None, false)
        );
        assert_eq!(l.product_id.as_deref(), Some("plus.lifetime"));
        assert_eq!(
            (l.relay.monthly_bytes, l.relay.extra_bytes),
            (5 * GB, 25 * GB)
        );
        assert!(l.is_paid());
    }

    #[test]
    fn grace_says_until_when() {
        let g: Entitlements = round_trip(fixture!("entitlements_grace.json"));
        assert_eq!(
            (g.state, g.renews, g.is_paid()),
            (PlanState::Grace, true, true)
        );
        assert_eq!(
            g.grace_until
                .map(|t| crate::relay::millis::format(&t))
                .as_deref(),
            Some("2026-10-26T08:00:00.000Z")
        );
        // Older payloads without the two fields still parse.
        let old = r#"{"plan":"free","state":"active","store":null,"renews":false,"expiresAt":null,
            "relay":{"monthlyBytes":1000000000,"extraBytes":0,"topupBytes":0},
            "features":{"hubBackup":false,"settingsSync":false,"alertHistoryDays":1,"higherAlertLimits":false}}"#;
        assert_eq!(
            serde_json::from_str::<Entitlements>(old).unwrap(),
            Entitlements::free()
        );
    }

    /// Every plans fixture is in `manifest.json` and round-trips as its
    /// type (the app runs the same list).
    #[test]
    fn every_plans_fixture_is_in_the_manifest_and_round_trips() {
        use crate::common::ErrorBody;
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../contracts/fixtures/plans"
        );
        let read = |f: &str| {
            std::fs::read_to_string(format!("{dir}/{f}")).unwrap_or_else(|e| panic!("{f}: {e}"))
        };
        let manifest: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&read("manifest.json")).unwrap();
        for entry in std::fs::read_dir(dir).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if name.ends_with(".json") && name != "manifest.json" {
                assert!(
                    manifest.contains_key(&name),
                    "{name} is not in manifest.json"
                );
            }
        }
        for (file, ty) in &manifest {
            let raw = read(file);
            match ty.as_str() {
                "Entitlements" => {
                    round_trip::<Entitlements>(&raw);
                }
                "ErrorBody" => {
                    round_trip::<ErrorBody>(&raw);
                }
                "PlanOffer" => {
                    round_trip::<PlanOffer>(&raw);
                }
                "ApplePurchase" => {
                    round_trip::<ApplePurchase>(&raw);
                }
                "GooglePurchase" => {
                    round_trip::<GooglePurchase>(&raw);
                }
                "PurchaseResult" => {
                    round_trip::<PurchaseResult>(&raw);
                }
                "StripeCheckoutRequest" => {
                    round_trip::<StripeCheckoutRequest>(&raw);
                }
                "StripeUrl" => {
                    round_trip::<StripeUrl>(&raw);
                }
                "StripePrices" => {
                    round_trip::<StripePrices>(&raw);
                }
                "HubPlan" => {
                    round_trip::<HubPlan>(&raw);
                }
                other => panic!("{file}: unknown type {other}"),
            }
        }
    }

    #[test]
    fn the_cloud_ai_bundle_allows_ai_and_the_hub_sees_it() {
        let e: Entitlements = round_trip(fixture!("entitlements_cloud_ai.json"));
        assert_eq!(e.cloud.map(|c| c.tier), Some(CloudTier::Ai));
        assert!(e.allows(Feature::Ai) && e.allows(Feature::HubBackup));
        assert_eq!(e.features, Features::paid(Some(CloudTier::Ai)));
        let view: HubPlan = round_trip(fixture!("hub_plan_ai.json"));
        assert_eq!(HubPlan::of(&e), view);
        let u30: Entitlements = round_trip(fixture!("entitlements_cloud_unlimited30.json"));
        assert!(!u30.allows(Feature::Ai), "Unlimited 30 has no cloud AI");
        assert_eq!(u30.cloud, Some(CloudTier::Unlimited30.plan()));
        // On hold nothing paid is allowed, and the hub sees no bundle.
        let mut held = e.clone();
        held.state = PlanState::Hold;
        let v = HubPlan::of(&held);
        assert!(!v.ai && v.ai_events_per_day == 0 && v.cloud.is_none());
        let free: HubPlan = round_trip(fixture!("hub_plan_free.json"));
        assert_eq!(HubPlan::of(&Entitlements::free()), free);
    }

    #[test]
    fn cloud_ai_max_is_cloud_ai_with_max_on_the_wire() {
        let e: Entitlements = round_trip(fixture!("entitlements_cloud_ai_max.json"));
        assert_eq!(e.cloud, Some(CloudTier::AiMax.plan()));
        assert_eq!(e.features, Features::paid(Some(CloudTier::AiMax)));
        let view: HubPlan = round_trip(fixture!("hub_plan_ai_max.json"));
        assert_eq!(HubPlan::of(&e), view);
        // Apps and hubs that don't know the tier read a tier they do know.
        let sent = serde_json::to_value(&e).unwrap();
        assert_eq!(sent["cloud"]["tier"], "ai");
        assert_eq!(sent["cloud"]["max"], true);
        let ai = serde_json::to_value(CloudTier::Ai.plan()).unwrap();
        assert!(ai.get("max").is_none(), "{ai}");
        assert_eq!(CloudTier::AiMax.named(), CloudTier::Ai);
        assert_eq!(CloudTier::Unlimited30.named(), CloudTier::Unlimited30);
    }

    #[test]
    fn stripe_shapes() {
        let e: Entitlements = round_trip(fixture!("entitlements_stripe.json"));
        assert_eq!(
            (
                e.plan,
                e.state,
                e.store,
                e.stripe_customer,
                e.trial_eligible
            ),
            (
                Plan::Plus,
                PlanState::Trial,
                Some(Store::Stripe),
                true,
                false
            )
        );
        assert_eq!((e.relay.extra_bytes, e.is_paid()), (25 * GB, true));
        let prices: StripePrices = round_trip(fixture!("stripe_prices.json"));
        assert_eq!(prices.currency, "USD");
        assert_eq!(prices.prices.get("plus.monthly"), Some(&249));
        let r: StripeCheckoutRequest = round_trip(fixture!("stripe_checkout_request.json"));
        assert_eq!(r.product_id, "plus.monthly");
        let u: StripeUrl = round_trip(fixture!("stripe_checkout.json"));
        assert!(u.url.starts_with("https://checkout.stripe.com/"));
        let p: StripeUrl = round_trip(fixture!("stripe_checkout_portal.json"));
        assert!(p.url.starts_with("https://billing.stripe.com/"));
    }

    #[test]
    fn a_plan_on_hold_or_refunded_is_not_paid() {
        let mut e: Entitlements = serde_json::from_str(fixture!("entitlements_plus.json")).unwrap();
        for (state, paid) in [
            (PlanState::Trial, true),
            (PlanState::Grace, true),
            (PlanState::Hold, false),
            (PlanState::Expired, false),
            (PlanState::Refunded, false),
        ] {
            e.state = state;
            assert_eq!(e.is_paid(), paid, "{state:?}");
        }
    }
}
