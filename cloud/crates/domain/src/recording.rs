//! Cloud recording (phase 4b, `contracts/recording.md`, ADR 0029): the
//! account's side (plans, their state, the subscription) and the price.
//!
//! The hub's side (stream plans, usage, the hub ↔ cloud exchange, the storage
//! layout) lives in the hub's `camstead_core::recording` and is re-exported
//! here, so both ends read one definition (ADR 0017).
//!
//! [`quote`] is normative: the app's `recordingPrice` gives the same answer
//! for every vector in `contracts/fixtures/recording/prices.json`.

use serde::{Deserialize, Serialize};

pub use camstead_core::api::{ModeKind, StreamId, Weekday};
pub use camstead_core::recording::{
    CameraUsage, ClipKey, ClipKeyRequest, ClipKeys, ClipKeysRequest, ClipPlace, CloudClipKind,
    FtpsAuth, FtpsAuthRequest, FtpsLogin, FtpsLoginRequest, HubCameraState, HubCameraUsage,
    HubRecording, HubRecordingCamera, HubRecordingRequest, HubStream, MAX_WINDOWS, ObjectName,
    PLAN_MAX_RETENTION_DAYS, RETENTION_DAYS, RecordSchedule, RecordWhat, RecordingCredentials,
    RecordingStorage, SEGMENT_SECONDS, ScheduleWindow, SealTo, StreamPlan, UsageField,
    WEEK_MINUTES, camera_prefixes, covered_minutes, stream_prefix, validate_streams,
};

use crate::Timestamp;
use crate::plans::{PlanState, Store};

// ---- the catalogue -------------------------------------------------------

/// Price points of the one "Cloud recording" subscription group, in cents
/// (`recording.tier.<cents>`, `contracts/plans.md`).
pub const TIERS_CENTS: [u32; 28] = [
    129, 149, 199, 249, 299, 349, 399, 449, 499, 599, 699, 799, 899, 999, 1199, 1499, 1999, 2499,
    2999, 3499, 3999, 4499, 4999, 5999, 6999, 7999, 8999, 9999,
];

/// The cheapest camera.
pub const MIN_CENTS: u32 = 129;

const PRODUCT_PREFIX: &str = "recording.tier.";

pub fn product_id(cents: u32) -> String {
    format!("{PRODUCT_PREFIX}{cents}")
}

/// The cents of a tier product (`None` for anything else).
pub fn tier_cents(product: &str) -> Option<u32> {
    let cents: u32 = product.strip_prefix(PRODUCT_PREFIX)?.parse().ok()?;
    TIERS_CENTS.contains(&cents).then_some(cents)
}

/// The first tier at or above `total_cents` (`None` above the top one).
pub fn tier_for(total_cents: u32) -> Option<u32> {
    TIERS_CENTS.iter().copied().find(|t| *t >= total_cents)
}

// ---- the price ------------------------------------------------------------

/// What storage costs, in picodollars (10⁻¹² $), for a 30-day month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostModel {
    pub storage_pico_per_byte_month: u64,
    pub write_pico: u64,
    pub read_pico: u64,
    pub egress_pico_per_byte: u64,
    /// Per camera: credential requests, the sweep, listings.
    pub fixed_pico_per_camera: u64,
}

impl CostModel {
    /// Cloudflare R2 Standard, checked 2026-10-12: $0.015 per GB-month,
    /// $4.50 per million Class A (writes), $0.36 per million Class B
    /// (reads), no egress fee.
    pub const R2: CostModel = CostModel {
        storage_pico_per_byte_month: 15,
        write_pico: 4_500_000,
        read_pico: 360_000,
        egress_pico_per_byte: 0,
        fixed_pico_per_camera: 10_000_000_000,
    };

    /// Amazon S3 Standard (us-east-1, list prices as of 2026-10): $0.023
    /// per GB-month, $0.005 per 1,000 PUTs, $0.0004 per 1,000 GETs, $0.09
    /// per GB out. For comparison in ADR 0029; not used.
    pub const S3: CostModel = CostModel {
        storage_pico_per_byte_month: 23,
        write_pico: 5_000_000,
        read_pico: 400_000,
        egress_pico_per_byte: 90,
        fixed_pico_per_camera: 10_000_000_000,
    };
}

pub const DAYS_PER_MONTH: u64 = 30;
const DAY_SECONDS: u64 = 86_400;
/// A tenth of what's uploaded is watched.
const VIEW_SHARE_DIVISOR: u64 = 10;
const PICO_PER_CENT: u128 = 10_000_000_000;

/// A camera's price and what's behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    pub price_cents: u32,
    pub cost_pico: u64,
    /// Kept in the bucket at once, once retention is reached.
    pub stored_bytes: u64,
    /// Uploaded in a month.
    pub uploaded_bytes: u64,
}

/// Seconds a stream records a day.
pub fn seconds_per_day(plan: &StreamPlan, usage: &CameraUsage) -> u64 {
    match plan.record {
        RecordWhat::Continuous => DAY_SECONDS,
        RecordWhat::Events => u64::from(usage.event_seconds_per_day).min(DAY_SECONDS),
        RecordWhat::Schedule => match &plan.schedule {
            Some(RecordSchedule::Hours { rules }) => u64::from(covered_minutes(rules)) * 60 / 7,
            Some(RecordSchedule::Mode { mode }) => {
                let away = u64::from(usage.away_permille.min(1000));
                let share = match mode {
                    camstead_core::api::ModeKind::Away => away,
                    camstead_core::api::ModeKind::Home => 1000 - away,
                };
                DAY_SECONDS * share / 1000
            }
            None => 0,
        },
    }
}

/// The price of one camera's plan with R2 ([`quote_with`]).
pub fn quote(streams: &[StreamPlan], usage: &CameraUsage) -> Quote {
    quote_with(&CostModel::R2, streams, usage)
}

/// `contracts/recording.md` → The price.
pub fn quote_with(model: &CostModel, streams: &[StreamPlan], usage: &CameraUsage) -> Quote {
    let mut cost: u128 = 0;
    let (mut stored_total, mut uploaded_total) = (0u128, 0u128);
    for plan in streams {
        let bps = u128::from(usage.bps(plan.stream));
        let seconds = seconds_per_day(plan, usage);
        let objects = match plan.record {
            RecordWhat::Events => u64::from(usage.events_per_day),
            _ => seconds.div_ceil(u64::from(SEGMENT_SECONDS)),
        };
        let bytes_per_day = bps * u128::from(seconds) / 8;
        let stored = bytes_per_day * u128::from(plan.retention_days);
        let uploaded = bytes_per_day * u128::from(DAYS_PER_MONTH);
        let writes = u128::from(objects) * u128::from(DAYS_PER_MONTH);
        let reads = writes / u128::from(VIEW_SHARE_DIVISOR);
        let egress = uploaded / u128::from(VIEW_SHARE_DIVISOR);
        cost += stored * u128::from(model.storage_pico_per_byte_month)
            + writes * u128::from(model.write_pico)
            + reads * u128::from(model.read_pico)
            + egress * u128::from(model.egress_pico_per_byte);
        stored_total += stored;
        uploaded_total += uploaded;
    }
    cost += u128::from(model.fixed_pico_per_camera);
    // Twice the cost after a 15 % store fee, rounded up to the cent.
    let cents = (cost * 200).div_ceil(85 * PICO_PER_CENT);
    let clamp = |v: u128| u64::try_from(v).unwrap_or(u64::MAX);
    Quote {
        price_cents: u32::try_from(cents).unwrap_or(u32::MAX).max(MIN_CENTS),
        cost_pico: clamp(cost),
        stored_bytes: clamp(stored_total),
        uploaded_bytes: clamp(uploaded_total),
    }
}

/// The bytes a camera's monthly price pays for at cost (the price is twice
/// the cost after the store's fee, so its storage costs all the price
/// brings in at twice this).
pub fn paid_bytes(price_cents: u32) -> u64 {
    let cost = u128::from(price_cents) * 85 * PICO_PER_CENT / 200;
    let left = cost.saturating_sub(u128::from(CostModel::R2.fixed_pico_per_camera));
    u64::try_from(left / u128::from(CostModel::R2.storage_pico_per_byte_month)).unwrap_or(u64::MAX)
}

/// Per-camera plans: what's stored may pass what their prices pay for (an
/// estimate) up to this, then the owner is told; uploads stopped start again
/// under it.
pub const OWN_WARN_PERCENT: u64 = 130;
/// Per-camera plans: uploads stop here. No clip is deleted for it.
pub const OWN_STOP_PERCENT: u64 = 200;

// ---- the account's plans ------------------------------------------------------

/// What a camera records and its price, at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanConfig {
    pub streams: Vec<StreamPlan>,
    pub usage: CameraUsage,
    pub price_cents: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraPlanState {
    Active,
    Pending,
    Ended,
}

/// One camera in `RecordingEntitlement.cameras`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingCamera {
    pub hub_id: String,
    pub camera_id: String,
    pub name: String,
    pub state: CameraPlanState,
    pub streams: Vec<StreamPlan>,
    pub usage: CameraUsage,
    pub price_cents: u32,
    pub pending: Option<PlanConfig>,
    #[serde(with = "crate::relay::millis::option")]
    pub ended_at: Option<Timestamp>,
    #[serde(with = "crate::relay::millis::option")]
    pub delete_at: Option<Timestamp>,
}

/// The account's recording subscription, as the stores report it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingSubscription {
    /// `recording.tier.<cents>`.
    pub product: String,
    pub state: PlanState,
    pub store: Option<Store>,
    pub renews: bool,
    #[serde(with = "crate::relay::millis::option")]
    pub expires_at: Option<Timestamp>,
    /// Bought in a store's sandbox, in production: its plans store a little
    /// at most (`contracts/plans.md` "Sandbox purchases").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox: bool,
}

/// What per-camera plans held through a sandbox purchase may store.
pub const SANDBOX_STORAGE_BYTES: u64 = 5_000_000_000;

impl RecordingSubscription {
    /// Paid for now (a renewal in `grace` still counts; `hold`, `expired`
    /// and `refunded` don't).
    pub fn is_paid(&self) -> bool {
        matches!(
            self.state,
            PlanState::Active | PlanState::Trial | PlanState::Grace
        )
    }

    /// The tier's cents (0 for a product that isn't one).
    pub fn budget_cents(&self) -> u32 {
        tier_cents(&self.product).unwrap_or(0)
    }
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// `recording` in the entitlements, and `GET /v1/recording`. An account
/// without plans is `{ "cameras": [] }` (the other fields left out).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingEntitlement {
    pub cameras: Vec<RecordingCamera>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub total_cents: u32,
    /// The tier `total_cents` needs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<RecordingSubscription>,
    /// The cloud bundle's storage against its fair-use cap (ADR 0118); left
    /// out without a bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<StorageUse>,
    /// The per-camera plans' storage against what their prices pay for, once
    /// measured; left out before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_storage: Option<StorageUse>,
    /// The cameras the cloud bundle covers or covered (ADR 0118); left out
    /// when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covered: Vec<CoveredCamera>,
}

/// Where the bundle's storage stands against its cap (ADR 0118).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageLevel {
    /// Under 80 % of the cap.
    Ok,
    /// 80 % or more: the app warns.
    Warn,
    /// The cap reached: new clips upload on the sub stream only (main
    /// paused), every day of history kept, until under 90 % again.
    Full,
}

/// `recording.storage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUse {
    pub used_bytes: u64,
    pub cap_bytes: u64,
    pub level: StorageLevel,
    /// When the daily sweep last measured it (`None` before the first).
    #[serde(with = "crate::relay::millis::option")]
    pub measured_at: Option<Timestamp>,
    /// When the sweep last deleted the oldest days to stay near the cap
    /// (only past 120 % on the sub stream alone).
    #[serde(
        default,
        with = "crate::relay::millis::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub thinned_at: Option<Timestamp>,
}

/// The fraction of the cap that warns, and the ones that switch to the sub
/// stream (100 %), switch back (90 %) and thin the oldest days (120 %), in
/// per cent.
pub const WARN_PERCENT: u64 = 80;
pub const FULL_PERCENT: u64 = 100;
pub const CLEAR_PERCENT: u64 = 90;
pub const THIN_PERCENT: u64 = 120;

/// `used` is at least `percent` % of `cap`.
pub fn at_least(used: u64, cap: u64, percent: u64) -> bool {
    u128::from(used) * 100 >= u128::from(cap) * u128::from(percent)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoveredState {
    /// Uploads under the bundle.
    Active,
    /// The owner left it out.
    Off,
    /// Its own plan records it instead.
    OwnPlan,
    /// The bundle ended; clips readable until `deleteAt`.
    Ended,
}

/// One camera in `recording.covered`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoveredCamera {
    pub hub_id: String,
    pub camera_id: String,
    pub name: String,
    pub state: CoveredState,
    pub streams: Vec<StreamPlan>,
    #[serde(
        default,
        with = "crate::relay::millis::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub delete_at: Option<Timestamp>,
}

/// `PUT /v1/recording/covered/{hubId}/{cameraId}`: leave a camera out of
/// the bundle (`off: true`) or put it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoveredRequest {
    pub off: bool,
}

/// What a bundle uploads for each camera (ADR 0118): event clips, main
/// stream 30 days, and on 180 and AI the sub stream 180 days (moved to R2
/// Infrequent Access after 30). At the cap only the sub stream uploads.
pub fn bundle_streams(tier: crate::plans::CloudTier, full: bool) -> Vec<StreamPlan> {
    let s = |stream, days| StreamPlan {
        stream,
        record: RecordWhat::Events,
        retention_days: days,
        schedule: None,
    };
    let main = tier.main_retention_days();
    match (tier.retention_days() > main, full) {
        (false, false) => vec![s(StreamId::Main, main)],
        (false, true) => vec![s(StreamId::Sub, main)],
        (true, false) => vec![
            s(StreamId::Main, main),
            s(StreamId::Sub, tier.retention_days()),
        ],
        (true, true) => vec![s(StreamId::Sub, tier.retention_days())],
    }
}

/// `PUT /v1/recording/cameras/{hubId}/{cameraId}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingCameraRequest {
    pub name: String,
    pub streams: Vec<StreamPlan>,
    pub usage: CameraUsage,
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    use super::*;
    use crate::plans::Entitlements;

    fn fixture(name: &str) -> String {
        let path = format!(
            "{}/../../../contracts/fixtures/recording/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn round_trip<T: Serialize + DeserializeOwned>(file: &str, raw: &str) {
        let original: Value = serde_json::from_str(raw).unwrap();
        let typed: T =
            serde_json::from_str(raw).unwrap_or_else(|e| panic!("{file} doesn't parse: {e}"));
        assert_eq!(
            serde_json::to_value(&typed).unwrap(),
            original,
            "{file}: round trip changed it"
        );
    }

    /// Every fixture in the manifest parses and serializes back unchanged
    /// (the hub's own shapes are checked by `camstead-core`; the app runs
    /// the same list).
    #[test]
    fn every_recording_fixture_round_trips() {
        let manifest: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&fixture("manifest.json")).unwrap();
        assert!(!manifest.is_empty());
        for (file, ty) in &manifest {
            let raw = fixture(file);
            match ty.as_str() {
                "StreamPlan" => round_trip::<StreamPlan>(file, &raw),
                "CameraUsage" => round_trip::<CameraUsage>(file, &raw),
                "RecordingCameraRequest" => round_trip::<RecordingCameraRequest>(file, &raw),
                "RecordingEntitlement" => round_trip::<RecordingEntitlement>(file, &raw),
                "Entitlements" => round_trip::<Entitlements>(file, &raw),
                "HubRecordingRequest" => round_trip::<HubRecordingRequest>(file, &raw),
                "HubRecording" => round_trip::<HubRecording>(file, &raw),
                "ClipKey" => round_trip::<ClipKey>(file, &raw),
                "ClipKeys" => round_trip::<ClipKeys>(file, &raw),
                // Checked where they're made: the price module, the hub's seal,
                // camstead-clipseal.
                "PriceVectors" | "Sealed" | "SealedToKey" => {}
                other => panic!("{file}: unknown type {other}"),
            }
        }
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Vectors {
        cameras: Vec<CameraVector>,
        totals: Vec<TotalVector>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct CameraVector {
        name: String,
        streams: Vec<StreamPlan>,
        usage: CameraUsage,
        expect: Quote,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct TotalVector {
        total_cents: u32,
        tier_cents: Option<u32>,
    }

    #[test]
    fn the_price_vectors_hold() {
        let v: Vectors = serde_json::from_str(&fixture("prices.json")).unwrap();
        assert!(v.cameras.len() >= 8);
        for c in &v.cameras {
            assert!(validate_streams(&c.streams).is_ok(), "{}", c.name);
            assert_eq!(quote(&c.streams, &c.usage), c.expect, "{}", c.name);
        }
        for t in &v.totals {
            assert_eq!(tier_for(t.total_cents), t.tier_cents, "{}", t.total_cents);
        }
    }

    fn usage() -> CameraUsage {
        CameraUsage {
            main_bps: 3_000_000,
            sub_bps: 1_000_000,
            events_per_day: 50,
            event_seconds_per_day: 1250,
            away_permille: 500,
            estimated: vec![],
        }
    }

    fn stream(stream: camstead_core::api::StreamId, record: RecordWhat, days: u32) -> StreamPlan {
        StreamPlan {
            stream,
            record,
            retention_days: days,
            schedule: None,
        }
    }

    use camstead_core::api::StreamId::{Main, Sub};

    #[test]
    fn small_plans_cost_the_minimum() {
        let q = quote(&[stream(Sub, RecordWhat::Events, 7)], &usage());
        assert_eq!(q.price_cents, MIN_CENTS);
        // 1,250 s a day of 1 Mbps for 7 days.
        assert_eq!(q.stored_bytes, 125_000 * 1250 * 7);
    }

    #[test]
    fn bigger_plans_price_themselves_at_twice_the_cost_after_fees() {
        let q = quote(&[stream(Main, RecordWhat::Continuous, 30)], &usage());
        // 972 GB at $0.015 + 43,200 writes + 4,320 reads + $0.01 ≈ $14.78.
        assert_eq!(q.stored_bytes, 972_000_000_000);
        let cost_usd = q.cost_pico as f64 / 1e12;
        assert!((cost_usd - 14.7853).abs() < 0.001, "{cost_usd}");
        assert_eq!(q.price_cents, (cost_usd * 2.0 / 0.85 * 100.0).ceil() as u32);
        assert_eq!(tier_for(q.price_cents), Some(3499));
    }

    #[test]
    fn more_retention_or_streams_cost_more_and_never_less() {
        let u = usage();
        let a = quote(&[stream(Sub, RecordWhat::Continuous, 7)], &u);
        let b = quote(&[stream(Sub, RecordWhat::Continuous, 30)], &u);
        let c = quote(
            &[
                stream(Sub, RecordWhat::Continuous, 30),
                stream(Main, RecordWhat::Events, 30),
            ],
            &u,
        );
        assert!(a.price_cents < b.price_cents && b.price_cents < c.price_cents);
        assert!(a.stored_bytes < b.stored_bytes && b.stored_bytes < c.stored_bytes);
    }

    #[test]
    fn s3_would_cost_more() {
        let u = usage();
        let plan = [stream(Main, RecordWhat::Continuous, 30)];
        assert!(quote_with(&CostModel::S3, &plan, &u).cost_pico > quote(&plan, &u).cost_pico);
    }

    #[test]
    fn schedules_price_by_their_share_of_the_week() {
        use camstead_core::api::{ModeKind, Weekday};
        let u = usage();
        let nights = StreamPlan {
            stream: Sub,
            record: RecordWhat::Schedule,
            retention_days: 7,
            schedule: Some(RecordSchedule::Hours {
                rules: vec![ScheduleWindow {
                    days: vec![
                        Weekday::Mon,
                        Weekday::Tue,
                        Weekday::Wed,
                        Weekday::Thu,
                        Weekday::Fri,
                        Weekday::Sat,
                        Weekday::Sun,
                    ],
                    start: "18:00".into(),
                    end: "06:00".into(),
                }],
            }),
        };
        assert_eq!(seconds_per_day(&nights, &u), 43_200);
        let away = StreamPlan {
            schedule: Some(RecordSchedule::Mode {
                mode: ModeKind::Away,
            }),
            ..nights.clone()
        };
        assert_eq!(seconds_per_day(&away, &u), 43_200);
        let home = StreamPlan {
            schedule: Some(RecordSchedule::Mode {
                mode: ModeKind::Home,
            }),
            ..nights.clone()
        };
        let mostly_away = CameraUsage {
            away_permille: 900,
            ..u.clone()
        };
        assert_eq!(seconds_per_day(&home, &mostly_away), 8_640);
    }

    #[test]
    fn tiers_round_up_and_stop_at_the_top() {
        assert_eq!(tier_for(0), Some(129));
        assert_eq!(tier_for(129), Some(129));
        assert_eq!(tier_for(130), Some(149));
        assert_eq!(tier_for(258), Some(299), "two minimum cameras");
        assert_eq!(tier_for(9999), Some(9999));
        assert_eq!(tier_for(10_000), None);
        assert_eq!(tier_cents(&product_id(599)), Some(599));
        assert_eq!(tier_cents("recording.tier.600"), None, "not a price point");
        assert_eq!(tier_cents("plus.monthly"), None);
        assert!(TIERS_CENTS.windows(2).all(|w| w[0] < w[1]));
    }
}
