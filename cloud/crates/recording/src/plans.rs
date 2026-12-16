//! An account's recording plans as stored (one document per account), the
//! rules that decide what each camera uploads (`contracts/recording.md` →
//! What a change does), and the two views: the account's
//! [`RecordingEntitlement`] and a hub's [`HubRecording`] cameras.
//!
//! Everything here is a pure function of the document, the subscription and
//! the time, so plan changes, lapses and the 30-day deletion are testable
//! without a store or a bucket.

use std::collections::BTreeSet;

use camstead_domain::Timestamp;
use camstead_domain::plans::{CloudPlan, CloudTier};
use camstead_domain::recording::{
    CLEAR_PERCENT, CameraPlanState, CameraUsage, ClipKey, ClipKeys, CoveredCamera, CoveredState,
    FULL_PERCENT, HubCameraState, HubRecordingCamera, HubStream, OWN_STOP_PERCENT,
    OWN_WARN_PERCENT, PlanConfig, RecordingCamera, RecordingEntitlement, RecordingSubscription,
    SANDBOX_STORAGE_BYTES, StorageLevel, StorageUse, StreamPlan, WARN_PERCENT, at_least,
    bundle_streams, paid_bytes, product_id, stream_prefix, tier_for,
};
use chrono::Duration;
use serde::{Deserialize, Serialize};

/// Clips of a plan that ended, and prefixes no longer written, are deleted
/// this long after (ADR 0016 §6).
pub const KEEP_AFTER_END: Duration = Duration::days(30);

/// One camera of an account, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredCamera {
    pub hub_id: String,
    pub camera_id: String,
    pub name: String,
    /// What uploads now (paid for).
    #[serde(default)]
    pub active: Option<PlanConfig>,
    /// What the owner asked for (`None`: removed).
    #[serde(default)]
    pub asked: Option<PlanConfig>,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub asked_at: Option<Timestamp>,
    /// What uploaded last, shown while the camera has ended.
    #[serde(default)]
    pub last: Option<PlanConfig>,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub ended_at: Option<Timestamp>,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub delete_at: Option<Timestamp>,
    /// What the hub last measured (a price floor).
    #[serde(default)]
    pub hub_usage: Option<CameraUsage>,
    /// The camera's own FTPS login, when it uploads itself (ADR 0034).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ftps: Option<FtpsRecord>,
}

/// A camera's FTPS login as stored: the user, and only a hash of the
/// password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FtpsRecord {
    pub user: String,
    pub password_hash: String,
}

impl StoredCamera {
    pub fn new(hub_id: &str, camera_id: &str, name: &str) -> Self {
        Self {
            hub_id: hub_id.into(),
            camera_id: camera_id.into(),
            name: name.into(),
            active: None,
            asked: None,
            asked_at: None,
            last: None,
            ended_at: None,
            delete_at: None,
            hub_usage: None,
            ftps: None,
        }
    }

    pub fn is(&self, hub_id: &str, camera_id: &str) -> bool {
        self.hub_id == hub_id && self.camera_id == camera_id
    }

    pub fn state(&self) -> CameraPlanState {
        if self.active.is_some() {
            CameraPlanState::Active
        } else if self.ended_at.is_some() {
            CameraPlanState::Ended
        } else {
            CameraPlanState::Pending
        }
    }

    fn end(&mut self, now: Timestamp) {
        if let Some(active) = self.active.take() {
            self.last = Some(active);
        }
        self.ended_at = Some(now);
        self.delete_at = Some(now + KEEP_AFTER_END);
    }

    fn start(&mut self, config: PlanConfig) {
        self.active = Some(config);
        self.ended_at = None;
        self.delete_at = None;
    }

    /// The prefixes it writes now.
    fn writing(&self) -> Vec<String> {
        self.active
            .iter()
            .flat_map(|c| c.streams.iter())
            .map(|s| stream_prefix(s.retention_days, &self.hub_id, &self.camera_id, s.stream))
            .collect()
    }
}

/// A prefix no longer written, deleted at `delete_at` unless written again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Retired {
    pub prefix: String,
    #[serde(with = "camstead_domain::relay::millis")]
    pub delete_at: Timestamp,
}

/// A camera the account's hubs reported, for the cloud bundle (ADR 0118).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleCamera {
    pub hub_id: String,
    pub camera_id: String,
    pub name: String,
    /// The owner left it out of the bundle.
    #[serde(default)]
    pub off: bool,
    /// What it uploads under the bundle now (empty: nothing).
    #[serde(default)]
    pub streams: Vec<StreamPlan>,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub ended_at: Option<Timestamp>,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub delete_at: Option<Timestamp>,
}

impl BundleCamera {
    pub fn is(&self, hub_id: &str, camera_id: &str) -> bool {
        self.hub_id == hub_id && self.camera_id == camera_id
    }

    fn writing(&self) -> Vec<String> {
        self.streams
            .iter()
            .map(|s| stream_prefix(s.retention_days, &self.hub_id, &self.camera_id, s.stream))
            .collect()
    }

    /// Every prefix a bundle may have written for it (what its storage is
    /// measured on): main and sub at 30 days, sub at 180.
    pub fn bundle_prefixes(&self) -> Vec<String> {
        let mut out = Vec::new();
        for t in CloudTier::ALL {
            for full in [false, true] {
                for s in bundle_streams(t, full) {
                    let p =
                        stream_prefix(s.retention_days, &self.hub_id, &self.camera_id, s.stream);
                    if !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
        out
    }
}

/// Cameras one account's bundle covers at most (the document stays small;
/// far past any home).
pub const MAX_BUNDLE_CAMERAS: usize = 256;

/// The account's cloud bundle as the cloud last decided it (ADR 0118).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleDoc {
    /// The paid tier at the last decision (`None`: no paid bundle).
    #[serde(default)]
    pub tier: Option<CloudTier>,
    #[serde(default)]
    pub cameras: Vec<BundleCamera>,
    /// Bytes the bundle's clips take, measured by the daily sweep.
    #[serde(default)]
    pub used_bytes: u64,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub measured_at: Option<Timestamp>,
    /// At the cap: new clips on the sub stream only, until under 90 %.
    #[serde(default)]
    pub full: bool,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub thinned_at: Option<Timestamp>,
}

impl BundleDoc {
    pub fn is_empty(&self) -> bool {
        *self == BundleDoc::default()
    }

    /// The level shown for `cap` bytes.
    pub fn level(&self, cap: u64) -> StorageLevel {
        if self.full {
            StorageLevel::Full
        } else if at_least(self.used_bytes, cap, WARN_PERCENT) {
            StorageLevel::Warn
        } else {
            StorageLevel::Ok
        }
    }

    /// The hub's cameras as it reports them: new ones join, names follow,
    /// cameras no longer there leave (what they wrote is retired and
    /// deleted 30 days later unless written again).
    pub fn report(&mut self, hub_id: &str, cameras: &[(String, String)]) {
        self.cameras
            .retain(|c| c.hub_id != hub_id || cameras.iter().any(|(id, _)| *id == c.camera_id));
        for (id, name) in cameras {
            let name = name.trim();
            let name = if name.is_empty() || name.len() > 64 {
                id.as_str()
            } else {
                name
            };
            let full = self.cameras.len() >= MAX_BUNDLE_CAMERAS;
            match self.cameras.iter_mut().find(|c| c.is(hub_id, id)) {
                Some(c) => {
                    if c.name != name {
                        c.name = name.to_string();
                    }
                }
                None if full => {
                    tracing::warn!(hub = %hub_id, "bundle: too many cameras; not covered");
                }
                None => self.cameras.push(BundleCamera {
                    hub_id: hub_id.into(),
                    camera_id: id.clone(),
                    name: name.to_string(),
                    off: false,
                    streams: vec![],
                    ended_at: None,
                    delete_at: None,
                }),
            }
        }
    }
}

/// What the per-camera plans store, as the daily sweep measured it, against
/// what their prices pay for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnUse {
    #[serde(default)]
    pub used_bytes: u64,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub measured_at: Option<Timestamp>,
    /// What larger plans paid for, while the clips they left are kept.
    #[serde(default)]
    pub kept_bytes: u64,
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub kept_until: Option<Timestamp>,
    /// The plans are held through a sandbox purchase.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox: bool,
    /// Uploads stopped: far more is stored than the plans pay for.
    #[serde(default, with = "camstead_domain::relay::millis::option")]
    pub stopped_at: Option<Timestamp>,
}

impl OwnUse {
    pub fn is_empty(&self) -> bool {
        *self == OwnUse::default()
    }
}

/// The stored document of one account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRecording {
    #[serde(default)]
    pub cameras: Vec<StoredCamera>,
    /// Prefixes written after the last decision.
    #[serde(default)]
    pub writing: Vec<String>,
    #[serde(default)]
    pub retired: Vec<Retired>,
    /// The account's current clip key (ADR 0035): the ingest seals with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_key: Option<ClipKey>,
    /// The keyring, sealed on the phone with the recovery code (opaque here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_keys: Option<ClipKeys>,
    /// The cloud bundle (ADR 0118).
    #[serde(default, skip_serializing_if = "BundleDoc::is_empty")]
    pub bundle: BundleDoc,
    /// The per-camera plans' storage.
    #[serde(default, skip_serializing_if = "OwnUse::is_empty")]
    pub own: OwnUse,
}

impl AccountRecording {
    pub fn is_empty(&self) -> bool {
        self.cameras.is_empty()
            && self.retired.is_empty()
            && self.clip_key.is_none()
            && self.clip_keys.is_none()
            && self.bundle.is_empty()
    }

    pub fn camera(&self, hub_id: &str, camera_id: &str) -> Option<&StoredCamera> {
        self.cameras.iter().find(|c| c.is(hub_id, camera_id))
    }

    pub fn camera_mut(&mut self, hub_id: &str, camera_id: &str) -> Option<&mut StoredCamera> {
        self.cameras.iter_mut().find(|c| c.is(hub_id, camera_id))
    }

    /// The asked plans' prices summed (what the tier must cover).
    pub fn asked_total(&self) -> u32 {
        self.cameras
            .iter()
            .filter_map(|c| c.asked.as_ref())
            .map(|a| a.price_cents)
            .sum()
    }

    /// [`Self::decide_with`] without a cloud bundle.
    pub fn decide(&mut self, sub: Option<&RecordingSubscription>, now: Timestamp) -> bool {
        self.decide_with(sub, None, now)
    }

    /// Applies the rules at `now` with this recording subscription and paid
    /// cloud bundle. Returns whether anything changed (the caller saves).
    pub fn decide_with(
        &mut self,
        sub: Option<&RecordingSubscription>,
        cloud: Option<CloudPlan>,
        now: Timestamp,
    ) -> bool {
        let before = self.clone();
        let paid = sub.is_some_and(RecordingSubscription::is_paid);
        let budget = if paid {
            sub.map(RecordingSubscription::budget_cents).unwrap_or(0)
        } else {
            0
        };

        // Removed cameras end at once; without a paid subscription every
        // active camera ends.
        for c in &mut self.cameras {
            if c.active.is_some() && (c.asked.is_none() || !paid) {
                c.end(now);
            }
        }
        if paid {
            // Downgrades (and unchanged plans) apply at once.
            for c in &mut self.cameras {
                if let (Some(active), Some(asked)) = (&c.active, &c.asked)
                    && asked != active
                    && asked.price_cents <= active.price_cents
                {
                    let asked = asked.clone();
                    c.start(asked);
                }
            }
            // The tier went down without a plan change (a store downgrade
            // at renewal): the newest active cameras wait for payment.
            let mut order: Vec<usize> = (0..self.cameras.len()).collect();
            order.sort_by_key(|&i| (self.cameras[i].asked_at, i));
            let mut total: u32 = self.active_total();
            for &i in order.iter().rev() {
                if total <= budget {
                    break;
                }
                if let Some(a) = &self.cameras[i].active {
                    total -= a.price_cents;
                    self.cameras[i].end(now);
                }
            }
            // New cameras and upgrades, oldest ask first, while the budget
            // covers them.
            for &i in &order {
                let c = &self.cameras[i];
                let Some(asked) = c.asked.clone() else {
                    continue;
                };
                if c.active.as_ref() == Some(&asked) {
                    continue;
                }
                let current = c.active.as_ref().map(|a| a.price_cents).unwrap_or(0);
                let next = total - current + asked.price_cents;
                if next <= budget {
                    total = next;
                    self.cameras[i].start(asked);
                }
            }
        }

        self.own.sandbox = sub.is_some_and(|s| s.sandbox);
        self.decide_own(before.paid_bytes(), now);
        self.decide_bundle(cloud, now);

        // Prefixes: retire what stopped, bring back what's written again.
        let now_writing: BTreeSet<String> = self
            .cameras
            .iter()
            .flat_map(StoredCamera::writing)
            .chain(self.bundle.cameras.iter().flat_map(BundleCamera::writing))
            .collect();
        self.retired.retain(|r| !now_writing.contains(&r.prefix));
        for p in &self.writing {
            if !now_writing.contains(p) && !self.retired.iter().any(|r| &r.prefix == p) {
                self.retired.push(Retired {
                    prefix: p.clone(),
                    delete_at: now + KEEP_AFTER_END,
                });
            }
        }
        self.writing = now_writing.into_iter().collect();
        self.forget_gone(now);
        *self != before
    }

    /// What the active plans' prices pay for.
    fn paid_bytes(&self) -> u64 {
        self.cameras
            .iter()
            .filter_map(|c| c.active.as_ref())
            .map(|a| paid_bytes(a.price_cents))
            .fold(0, u64::saturating_add)
    }

    /// The bytes the per-camera plans may store: what they pay for now, or
    /// what larger ones paid for while their clips are kept.
    pub fn own_bytes(&self, now: Timestamp) -> u64 {
        let kept = match self.own.kept_until {
            Some(t) if t > now => self.own.kept_bytes,
            _ => 0,
        };
        let bytes = self.paid_bytes().max(kept);
        if self.own.sandbox {
            bytes.min(SANDBOX_STORAGE_BYTES)
        } else {
            bytes
        }
    }

    /// Per-camera uploads stop far past what the plans pay for, and start
    /// again once it's back near it (clips expired, or a larger plan).
    fn decide_own(&mut self, paid_before: u64, now: Timestamp) {
        if self.paid_bytes() < paid_before {
            let kept = match self.own.kept_until {
                Some(t) if t > now => self.own.kept_bytes,
                _ => 0,
            };
            self.own.kept_bytes = kept.max(paid_before);
            self.own.kept_until = Some(now + KEEP_AFTER_END);
        } else if self.own.kept_until.is_some_and(|t| t <= now) {
            self.own.kept_bytes = 0;
            self.own.kept_until = None;
        }
        let percent = match self.own.stopped_at {
            Some(_) => OWN_WARN_PERCENT,
            None => OWN_STOP_PERCENT,
        };
        let over = self.cameras.iter().any(|c| c.active.is_some())
            && at_least(self.own.used_bytes, self.own_bytes(now), percent);
        self.own.stopped_at = match self.own.stopped_at {
            _ if !over => None,
            None => Some(now),
            at => at,
        };
    }

    /// `recording.ownStorage` (`None` before it was measured, or with no
    /// plan active).
    fn own_storage(&self, now: Timestamp) -> Option<StorageUse> {
        self.own.measured_at?;
        self.cameras.iter().find(|c| c.active.is_some())?;
        let cap = self.own_bytes(now);
        Some(StorageUse {
            used_bytes: self.own.used_bytes,
            cap_bytes: cap,
            level: if self.own.stopped_at.is_some() {
                StorageLevel::Full
            } else if at_least(self.own.used_bytes, cap, OWN_WARN_PERCENT) {
                StorageLevel::Warn
            } else {
                StorageLevel::Ok
            },
            measured_at: self.own.measured_at,
            thinned_at: None,
        })
    }

    /// Every folder that holds clips the account pays for, split in two:
    /// the bundle's (with the folders of cameras that left it) and the
    /// per-camera plans'.
    pub fn stored_prefixes(&self, cloud: bool) -> (Vec<String>, Vec<String>) {
        let mut bundle: BTreeSet<String> = BTreeSet::new();
        if cloud {
            bundle.extend(self.bundle_prefixes());
        }
        let mut own = BTreeSet::new();
        for p in self
            .writing
            .iter()
            .chain(self.retired.iter().map(|r| &r.prefix))
        {
            if bundle.contains(p) {
                continue;
            }
            let mut parts = p.split('/').skip(1);
            let (hub, camera) = (parts.next(), parts.next());
            let planned = self
                .cameras
                .iter()
                .any(|c| Some(c.hub_id.as_str()) == hub && Some(c.camera_id.as_str()) == camera);
            if planned {
                own.insert(p.clone());
            } else {
                bundle.insert(p.clone());
            }
        }
        (bundle.into_iter().collect(), own.into_iter().collect())
    }

    /// The bundle's rules (ADR 0118): every reported camera that isn't left
    /// out and has no plan of its own uploads the tier's streams; at the
    /// cap only the sub stream; a lapse ends them (clips kept 30 days).
    fn decide_bundle(&mut self, cloud: Option<CloudPlan>, now: Timestamp) {
        // As it reads back, so an unchanged document stays unchanged.
        let tier = cloud.map(|c| c.tier.named());
        self.bundle.tier = tier;
        self.bundle.full = match cloud {
            Some(c) if at_least(self.bundle.used_bytes, c.cap_bytes, FULL_PERCENT) => true,
            Some(c) if self.bundle.full => {
                at_least(self.bundle.used_bytes, c.cap_bytes, CLEAR_PERCENT)
            }
            _ => false,
        };
        let full = self.bundle.full;
        let own: Vec<(String, String)> = self
            .cameras
            .iter()
            .filter(|c| c.active.is_some())
            .map(|c| (c.hub_id.clone(), c.camera_id.clone()))
            .collect();
        for b in &mut self.bundle.cameras {
            let has_own = own.iter().any(|(h, c)| b.is(h, c));
            match tier {
                Some(t) if !b.off && !has_own => {
                    b.streams = bundle_streams(t, full);
                    b.ended_at = None;
                    b.delete_at = None;
                }
                _ => {
                    if !b.streams.is_empty() {
                        b.streams.clear();
                        b.ended_at = Some(now);
                        b.delete_at = Some(now + KEEP_AFTER_END);
                    } else if b.delete_at.is_some_and(|d| d <= now) {
                        // Its clips are deleted: nothing left to show.
                        b.ended_at = None;
                        b.delete_at = None;
                    }
                }
            }
        }
    }

    /// `recording.storage` with this bundle (`None` without one).
    pub fn storage(&self, cloud: Option<CloudPlan>) -> Option<StorageUse> {
        let cap = cloud?.cap_bytes;
        Some(StorageUse {
            used_bytes: self.bundle.used_bytes,
            cap_bytes: cap,
            level: self.bundle.level(cap),
            measured_at: self.bundle.measured_at,
            thinned_at: self.bundle.thinned_at,
        })
    }

    /// Prefixes the bundle's storage is measured on.
    pub fn bundle_prefixes(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .bundle
            .cameras
            .iter()
            .filter(|b| {
                self.camera(&b.hub_id, &b.camera_id)
                    .is_none_or(|c| c.active.is_none())
            })
            .flat_map(BundleCamera::bundle_prefixes)
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Drops ended cameras nobody asks for whose clips are all deleted.
    fn forget_gone(&mut self, now: Timestamp) {
        let retired = &self.retired;
        self.cameras.retain(|c| {
            let gone = c.active.is_none()
                && c.asked.is_none()
                && c.delete_at.is_some_and(|d| d <= now)
                && !retired.iter().any(|r| {
                    r.prefix
                        .contains(&format!("/{}/{}/", c.hub_id, c.camera_id))
                });
            !gone
        });
    }

    fn active_total(&self) -> u32 {
        self.cameras
            .iter()
            .filter_map(|c| c.active.as_ref())
            .map(|a| a.price_cents)
            .sum()
    }

    /// Retired prefixes due at `now`.
    pub fn due(&self, now: Timestamp) -> Vec<String> {
        self.retired
            .iter()
            .filter(|r| r.delete_at <= now)
            .map(|r| r.prefix.clone())
            .collect()
    }

    /// After the sweep deleted `prefix`: forget it, and forget ended
    /// cameras with nothing left in the bucket and nothing asked.
    pub fn deleted(&mut self, prefix: &str, now: Timestamp) {
        self.retired.retain(|r| r.prefix != prefix);
        self.forget_gone(now);
    }

    /// `recording` in the entitlements.
    pub fn entitlement(
        &self,
        sub: Option<&RecordingSubscription>,
        now: Timestamp,
    ) -> RecordingEntitlement {
        self.entitlement_with(sub, None, now)
    }

    /// `recording` in the entitlements, with the paid cloud bundle.
    pub fn entitlement_with(
        &self,
        sub: Option<&RecordingSubscription>,
        cloud: Option<CloudPlan>,
        now: Timestamp,
    ) -> RecordingEntitlement {
        let total = self.asked_total();
        let own = |b: &BundleCamera| {
            self.camera(&b.hub_id, &b.camera_id)
                .is_some_and(|c| c.active.is_some())
        };
        let covered = self
            .bundle
            .cameras
            .iter()
            .filter_map(|b| {
                let state = if !b.streams.is_empty() {
                    CoveredState::Active
                } else if cloud.is_some() && b.off {
                    CoveredState::Off
                } else if cloud.is_some() && own(b) {
                    CoveredState::OwnPlan
                } else if b.delete_at.is_some() {
                    CoveredState::Ended
                } else {
                    return None;
                };
                Some(CoveredCamera {
                    hub_id: b.hub_id.clone(),
                    camera_id: b.camera_id.clone(),
                    name: b.name.clone(),
                    state,
                    streams: b.streams.clone(),
                    delete_at: b.delete_at.filter(|_| state == CoveredState::Ended),
                })
            })
            .collect();
        RecordingEntitlement {
            storage: self.storage(cloud),
            own_storage: self.own_storage(now),
            covered,
            cameras: self
                .cameras
                .iter()
                .map(|c| {
                    let mut v = view(c);
                    if let (Some(at), true) = (self.own.stopped_at, c.active.is_some()) {
                        v.state = CameraPlanState::Ended;
                        v.ended_at = Some(at);
                    }
                    v
                })
                .collect(),
            total_cents: total,
            product: (total > 0)
                .then(|| tier_for(total).map(product_id))
                .flatten(),
            subscription: sub.cloned(),
        }
    }

    /// What a hub uploads and can read (`POST /v1/recording/hub`), at `now`:
    /// its cameras' own plans, then the bundle's (a camera with its own
    /// active plan isn't covered; an ended own plan gives way to the bundle).
    pub fn hub_cameras(&self, hub_id: &str, now: Timestamp) -> Vec<HubRecordingCamera> {
        let mut out = self.own_hub_cameras(hub_id, now);
        for b in self.bundle.cameras.iter().filter(|b| b.hub_id == hub_id) {
            let entry = if !b.streams.is_empty() {
                HubRecordingCamera {
                    camera_id: b.camera_id.clone(),
                    state: HubCameraState::Active,
                    streams: b
                        .streams
                        .iter()
                        .map(|s| HubStream {
                            prefix: stream_prefix(
                                s.retention_days,
                                &b.hub_id,
                                &b.camera_id,
                                s.stream,
                            ),
                            plan: s.clone(),
                        })
                        .collect(),
                    ended_at: None,
                    delete_at: None,
                }
            } else if b.delete_at.is_some_and(|d| d > now) {
                HubRecordingCamera {
                    camera_id: b.camera_id.clone(),
                    state: HubCameraState::Ended,
                    streams: vec![],
                    ended_at: b.ended_at,
                    delete_at: b.delete_at,
                }
            } else {
                continue;
            };
            match out.iter_mut().find(|c| c.camera_id == b.camera_id) {
                // Its own plan uploads: the bundle's leftovers stay readable
                // through the camera's prefixes anyway.
                Some(c) if c.state == HubCameraState::Active => {}
                Some(c) => {
                    if entry.state == HubCameraState::Active || entry.delete_at > c.delete_at {
                        *c = entry;
                    }
                }
                None => out.push(entry),
            }
        }
        out
    }

    fn own_hub_cameras(&self, hub_id: &str, now: Timestamp) -> Vec<HubRecordingCamera> {
        self.cameras
            .iter()
            .filter(|c| c.hub_id == hub_id)
            .filter_map(|c| match c.state() {
                // Over what it pays for: its clips stay readable.
                CameraPlanState::Active if self.own.stopped_at.is_some() => {
                    Some(HubRecordingCamera {
                        camera_id: c.camera_id.clone(),
                        state: HubCameraState::Ended,
                        streams: vec![],
                        ended_at: self.own.stopped_at,
                        delete_at: None,
                    })
                }
                CameraPlanState::Active => Some(HubRecordingCamera {
                    camera_id: c.camera_id.clone(),
                    state: HubCameraState::Active,
                    streams: c
                        .active
                        .iter()
                        .flat_map(|a| a.streams.iter())
                        .map(|s| HubStream {
                            prefix: stream_prefix(
                                s.retention_days,
                                &c.hub_id,
                                &c.camera_id,
                                s.stream,
                            ),
                            plan: s.clone(),
                        })
                        .collect(),
                    ended_at: None,
                    delete_at: None,
                }),
                CameraPlanState::Ended if c.delete_at.is_some_and(|d| d > now) => {
                    Some(HubRecordingCamera {
                        camera_id: c.camera_id.clone(),
                        state: HubCameraState::Ended,
                        streams: vec![],
                        ended_at: c.ended_at,
                        delete_at: c.delete_at,
                    })
                }
                _ => None,
            })
            .collect()
    }
}

fn view(c: &StoredCamera) -> RecordingCamera {
    let shown = c
        .active
        .as_ref()
        .or(c.last.as_ref().filter(|_| c.ended_at.is_some()));
    let usage = shown
        .or(c.asked.as_ref())
        .map(|p| p.usage.clone())
        .or_else(|| c.hub_usage.clone())
        .unwrap_or_else(CameraUsage::defaults);
    RecordingCamera {
        hub_id: c.hub_id.clone(),
        camera_id: c.camera_id.clone(),
        name: c.name.clone(),
        state: c.state(),
        streams: shown.map(|p| p.streams.clone()).unwrap_or_default(),
        usage,
        price_cents: shown.map(|p| p.price_cents).unwrap_or(0),
        pending: c.asked.clone().filter(|a| c.active.as_ref() != Some(a)),
        ended_at: c.ended_at,
        delete_at: c.delete_at,
    }
}

/// A plan as asked: priced from the larger of the app's and the hub's
/// measurements.
pub fn priced(
    streams: Vec<StreamPlan>,
    usage: &CameraUsage,
    hub: Option<&CameraUsage>,
) -> PlanConfig {
    let usage = match hub {
        Some(h) => usage.max_with(h),
        None => usage.clone(),
    };
    let q = camstead_domain::recording::quote(&streams, &usage);
    PlanConfig {
        streams,
        usage,
        price_cents: q.price_cents,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use camstead_domain::plans::PlanState;
    use camstead_domain::recording::{RecordWhat, StreamId};

    use super::*;

    pub fn t(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    pub fn usage() -> CameraUsage {
        CameraUsage {
            main_bps: 3_000_000,
            sub_bps: 1_000_000,
            events_per_day: 50,
            event_seconds_per_day: 1250,
            away_permille: 500,
            estimated: vec![],
        }
    }

    pub fn stream(stream: StreamId, record: RecordWhat, days: u32) -> StreamPlan {
        StreamPlan {
            stream,
            record,
            retention_days: days,
            schedule: None,
        }
    }

    pub fn sub(cents: u32, state: PlanState) -> RecordingSubscription {
        RecordingSubscription {
            product: product_id(cents),
            state,
            store: None,
            renews: true,
            expires_at: None,
            sandbox: false,
        }
    }

    #[test]
    fn plans_held_through_a_sandbox_purchase_store_a_little() {
        let mut doc = AccountRecording::default();
        let big = vec![stream(StreamId::Main, RecordWhat::Continuous, 30)];
        ask(&mut doc, "c1", big, "2026-10-12T12:00:00Z");
        let mut s = sub(9999, PlanState::Active);
        doc.decide(Some(&s), t("2026-10-12T12:00:00Z"));
        let now = t("2026-10-12T12:00:00Z");
        assert!(doc.own_bytes(now) > 100 * SANDBOX_STORAGE_BYTES);
        s.sandbox = true;
        doc.decide(Some(&s), now);
        assert_eq!(doc.own_bytes(now), SANDBOX_STORAGE_BYTES);
        doc.own.used_bytes = 3 * SANDBOX_STORAGE_BYTES;
        doc.decide(Some(&s), now);
        assert!(doc.hub_cameras("hub", now)[0].streams.is_empty());
    }

    fn ask(doc: &mut AccountRecording, cam: &str, streams: Vec<StreamPlan>, at: &str) {
        if doc.camera("hub", cam).is_none() {
            doc.cameras.push(StoredCamera::new("hub", cam, cam));
        }
        let c = doc.camera_mut("hub", cam).unwrap();
        c.asked = Some(priced(streams, &usage(), None));
        c.asked_at = Some(t(at));
    }

    fn state(doc: &AccountRecording, cam: &str) -> CameraPlanState {
        doc.camera("hub", cam).unwrap().state()
    }

    fn prefixes(doc: &AccountRecording) -> Vec<String> {
        doc.hub_cameras("hub", t("2026-10-12T12:00:00Z"))
            .into_iter()
            .flat_map(|c| c.streams.into_iter().map(|s| s.prefix))
            .collect()
    }

    const SUB_EVENTS_7: u32 = 129;
    const SUB_247_7: u32 = 316;

    #[test]
    fn a_plan_waits_for_payment_then_uploads() {
        let now = t("2026-10-12T12:00:00Z");
        let mut doc = AccountRecording::default();
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Events, 7)],
            "2026-10-12T11:00:00Z",
        );
        doc.decide(None, now);
        assert_eq!(state(&doc, "porch"), CameraPlanState::Pending);
        assert!(
            doc.hub_cameras("hub", now).is_empty(),
            "nothing to upload yet"
        );
        let e = doc.entitlement(None, t("2026-10-12T12:00:00Z"));
        assert_eq!(
            (e.total_cents, e.product.as_deref()),
            (SUB_EVENTS_7, Some("recording.tier.129"))
        );
        assert!(e.cameras[0].pending.is_some() && e.cameras[0].streams.is_empty());

        assert!(doc.decide(Some(&sub(129, PlanState::Active)), now));
        assert_eq!(state(&doc, "porch"), CameraPlanState::Active);
        assert_eq!(prefixes(&doc), vec!["r7/hub/porch/sub/"]);
        assert!(
            doc.entitlement(None, t("2026-10-12T12:00:00Z")).cameras[0]
                .pending
                .is_none()
        );
        assert!(
            !doc.decide(Some(&sub(129, PlanState::Active)), now),
            "nothing changes twice"
        );
    }

    #[test]
    fn upgrades_wait_for_the_tier_and_change_what_is_uploaded() {
        let now = t("2026-10-12T12:00:00Z");
        let mut doc = AccountRecording::default();
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Events, 7)],
            "2026-10-12T11:00:00Z",
        );
        doc.decide(Some(&sub(129, PlanState::Active)), now);
        // 24/7 costs more: it waits for the upgrade.
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Continuous, 7)],
            "2026-10-12T11:30:00Z",
        );
        doc.decide(Some(&sub(129, PlanState::Active)), now);
        let e = doc.entitlement(None, t("2026-10-12T12:00:00Z"));
        assert_eq!(e.cameras[0].state, CameraPlanState::Active);
        assert_eq!(e.cameras[0].price_cents, SUB_EVENTS_7);
        assert_eq!(
            e.cameras[0].pending.as_ref().unwrap().price_cents,
            SUB_247_7
        );
        assert_eq!(
            e.product.as_deref(),
            Some("recording.tier.349"),
            "an upgrade"
        );
        // The store upgrades: the change applies, same prefix.
        doc.decide(Some(&sub(349, PlanState::Active)), now);
        let c = doc.camera("hub", "porch").unwrap();
        assert_eq!(c.active.as_ref().unwrap().price_cents, SUB_247_7);
        assert_eq!(prefixes(&doc), vec!["r7/hub/porch/sub/"]);
        assert!(doc.retired.is_empty());
    }

    #[test]
    fn downgrades_apply_at_once_and_retire_what_stopped() {
        let now = t("2026-10-12T12:00:00Z");
        let mut doc = AccountRecording::default();
        ask(
            &mut doc,
            "porch",
            vec![
                stream(StreamId::Sub, RecordWhat::Continuous, 30),
                stream(StreamId::Main, RecordWhat::Events, 30),
            ],
            "2026-10-12T11:00:00Z",
        );
        doc.decide(Some(&sub(1499, PlanState::Active)), now);
        assert_eq!(
            prefixes(&doc),
            vec!["r30/hub/porch/sub/", "r30/hub/porch/main/"]
        );
        // Sub only, kept 7 days: cheaper, applies before the store says so.
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Continuous, 7)],
            "2026-10-13T09:00:00Z",
        );
        let later = t("2026-10-13T09:00:00Z");
        assert!(doc.decide(Some(&sub(1499, PlanState::Active)), later));
        assert_eq!(prefixes(&doc), vec!["r7/hub/porch/sub/"]);
        let mut retired: Vec<(String, Timestamp)> = doc
            .retired
            .iter()
            .map(|r| (r.prefix.clone(), r.delete_at))
            .collect();
        retired.sort();
        assert_eq!(
            retired,
            vec![
                ("r30/hub/porch/main/".to_string(), later + KEEP_AFTER_END),
                ("r30/hub/porch/sub/".to_string(), later + KEEP_AFTER_END),
            ]
        );
        assert!(
            doc.due(later + KEEP_AFTER_END - Duration::seconds(1))
                .is_empty()
        );
        assert_eq!(doc.due(later + KEEP_AFTER_END).len(), 2);
        // Back to 30 days within the month: that prefix is in use again.
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Continuous, 30)],
            "2026-10-20T09:00:00Z",
        );
        doc.decide(
            Some(&sub(1499, PlanState::Active)),
            t("2026-10-20T09:00:00Z"),
        );
        let left: Vec<&str> = doc.retired.iter().map(|r| r.prefix.as_str()).collect();
        assert!(!left.contains(&"r30/hub/porch/sub/"), "{left:?}");
        assert!(left.contains(&"r7/hub/porch/sub/") && left.contains(&"r30/hub/porch/main/"));
    }

    #[test]
    fn a_lapse_stops_uploads_and_deletes_after_30_days() {
        let now = t("2026-10-12T12:00:00Z");
        let mut doc = AccountRecording::default();
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Continuous, 7)],
            "2026-10-12T11:00:00Z",
        );
        doc.decide(Some(&sub(349, PlanState::Active)), now);
        for lapsed in [PlanState::Expired, PlanState::Refunded, PlanState::Hold] {
            let mut d = doc.clone();
            let at = t("2026-11-12T16:00:00Z");
            assert!(d.decide(Some(&sub(349, lapsed)), at), "{lapsed:?}");
            let c = d.camera("hub", "porch").unwrap();
            assert_eq!(c.state(), CameraPlanState::Ended);
            assert_eq!(c.delete_at, Some(at + KEEP_AFTER_END));
            let hub = d.hub_cameras("hub", at);
            assert_eq!(hub.len(), 1);
            assert_eq!(hub[0].state, HubCameraState::Ended);
            assert!(hub[0].streams.is_empty(), "no uploads");
            // Shown as it was, with what was asked waiting.
            let e = d.entitlement(Some(&sub(349, lapsed)), t("2026-10-12T12:00:00Z"));
            assert_eq!(e.cameras[0].streams.len(), 1);
            assert!(e.cameras[0].pending.is_some());
            // Readable until deleteAt, then gone from the hub's answer.
            assert!(d.hub_cameras("hub", at + KEEP_AFTER_END).is_empty());
            assert_eq!(d.due(at + KEEP_AFTER_END), vec!["r7/hub/porch/sub/"]);
        }
        // A grace period keeps uploading.
        let mut grace = doc.clone();
        assert!(!grace.decide(Some(&sub(349, PlanState::Grace)), now));
        assert_eq!(state(&grace, "porch"), CameraPlanState::Active);
    }

    #[test]
    fn paying_again_in_time_brings_the_plan_back() {
        let now = t("2026-10-12T12:00:00Z");
        let mut doc = AccountRecording::default();
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Continuous, 7)],
            "2026-10-12T11:00:00Z",
        );
        doc.decide(Some(&sub(349, PlanState::Active)), now);
        doc.decide(
            Some(&sub(349, PlanState::Expired)),
            t("2026-11-12T16:00:00Z"),
        );
        assert_eq!(doc.retired.len(), 1);
        doc.decide(
            Some(&sub(349, PlanState::Active)),
            t("2026-11-20T10:00:00Z"),
        );
        assert_eq!(state(&doc, "porch"), CameraPlanState::Active);
        assert!(doc.retired.is_empty(), "its clips are kept again");
        assert_eq!(doc.camera("hub", "porch").unwrap().delete_at, None);
    }

    #[test]
    fn removing_a_camera_ends_it_and_the_sweep_forgets_it() {
        let now = t("2026-10-12T12:00:00Z");
        let mut doc = AccountRecording::default();
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Events, 7)],
            "2026-10-12T11:00:00Z",
        );
        doc.decide(Some(&sub(129, PlanState::Active)), now);
        doc.camera_mut("hub", "porch").unwrap().asked = None;
        doc.decide(Some(&sub(129, PlanState::Active)), now);
        assert_eq!(state(&doc, "porch"), CameraPlanState::Ended);
        let e = doc.entitlement(None, t("2026-10-12T12:00:00Z"));
        assert_eq!((e.total_cents, e.product), (0, None));
        let due = now + KEEP_AFTER_END;
        for p in doc.due(due) {
            doc.deleted(&p, due);
        }
        assert!(doc.is_empty(), "{doc:?}");
    }

    #[test]
    fn a_smaller_tier_at_renewal_stops_the_newest_cameras() {
        let now = t("2026-10-12T12:00:00Z");
        let mut doc = AccountRecording::default();
        for (cam, at) in [
            ("porch", "2026-10-01T00:00:00Z"),
            ("garage", "2026-10-02T00:00:00Z"),
            ("yard", "2026-10-03T00:00:00Z"),
        ] {
            ask(
                &mut doc,
                cam,
                vec![stream(StreamId::Sub, RecordWhat::Events, 7)],
                at,
            );
        }
        doc.decide(Some(&sub(399, PlanState::Active)), now);
        assert!(
            doc.cameras
                .iter()
                .all(|c| c.state() == CameraPlanState::Active)
        );
        doc.decide(
            Some(&sub(299, PlanState::Active)),
            t("2026-11-01T00:00:00Z"),
        );
        assert_eq!(state(&doc, "porch"), CameraPlanState::Active);
        assert_eq!(state(&doc, "garage"), CameraPlanState::Active);
        assert_eq!(state(&doc, "yard"), CameraPlanState::Ended);
        // The budget covers the asked total again: it comes back.
        doc.decide(
            Some(&sub(399, PlanState::Active)),
            t("2026-11-02T00:00:00Z"),
        );
        assert_eq!(state(&doc, "yard"), CameraPlanState::Active);
    }

    fn reported(doc: &mut AccountRecording, hub: &str, cams: &[&str]) {
        let list: Vec<(String, String)> = cams
            .iter()
            .map(|c| (c.to_string(), format!("Cam {c}")))
            .collect();
        doc.bundle.report(hub, &list);
    }

    fn hub_streams(doc: &AccountRecording, hub: &str, cam: &str, now: &str) -> Vec<String> {
        doc.hub_cameras(hub, t(now))
            .into_iter()
            .filter(|c| c.camera_id == cam && c.state == HubCameraState::Active)
            .flat_map(|c| c.streams.into_iter().map(|s| s.prefix))
            .collect()
    }

    #[test]
    fn a_bundle_records_events_on_every_reported_camera() {
        let mut doc = AccountRecording::default();
        reported(&mut doc, "h1", &["c1", "c2"]);
        reported(&mut doc, "h2", &["c3"]);
        // Nothing until the bundle is paid.
        doc.decide_with(None, None, t("2026-12-04T10:00:00Z"));
        assert!(hub_streams(&doc, "h1", "c1", "2026-12-04T10:00:00Z").is_empty());
        let u30 = Some(CloudTier::Unlimited30.plan());
        doc.decide_with(None, u30, t("2026-12-04T10:00:00Z"));
        assert_eq!(
            hub_streams(&doc, "h1", "c1", "2026-12-04T10:00:00Z"),
            vec!["r30/h1/c1/main/"]
        );
        assert_eq!(
            hub_streams(&doc, "h2", "c3", "2026-12-04T10:00:00Z"),
            vec!["r30/h2/c3/main/"]
        );
        let e = doc.entitlement_with(None, u30, t("2026-10-12T12:00:00Z"));
        assert_eq!(e.covered.len(), 3);
        assert!(e.covered.iter().all(|c| c.state == CoveredState::Active));
        assert_eq!(e.storage.unwrap().level, StorageLevel::Ok);

        // Upgrade to 180: main 30 days and sub 180 days.
        let u180 = Some(CloudTier::Unlimited180.plan());
        doc.decide_with(None, u180, t("2026-12-05T10:00:00Z"));
        assert_eq!(
            hub_streams(&doc, "h1", "c1", "2026-12-05T10:00:00Z"),
            vec!["r30/h1/c1/main/", "r180/h1/c1/sub/"]
        );
        // Downgrade back: the 180-day prefix is retired, deleted 30 days on.
        doc.decide_with(None, u30, t("2026-12-06T10:00:00Z"));
        assert!(
            doc.retired
                .iter()
                .any(|r| r.prefix == "r180/h1/c1/sub/" && r.delete_at == t("2027-01-05T10:00:00Z"))
        );

        // Left out by the owner: stops, and shows as off.
        doc.bundle.cameras[1].off = true;
        doc.decide_with(None, u30, t("2026-12-06T11:00:00Z"));
        assert!(hub_streams(&doc, "h1", "c2", "2026-12-06T11:00:00Z").is_empty());
        let e = doc.entitlement_with(None, u30, t("2026-10-12T12:00:00Z"));
        assert_eq!(
            e.covered
                .iter()
                .find(|c| c.camera_id == "c2")
                .unwrap()
                .state,
            CoveredState::Off
        );

        // A camera gone from the hub leaves; its prefix is retired.
        reported(&mut doc, "h2", &[]);
        doc.decide_with(None, u30, t("2026-12-06T12:00:00Z"));
        assert!(doc.retired.iter().any(|r| r.prefix == "r30/h2/c3/main/"));
    }

    #[test]
    fn the_cap_switches_to_the_sub_stream_and_back() {
        let mut doc = AccountRecording::default();
        reported(&mut doc, "h1", &["c1"]);
        let u180 = Some(CloudTier::Unlimited180.plan());
        let cap = CloudTier::Unlimited180.cap_bytes();
        doc.decide_with(None, u180, t("2026-12-04T10:00:00Z"));
        // 80 %: a warning, nothing else changes.
        doc.bundle.used_bytes = cap * 8 / 10;
        doc.decide_with(None, u180, t("2026-12-05T10:00:00Z"));
        assert_eq!(doc.storage(u180).unwrap().level, StorageLevel::Warn);
        assert_eq!(
            hub_streams(&doc, "h1", "c1", "2026-12-05T10:00:00Z").len(),
            2
        );
        // 100 %: main pauses, the sub stream keeps recording.
        doc.bundle.used_bytes = cap;
        doc.decide_with(None, u180, t("2026-12-06T10:00:00Z"));
        assert_eq!(doc.storage(u180).unwrap().level, StorageLevel::Full);
        assert_eq!(
            hub_streams(&doc, "h1", "c1", "2026-12-06T10:00:00Z"),
            vec!["r180/h1/c1/sub/"]
        );
        // 95 %: still full (back only under 90 %).
        doc.bundle.used_bytes = cap * 95 / 100;
        doc.decide_with(None, u180, t("2026-12-07T10:00:00Z"));
        assert!(doc.bundle.full);
        // 85 %: main again, and its prefix isn't deleted.
        doc.bundle.used_bytes = cap * 85 / 100;
        doc.decide_with(None, u180, t("2026-12-08T10:00:00Z"));
        assert!(!doc.bundle.full);
        assert_eq!(
            hub_streams(&doc, "h1", "c1", "2026-12-08T10:00:00Z").len(),
            2
        );
        assert!(!doc.retired.iter().any(|r| r.prefix == "r30/h1/c1/main/"));
        // Unlimited 30 at its cap: the sub stream for 30 days.
        let u30 = Some(CloudTier::Unlimited30.plan());
        doc.bundle.used_bytes = CloudTier::Unlimited30.cap_bytes();
        doc.decide_with(None, u30, t("2026-12-09T10:00:00Z"));
        assert_eq!(
            hub_streams(&doc, "h1", "c1", "2026-12-09T10:00:00Z"),
            vec!["r30/h1/c1/sub/"]
        );
    }

    #[test]
    fn a_camera_with_its_own_plan_keeps_it_and_a_lapse_ends_the_bundle() {
        let mut doc = AccountRecording::default();
        reported(&mut doc, "hub", &["c1", "c2"]);
        ask(
            &mut doc,
            "c1",
            vec![stream(StreamId::Main, RecordWhat::Continuous, 7)],
            "2026-12-04T09:00:00Z",
        );
        let s = sub(9999, PlanState::Active);
        let u30 = Some(CloudTier::Unlimited30.plan());
        doc.decide_with(Some(&s), u30, t("2026-12-04T10:00:00Z"));
        assert_eq!(
            hub_streams(&doc, "hub", "c1", "2026-12-04T10:00:00Z"),
            vec!["r7/hub/c1/main/"]
        );
        assert_eq!(
            hub_streams(&doc, "hub", "c2", "2026-12-04T10:00:00Z"),
            vec!["r30/hub/c2/main/"]
        );
        let e = doc.entitlement_with(Some(&s), u30, t("2026-10-12T12:00:00Z"));
        assert_eq!(
            e.covered
                .iter()
                .find(|c| c.camera_id == "c1")
                .unwrap()
                .state,
            CoveredState::OwnPlan
        );
        // The bundle lapses: c2 ends, readable 30 days, then gone.
        doc.decide_with(Some(&s), None, t("2026-12-10T10:00:00Z"));
        let ended: Vec<_> = doc.hub_cameras("hub", t("2026-12-10T10:00:00Z"));
        let c2 = ended.iter().find(|c| c.camera_id == "c2").unwrap();
        assert_eq!(
            (c2.state, c2.delete_at),
            (HubCameraState::Ended, Some(t("2027-01-09T10:00:00Z")))
        );
        assert_eq!(
            doc.entitlement_with(Some(&s), None, t("2026-10-12T12:00:00Z"))
                .storage,
            None
        );
        assert!(doc.retired.iter().any(|r| r.prefix == "r30/hub/c2/main/"));
        doc.decide_with(Some(&s), None, t("2027-01-10T10:00:00Z"));
        assert!(
            !doc.hub_cameras("hub", t("2027-01-10T10:00:00Z"))
                .iter()
                .any(|c| c.camera_id == "c2")
        );
        // c1's own plan never stopped.
        assert_eq!(
            hub_streams(&doc, "hub", "c1", "2027-01-10T10:00:00Z"),
            vec!["r7/hub/c1/main/"]
        );
    }

    #[test]
    fn the_hub_only_sees_its_own_cameras() {
        let now = t("2026-10-12T12:00:00Z");
        let mut doc = AccountRecording::default();
        ask(
            &mut doc,
            "porch",
            vec![stream(StreamId::Sub, RecordWhat::Events, 7)],
            "2026-10-12T11:00:00Z",
        );
        doc.cameras.push(StoredCamera {
            asked: Some(priced(
                vec![stream(StreamId::Sub, RecordWhat::Events, 7)],
                &usage(),
                None,
            )),
            asked_at: Some(now),
            ..StoredCamera::new("other-hub", "cam", "cam")
        });
        doc.decide(Some(&sub(299, PlanState::Active)), now);
        assert_eq!(doc.hub_cameras("hub", now).len(), 1);
        assert_eq!(doc.hub_cameras("other-hub", now)[0].camera_id, "cam");
        assert!(doc.hub_cameras("stranger", now).is_empty());
    }

    #[test]
    fn prices_use_the_larger_of_the_apps_and_the_hubs_figures() {
        let low = CameraUsage {
            sub_bps: 100_000,
            ..usage()
        };
        let hub = CameraUsage {
            sub_bps: 2_000_000,
            ..usage()
        };
        let streams = vec![stream(StreamId::Sub, RecordWhat::Continuous, 30)];
        let a = priced(streams.clone(), &low, None);
        let b = priced(streams, &low, Some(&hub));
        assert_eq!(b.usage.sub_bps, 2_000_000);
        assert!(b.price_cents > a.price_cents);
    }
}
