//! Camera time from the hub (ADR 0043; `contracts/hub-api.md` → "Camera
//! time from the hub"): every camera's time zone, summer time and clock kept
//! in step with the hub's zone (Home & Away's `timeZone`), on by default.
//!
//! A pass every few seconds looks at the cameras the hub has. A camera is
//! checked when it comes online (the first time since the hub started, or
//! added, or back after being offline: `settle` later, at most every
//! `spacing`), when the hub's zone changes or the switch goes on (every
//! camera), once a day, and when a `nearest` zone changes its offset. A
//! check reads the camera's time, writes the zone's offset and summer time
//! rule only when they differ (`camstead_core::hub_time::zone_target`), and
//! sets the clock from the hub's when it's more than 30 s off: once more
//! after a zone write that left it off (Reolink reads the clock in the zone
//! it had before the write). One camera at a time, one request at a time,
//! never while another administration change to it runs.
//!
//! The switch and whether the zone was chosen are in `meta` (`hub_time`).
//! A fresh hub's zone is the default `UTC`, never chosen: it doesn't know
//! its zone, so it keeps only the clocks right until the app sends one.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration as StdDuration;

use axum::Json;
use axum::extract::State;
use camstead_core::api::{AuditAction, Camera, CameraStatus};
use camstead_core::driver::DriverError;
use camstead_core::hub_time::{
    CameraTimeSync, HubTime, HubTimePatch, NearestReason, SyncState, ZoneFollow, clock_drift, clock_off, clock_patch, hub_clock_believable,
    zone_target,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::api::{Authed, Body};
use crate::audit::{Actor, on_off};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const META: &str = "hub_time";
/// Who the activity log says wrote a camera's time.
const ACTOR: &str = "Hub time";
/// A call over the camera's slow HTTPS API (`cameras::CAMERA_HTTPS_WAIT`).
const WAIT: StdDuration = StdDuration::from_secs(14);

/// How often and how soon the hub checks (tests shorten them; every time
/// but `tick` is on the injected clock).
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How often the pass looks at the cameras (real time).
    pub tick: StdDuration,
    /// How long after a camera comes online it's checked.
    pub settle: Duration,
    /// At most one check this often for a camera that comes and goes.
    pub spacing: Duration,
    /// A failed or busy check, again after this.
    pub retry: Duration,
    /// Every camera, once in this.
    pub daily: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            tick: StdDuration::from_secs(5),
            settle: Duration::seconds(20),
            spacing: Duration::minutes(5),
            retry: Duration::minutes(10),
            daily: Duration::days(1),
        }
    }
}

/// What `meta` keeps.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    /// `None`: on (the default).
    sync_cameras: Option<bool>,
    /// Someone chose the zone here (so even `UTC` counts).
    zone_chosen: bool,
}

/// One camera, as the hub knows it.
struct Slot {
    sync: CameraTimeSync,
    due: Option<DateTime<Utc>>,
    /// It has been online since the hub started.
    seen_up: bool,
    /// It was offline (or refused the hub) since it was last online.
    was_down: bool,
    /// The last zone that didn't fit it, so the log says so once.
    warned: Option<(String, NearestReason)>,
}

impl Slot {
    fn new(id: &str) -> Self {
        Self {
            sync: CameraTimeSync::new(id, SyncState::Pending),
            due: None,
            seen_up: false,
            was_down: false,
            warned: None,
        }
    }
}

/// What the hub remembers of each camera's time.
pub struct CameraTimes {
    slots: Mutex<HashMap<String, Slot>>,
    wake: Notify,
    timing: Mutex<Timing>,
    /// One pass at a time.
    running: tokio::sync::Mutex<()>,
}

impl Default for CameraTimes {
    fn default() -> Self {
        Self::new()
    }
}

impl CameraTimes {
    pub fn new() -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
            wake: Notify::new(),
            timing: Mutex::new(Timing::default()),
            running: tokio::sync::Mutex::new(()),
        }
    }

    pub fn set_timing(&self, timing: Timing) {
        *self.timing.lock().expect("poisoned") = timing;
        self.wake.notify_one();
    }

    fn timing(&self) -> Timing {
        *self.timing.lock().expect("poisoned")
    }

    /// Every camera at the next pass (a new zone, the switch on).
    pub fn check_all_now(&self, now: DateTime<Utc>) {
        for slot in self.slots.lock().expect("poisoned").values_mut() {
            if slot.sync.state != SyncState::Unsupported {
                slot.due = Some(now);
            }
        }
        self.wake.notify_one();
    }

    fn state_of(&self, id: &str) -> (SyncState, Option<NearestReason>) {
        self.slots
            .lock()
            .expect("poisoned")
            .get(id)
            .map_or((SyncState::Pending, None), |s| (s.sync.state, s.sync.reason))
    }

    fn sync_of(&self, camera: &Camera) -> CameraTimeSync {
        if !camera.capabilities.admin.time {
            return CameraTimeSync::new(&camera.id, SyncState::Unsupported);
        }
        self.slots
            .lock()
            .expect("poisoned")
            .get(&camera.id)
            .map_or_else(|| CameraTimeSync::new(&camera.id, SyncState::Pending), |s| s.sync.clone())
    }

    /// Logs a zone that doesn't fit a camera, once per zone and reason.
    fn warn_once(&self, id: &str, zone: &str, reason: NearestReason, offset: i32) {
        let mut slots = self.slots.lock().expect("poisoned");
        let Some(slot) = slots.get_mut(id) else { return };
        let key = (zone.to_string(), reason);
        if slot.warned.as_ref() != Some(&key) {
            warn!(
                camera = id,
                zone,
                reason = reason.as_str(),
                offset,
                "the camera can't follow this time zone's rules; it gets the zone's offset now, written again when the zone changes"
            );
            slot.warned = Some(key);
        }
    }
}

fn stored(s: &AppState) -> Stored {
    s.store
        .meta(META)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

fn save(s: &AppState, stored: &Stored) -> ApiResult<()> {
    let json = serde_json::to_string(stored).map_err(ApiError::internal)?;
    s.store.set_meta(META, &json)?;
    Ok(())
}

/// Camera time from the hub is on (the default).
pub fn sync_on(s: &AppState) -> bool {
    stored(s).sync_cameras.unwrap_or(true)
}

/// The hub's zone, when it knows it: Home & Away's, unless that's still the
/// default `UTC` nobody chose.
pub fn hub_zone(s: &AppState) -> Option<String> {
    let zone = s.automation().time_zone;
    (zone != "UTC" || stored(s).zone_chosen).then_some(zone)
}

/// `follows` for a camera's time: the hub keeps it in step with its zone.
pub fn follows(s: &AppState, id: &str) -> Option<ZoneFollow> {
    if !sync_on(s) || !s.cameras.get(id).is_ok_and(|c| c.capabilities.admin.time) {
        return None;
    }
    let time_zone = hub_zone(s)?;
    let (state, reason) = s.camera_time.state_of(id);
    Some(ZoneFollow {
        time_zone,
        state: if state == SyncState::NoZone { SyncState::Pending } else { state },
        reason,
    })
}

/// Home & Away's zone changed (`PUT /v1/mode/automation`): every camera is
/// checked now.
pub fn zone_changed(s: &AppState) {
    if sync_on(s) {
        s.camera_time.check_all_now(s.clock.now());
    }
}

pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        loop {
            let tick = state.camera_time.timing().tick;
            tokio::select! {
                () = tokio::time::sleep(tick) => {}
                () = state.camera_time.wake.notified() => {}
            }
            run_due(&state).await;
        }
    });
}

/// One pass: notes cameras that came online, then checks every camera
/// that's due, one at a time.
pub async fn run_due(s: &AppState) {
    let _one = s.camera_time.running.lock().await;
    if !sync_on(s) {
        return;
    }
    let timing = s.camera_time.timing();
    let now = s.clock.now();
    let cameras = s.cameras.list();
    let due: Vec<String> = {
        let mut slots = s.camera_time.slots.lock().expect("poisoned");
        slots.retain(|id, _| cameras.iter().any(|c| c.id == *id));
        let mut due = vec![];
        for c in &cameras {
            let slot = slots.entry(c.id.clone()).or_insert_with(|| Slot::new(&c.id));
            if !c.capabilities.admin.time {
                slot.sync = CameraTimeSync::new(&c.id, SyncState::Unsupported);
                slot.due = None;
                continue;
            }
            if slot.sync.state == SyncState::Unsupported {
                slot.sync = CameraTimeSync::new(&c.id, SyncState::Pending);
            }
            match c.status {
                CameraStatus::Online | CameraStatus::Privacy => {
                    if !slot.seen_up || slot.was_down {
                        let spaced = slot.sync.checked_at.map_or(now, |at| at + timing.spacing);
                        let at = (now + timing.settle).max(spaced);
                        slot.due = Some(slot.due.map_or(at, |d| d.min(at)));
                    }
                    slot.seen_up = true;
                    slot.was_down = false;
                    if slot.due.is_some_and(|d| d <= now) {
                        due.push(c.id.clone());
                    }
                }
                CameraStatus::Offline | CameraStatus::AuthFailed => slot.was_down = true,
                CameraStatus::Connecting => {}
            }
        }
        due.sort();
        due
    };
    for id in due {
        check(s, &id).await;
    }
}

/// What one check found.
struct Checked {
    state: SyncState,
    reason: Option<NearestReason>,
    changed: bool,
    next: DateTime<Utc>,
}

fn audit(s: &AppState, id: &str, detail: &str) {
    let (cid, cname) = s.camera_subject(id);
    s.audit(Actor::Hub(ACTOR), AuditAction::CameraSettings, Some((&cid, &cname)), Some(detail));
}

async fn within<T>(wait: StdDuration, call: impl std::future::Future<Output = Result<T, DriverError>>) -> ApiResult<T> {
    tokio::time::timeout(wait, call)
        .await
        .map_err(|_| ApiError::conflict("camera_offline", "the camera's time didn't answer in time"))?
        .map_err(ApiError::from)
}

async fn check(s: &AppState, id: &str) {
    let timing = s.camera_time.timing();
    let result = check_once(s, id).await;
    let now = s.clock.now();
    let mut slots = s.camera_time.slots.lock().expect("poisoned");
    let Some(slot) = slots.get_mut(id) else { return };
    match result {
        Ok(c) => {
            slot.sync.state = c.state;
            slot.sync.reason = c.reason;
            slot.sync.error = None;
            slot.sync.checked_at = Some(now);
            if c.changed {
                slot.sync.changed_at = Some(now);
            }
            slot.sync.next_check_at = Some(c.next);
            slot.due = Some(c.next);
        }
        Err(e) if e.code == "unsupported" => {
            slot.sync = CameraTimeSync::new(id, SyncState::Unsupported);
            slot.due = None;
        }
        // Another change to it is running: later, as it was.
        Err(e) if e.code == "busy" => {
            slot.due = Some(now + timing.retry);
            slot.sync.next_check_at = slot.due;
        }
        Err(e) => {
            warn!(camera = id, code = e.code, "camera time check failed: {}", e.message);
            slot.sync.state = SyncState::Failed;
            slot.sync.reason = None;
            slot.sync.error = Some(e.code.to_string());
            slot.sync.checked_at = Some(now);
            slot.sync.next_check_at = Some(now + timing.retry);
            slot.due = slot.sync.next_check_at;
        }
    }
}

async fn check_once(s: &AppState, id: &str) -> ApiResult<Checked> {
    let timing = s.camera_time.timing();
    let driver = s.cameras.admin_driver(id, "time settings", |a| a.time)?;
    let _busy = s.admin.busy(id)?;
    let from = s.clock.now();
    let mut camera = within(WAIT, driver.camera_time()).await?;
    let (mut read_from, mut read_to) = (from, s.clock.now());
    let zone = hub_zone(s);
    let mut changed = false;
    let mut target = None;
    if let Some(zone) = &zone {
        let t = zone_target(zone, read_to, &camera)?;
        if let Some(reason) = t.nearest {
            s.camera_time.warn_once(id, zone, reason, t.utc_offset_minutes);
        }
        if !t.in_step(&camera) {
            let start = s.clock.now();
            // The clock goes with it, in the zone the camera had (the driver).
            camera = within(WAIT * 2, driver.set_camera_time(&t.patch(&camera), start)).await?;
            (read_from, read_to) = (start, s.clock.now());
            changed = true;
            audit(s, id, "timeZone");
            info!(
                camera = id,
                zone,
                offset = t.utc_offset_minutes,
                summer_time = t.dst.is_some(),
                nearest = t.nearest.map(NearestReason::as_str),
                "camera time zone set from the hub's"
            );
        }
        target = Some(t);
    }
    let drift = clock_drift(&camera, read_from, read_to);
    if clock_off(drift) {
        if hub_clock_believable(s.clock.now()) {
            let start = s.clock.now();
            let after = within(WAIT * 2, driver.set_camera_time(&clock_patch(&camera), start)).await?;
            let left = clock_drift(&after, start, s.clock.now());
            changed = true;
            audit(s, id, "timeSync");
            if clock_off(left) {
                warn!(camera = id, drift, left, "the camera's clock is still off after the hub set it");
            } else {
                info!(camera = id, drift, "camera clock set from the hub's");
            }
        } else {
            warn!(
                camera = id,
                drift, "the hub's own clock isn't set yet; the camera's clock is left alone"
            );
        }
    }
    let now = s.clock.now();
    Ok(match target {
        Some(t) => Checked {
            state: if t.nearest.is_some() {
                SyncState::Nearest
            } else {
                SyncState::InStep
            },
            reason: t.nearest,
            changed,
            next: t.next_check(now, timing.daily),
        },
        None => Checked {
            state: SyncState::NoZone,
            reason: None,
            changed,
            next: now + timing.daily,
        },
    })
}

fn view(s: &AppState, auth: &Authed) -> HubTime {
    let on = sync_on(s);
    let cameras = if on {
        let mut list = s.cameras.list();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list.iter()
            .filter(|c| auth.camera(&c.id).is_ok())
            .map(|c| s.camera_time.sync_of(c))
            .collect()
    } else {
        vec![]
    };
    HubTime {
        time_zone: hub_zone(s),
        sync_cameras: on,
        cameras,
    }
}

pub async fn get_hub_time(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<HubTime>> {
    auth.manages()?;
    Ok(Json(view(&s, &auth)))
}

pub async fn put_hub_time(State(s): State<AppState>, auth: Authed, Body(patch): Body<HubTimePatch>) -> ApiResult<Json<HubTime>> {
    auth.owner()?;
    patch.check()?;
    let (zone_before, on_before) = (hub_zone(&s), sync_on(&s));
    let mut st = stored(&s);
    if let Some(zone) = &patch.time_zone {
        let mut automation = s.automation();
        automation.time_zone = zone.trim().to_string();
        s.set_automation(automation).map_err(ApiError::bad_request)?;
        st.zone_chosen = true;
    }
    if let Some(on) = patch.sync_cameras {
        st.sync_cameras = Some(on);
    }
    save(&s, &st)?;
    let (zone_after, on_after) = (hub_zone(&s), sync_on(&s));
    if zone_after != zone_before
        && let Some(z) = &zone_after
    {
        s.audit(Actor::Device(&auth.0), AuditAction::HubTimeChanged, None, Some(z));
        info!(zone = %z, by = %auth.0.name, "hub time zone changed");
    }
    if on_after != on_before {
        s.audit(Actor::Device(&auth.0), AuditAction::HubTimeChanged, None, Some(on_off(on_after)));
        info!(on = on_after, by = %auth.0.name, "camera time from the hub switched");
    }
    if on_after && (zone_after != zone_before || !on_before) {
        s.camera_time.check_all_now(s.clock.now());
    }
    Ok(Json(view(&s, &auth)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_on_until_switched_off() {
        assert!(Stored::default().sync_cameras.unwrap_or(true));
        let off: Stored = serde_json::from_str(r#"{"syncCameras":false}"#).unwrap();
        assert_eq!(off.sync_cameras, Some(false));
        assert!(!off.zone_chosen);
        let chosen: Stored = serde_json::from_str(r#"{"zoneChosen":true}"#).unwrap();
        assert!(chosen.zone_chosen && chosen.sync_cameras.is_none());
    }
}
