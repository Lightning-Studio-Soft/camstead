//! Who may see and do what (ADR 0009, `contracts/hub-api.md` "People").
//!
//! A device's role, scope and guest access become a [`Grant`]: which
//! cameras it sees, and whether a guest is inside their hours right now.
//! Routes check the request's grant (`api::Authed`), WebSockets and the
//! remote channel pass every update through [`Grant::ws_view`], pushes go
//! only where [`Grant::sees`] allows, and live sessions close when a grant
//! stops covering their camera ([`AppState::enforce_access`]).
//!
//! Anything that changes a grant (a role, a scope, a group, a removed
//! camera or device, a guest's hours) calls [`AppState::access_changed`],
//! which long-lived sockets watch to recompute theirs.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::Duration;

use camstead_core::access::{GuestState, guest_state};
use camstead_core::api::{
    Access, CameraPermissions, Detection, Device, DevicePresence, Group, GuestAccess, ModeKind, NotificationSettings, Permissions, Role,
    Scope, WsMessage,
};
use camstead_core::notify::{self, CameraKinds, Ring};
use camstead_store::{DeviceRecord, StoreError};
use chrono::{DateTime, Utc};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::audit::Actor;
use crate::state::AppState;

/// How often guests' hours and end dates are checked.
const GUEST_TICK: Duration = Duration::from_secs(30);
/// The activity log's actor when a guest's end date passes.
pub const GUEST_ENDED: &str = "Guest access ended";
/// Pairing attempts through the rendezvous, per minute (`signaling.md`).
const PAIR_ATTEMPTS_PER_MINUTE: usize = 10;

/// How an alert about an event reaches a device ([`Grant::alert`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alert {
    /// An event's alert, which opens the event.
    Event,
    /// A doorbell ring (ADR 0023), loud or quiet.
    Ring(Ring),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Cameras {
    All,
    Some(HashSet<String>),
}

/// What one device may see right now.
#[derive(Debug, Clone)]
pub struct Grant {
    pub device_id: String,
    pub role: Role,
    cameras: Cameras,
    guest: Option<GuestAccess>,
    state: GuestState,
    /// Live view and history (ADR 0042; both for owners and admins): the
    /// default for cameras without an entry in `camera_permissions`.
    permissions: Permissions,
    /// Cameras whose live view or history differ (ADR 0046; none for owners
    /// and admins).
    camera_permissions: CameraPermissions,
}

impl Grant {
    /// `groups` are the hub's groups; they matter only when the scope names
    /// some ([`Grant::needs_groups`]).
    pub fn new(device: &DeviceRecord, groups: &[Group], now: DateTime<Utc>) -> Self {
        let cameras = if device.role.manages() || device.scope.all {
            Cameras::All
        } else {
            let mut set: HashSet<String> = device.scope.cameras.iter().cloned().collect();
            for g in groups.iter().filter(|g| device.scope.groups.contains(&g.id)) {
                set.extend(g.camera_ids.iter().cloned());
            }
            Cameras::Some(set)
        };
        let mut grant = Self {
            device_id: device.id.clone(),
            role: device.role,
            cameras,
            guest: if device.role == Role::Guest { device.guest.clone() } else { None },
            state: GuestState::Active,
            permissions: effective_permissions(device),
            camera_permissions: effective_camera_permissions(device),
        };
        grant.refresh(now);
        grant
    }

    // ---- share device v2 (2026-10-17, ADR 0042)

    /// The default, for cameras without their own (ADR 0046).
    pub fn permissions(&self) -> Permissions {
        self.permissions
    }

    /// What it may do with `camera_id` (ADR 0046): the camera's own entry,
    /// else the default.
    pub fn permissions_on(&self, camera_id: &str) -> Permissions {
        self.camera_permissions.on(camera_id, self.permissions)
    }

    /// Sees `camera_id` now and may watch it live.
    pub fn watches(&self, camera_id: &str) -> bool {
        self.permissions_on(camera_id).live && self.sees(camera_id)
    }

    /// Sees `camera_id` now and may look back at it.
    pub fn looks_back(&self, camera_id: &str) -> bool {
        self.permissions_on(camera_id).history && self.sees(camera_id)
    }

    /// May look back at every camera in its scope: no camera's entry turns
    /// history off (ADR 0046).
    pub fn history_everywhere(&self) -> bool {
        self.permissions.history
            && self
                .camera_permissions
                .0
                .iter()
                .all(|(camera, p)| p.history || !self.covers(camera))
    }

    /// Whether an alert about `camera_id` reaches it: rings need live view,
    /// other alerts history (they open the event).
    pub fn alerted(&self, camera_id: &str, ring: bool) -> bool {
        if ring {
            self.watches(camera_id)
        } else {
            self.looks_back(camera_id)
        }
    }

    /// Whether a new `kind` event on `camera` may alert this device at `now`
    /// while the home is in `mode`, and how: it sees the camera now
    /// ([`Grant::alerted`]) and has the kind on there then (`settings`: its
    /// switches, quiet hours and snoozes, `camstead_core::notify`; a ring
    /// is quiet in quiet hours, not dropped). Which events of a busy camera
    /// do is `crate::alerting`'s.
    pub fn alert(
        &self,
        settings: &NotificationSettings,
        camera: &CameraKinds,
        kind: Detection,
        mode: Option<ModeKind>,
        now: DateTime<Utc>,
    ) -> Option<Alert> {
        let ring = kind == Detection::Visitor;
        if !self.alerted(&camera.id, ring) {
            return None;
        }
        if ring {
            notify::ring(settings, camera, mode, now).map(Alert::Ring)
        } else {
            notify::hears(settings, camera, kind, mode, now).then_some(Alert::Event)
        }
    }

    /// The same for an alert the event doesn't bring by itself (an
    /// automation's Alert step, a probe), whatever the mode: unless the
    /// device turned the kind off there itself, snoozed the camera or is in
    /// its quiet hours.
    pub fn alert_anyway(
        &self,
        settings: &NotificationSettings,
        camera: &CameraKinds,
        kind: Detection,
        now: DateTime<Utc>,
    ) -> Option<Alert> {
        let ring = kind == Detection::Visitor;
        if !self.alerted(&camera.id, ring) || notify::turned_off(settings, camera, kind) {
            return None;
        }
        if ring {
            Some(Alert::Ring(notify::ring_at(settings, now)))
        } else {
            (!notify::paused(settings, &camera.id, now)).then_some(Alert::Event)
        }
    }

    pub fn needs_groups(device: &DeviceRecord) -> bool {
        !device.role.manages() && !device.scope.all && !device.scope.groups.is_empty()
    }

    /// Re-read a guest's hours at `now` (a long-lived socket's grant).
    pub fn refresh(&mut self, now: DateTime<Utc>) {
        self.state = match (self.role, &self.guest) {
            (Role::Guest, Some(g)) => guest_state(g, now),
            // Never saved that way; closed rather than open.
            (Role::Guest, None) => GuestState::OutsideHours { from: None },
            _ => GuestState::Active,
        };
    }

    pub fn state(&self) -> GuestState {
        self.state
    }

    /// Not a guest outside their hours (or past their end date).
    pub fn active(&self) -> bool {
        self.state == GuestState::Active
    }

    /// `Device.access` and `accessFrom`.
    pub fn access(&self) -> (Access, Option<DateTime<Utc>>) {
        match self.state {
            GuestState::OutsideHours { from } => (Access::OutsideHours, from),
            _ => (Access::Active, None),
        }
    }

    /// In scope, whatever the hours.
    pub fn covers(&self, camera_id: &str) -> bool {
        match &self.cameras {
            Cameras::All => true,
            Cameras::Some(set) => set.contains(camera_id),
        }
    }

    /// In scope and inside the hours: what every camera route asks.
    pub fn sees(&self, camera_id: &str) -> bool {
        self.active() && self.covers(camera_id)
    }

    /// The cameras in scope; None for every camera.
    pub fn camera_ids(&self) -> Option<Vec<String>> {
        match &self.cameras {
            Cameras::All => None,
            Cameras::Some(set) => {
                let mut ids: Vec<String> = set.iter().cloned().collect();
                ids.sort();
                Some(ids)
            }
        }
    }

    /// `GET /v1/groups` for this device: owners and admins get every group;
    /// everyone else the groups with a camera they see, cut down to those.
    pub fn groups_view(&self, groups: Vec<Group>) -> Vec<Group> {
        if self.role.manages() {
            return groups;
        }
        groups
            .into_iter()
            .filter_map(|mut g| {
                g.camera_ids.retain(|c| self.covers(c));
                (!g.camera_ids.is_empty()).then_some(g)
            })
            .collect()
    }

    /// What this device hears of a live update (None: nothing). Whether an
    /// event or a ring alerts it needs its notification settings too, so
    /// their `notify` is false here; [`LiveGrant::view`] decides it.
    pub fn ws_view(&self, msg: &WsMessage) -> Option<WsMessage> {
        let keep = |yes: bool| yes.then(|| msg.clone());
        match msg {
            WsMessage::Ping => keep(true),
            WsMessage::Access { device } => keep(device.id == self.device_id),
            WsMessage::Mode { .. } => keep(self.role.controls()),
            // Access requests (ADR 0107): to those who can answer them.
            WsMessage::PairRequest { .. } | WsMessage::PairRequestClosed { .. } => keep(self.role.manages()),
            // Nothing camera-related outside a guest's hours.
            _ if !self.active() => None,
            WsMessage::Camera { camera } => keep(self.covers(&camera.id)),
            // Events, clips and recordings are history; a ring is answered
            // live (ADR 0042), each on its own camera's (ADR 0046).
            WsMessage::Ring {
                event, camera_name, quiet, ..
            } => self.watches(&event.camera_id).then(|| WsMessage::Ring {
                event: event.clone(),
                camera_name: camera_name.clone(),
                quiet: *quiet,
                notify: false,
            }),
            WsMessage::Event { event, .. } => self.looks_back(&event.camera_id).then(|| WsMessage::Event {
                event: event.clone(),
                notify: false,
            }),
            WsMessage::Clip { clip } => keep(self.looks_back(&clip.camera_id)),
            WsMessage::RecordingStopped { camera_id, .. } => keep(self.looks_back(camera_id)),
            WsMessage::ClipDeleted { camera_id, .. } => match camera_id {
                Some(c) => keep(self.looks_back(c)),
                None => keep(self.cameras == Cameras::All && self.history_everywhere()),
            },
            WsMessage::Groups { groups } => Some(WsMessage::Groups {
                groups: self.groups_view(groups.clone()),
            }),
        }
    }
}

/// What a device may do (ADR 0042): owners and admins everything, whatever
/// was stored before they became one.
pub fn effective_permissions(device: &DeviceRecord) -> Permissions {
    if device.role.manages() {
        Permissions::FULL
    } else {
        device.permissions
    }
}

/// Its cameras' own (ADR 0046): none for owners and admins, whatever was
/// stored before they became one.
pub fn effective_camera_permissions(device: &DeviceRecord) -> CameraPermissions {
    if device.role.manages() {
        CameraPermissions::default()
    } else {
        device.camera_permissions.clone()
    }
}

/// The device behind a long-lived connection (a WebSocket, the remote
/// channel's updates) was removed: close it.
#[derive(Debug)]
pub struct Gone;

/// A long-lived connection's grant. It is re-read only after something
/// changed access ([`AppState::access_changed`]), so filtering an update
/// costs no database read; a guest's hours are re-checked on each update.
pub struct LiveGrant {
    state: AppState,
    grant: Grant,
    updates: watch::Receiver<u64>,
}

impl LiveGrant {
    /// None when the device isn't paired (any more).
    pub fn open(state: &AppState, device_id: &str) -> Option<Self> {
        // Subscribe first: a change while reading is seen next time.
        let updates = state.access_updates();
        let device = state.store.device(device_id).ok()??;
        let grant = state.grant(&device).ok()?;
        Some(Self {
            state: state.clone(),
            grant,
            updates,
        })
    }

    fn reload(&mut self) -> Result<(), Gone> {
        self.updates.mark_unchanged();
        match self.state.store.device(&self.grant.device_id) {
            Ok(Some(d)) => {
                if let Ok(g) = self.state.grant(&d) {
                    self.grant = g;
                }
                Ok(())
            }
            Ok(None) => Err(Gone),
            // Keep the last grant rather than drop the socket.
            Err(_) => Ok(()),
        }
    }

    /// What the device hears of `msg` under its current grant.
    pub fn view(&mut self, msg: &WsMessage) -> Result<Option<WsMessage>, Gone> {
        if self.updates.has_changed().unwrap_or(false) {
            self.reload()?;
        }
        let now = self.state.clock.now();
        self.grant.refresh(now);
        let Some(view) = self.grant.ws_view(msg) else {
            return Ok(None);
        };
        Ok(match (view, msg) {
            // A ring follows what this device asked to hear (its
            // notification settings, read now: rings are rare, settings
            // change without an access change).
            (WsMessage::Ring { event, camera_name, .. }, WsMessage::Ring { notify, .. }) => {
                let Some(settings) = self.notifications() else {
                    return Ok(None);
                };
                // A ring is a doorbell's visitor (ADR 0023).
                let camera = self.state.cameras.alert_kinds(&event.camera_id);
                let mode = Some(self.state.mode().mode);
                match self.grant.alert(&settings, &camera, Detection::Visitor, mode, now) {
                    Some(Alert::Ring(ring)) => Some(WsMessage::Ring {
                        event,
                        camera_name,
                        quiet: ring == Ring::Quiet,
                        notify: *notify,
                    }),
                    _ => None,
                }
            }
            // A new event that alerts some device (ADR 0109): this one when
            // it's among those decided on, as for its pushes
            // (`crate::alerting`); an event nobody decided on, by its
            // settings and the home's mode now.
            (WsMessage::Event { event, .. }, WsMessage::Event { notify: true, .. }) => {
                let notify = match self.state.cameras.alerting().told(&event.id) {
                    Some(told) => told.devices.contains(&self.grant.device_id),
                    None => {
                        let camera = self.state.cameras.alert_kinds(&event.camera_id);
                        let mode = Some(self.state.mode().mode);
                        self.notifications()
                            .is_some_and(|s| self.grant.alert(&s, &camera, event.kind, mode, now).is_some())
                    }
                };
                Some(WsMessage::Event { event, notify })
            }
            (view, _) => Some(view),
        })
    }

    /// The device's notification settings now (None: it can't be read).
    fn notifications(&self) -> Option<NotificationSettings> {
        self.state
            .store
            .device(&self.grant.device_id)
            .ok()
            .flatten()
            .map(|d| d.notifications)
    }

    /// Wait for a change to access and apply it.
    pub async fn changed(&mut self) -> Result<(), Gone> {
        if self.updates.changed().await.is_err() {
            return Err(Gone);
        }
        self.reload()
    }
}

/// Shared state behind grants: a generation sockets watch, the guests'
/// last state, the remote sessions per device and the pairing rate limit.
pub struct AccessState {
    generation: watch::Sender<u64>,
    /// Guests' last state (true: inside their hours), to notice changes.
    guests: Mutex<HashMap<String, bool>>,
    /// Remote session id → device id.
    remote: Mutex<HashMap<String, String>>,
    pair_attempts: Mutex<VecDeque<DateTime<Utc>>>,
    /// Rejoins as owner from the home network (`crate::account`).
    rejoin_attempts: Mutex<VecDeque<DateTime<Utc>>>,
    /// Bumped whenever an access request changes (ADR 0107): long polls
    /// wake on it (`crate::pair_requests`).
    pair_requests: watch::Sender<u64>,
    /// Each device's recent calls of a limited kind ([`DeviceLimit`]).
    device_tries: Mutex<HashMap<(DeviceLimit, String), Tries>>,
}

/// When a device made its recent calls of one kind.
type Tries = VecDeque<DateTime<Utc>>;

/// Calls each device may make only so often.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceLimit {
    /// `GET /v1/events/search`: 20 a minute.
    Search,
    /// `POST /v1/devices/current/push/test`: one in 20 seconds.
    PushTest,
}

impl DeviceLimit {
    /// How many in how many seconds.
    fn allowance(self) -> (usize, i64) {
        match self {
            DeviceLimit::Search => (20, 60),
            DeviceLimit::PushTest => (1, 20),
        }
    }
}

impl Default for AccessState {
    fn default() -> Self {
        Self {
            generation: watch::Sender::new(0),
            guests: Mutex::default(),
            remote: Mutex::default(),
            pair_attempts: Mutex::default(),
            rejoin_attempts: Mutex::default(),
            pair_requests: watch::Sender::new(0),
            device_tries: Mutex::default(),
        }
    }
}

/// At most `PAIR_ATTEMPTS_PER_MINUTE` in any minute; counts this one when
/// allowed.
fn attempt(seen: &Mutex<VecDeque<DateTime<Utc>>>, now: DateTime<Utc>) -> bool {
    let mut seen = seen.lock().expect("poisoned");
    while seen.front().is_some_and(|t| (now - *t).num_seconds() >= 60) {
        seen.pop_front();
    }
    if seen.len() >= PAIR_ATTEMPTS_PER_MINUTE {
        return false;
    }
    seen.push_back(now);
    true
}

impl AccessState {
    /// At most 10 attempts in any minute; counts this one when allowed.
    pub fn pair_attempt(&self, now: DateTime<Utc>) -> bool {
        attempt(&self.pair_attempts, now)
    }

    /// Rejoining as owner: 10 attempts a minute (`contracts/homes.md` §2).
    pub fn rejoin_attempt(&self, now: DateTime<Utc>) -> bool {
        attempt(&self.rejoin_attempts, now)
    }

    /// Whether `device` may make a `limit`ed call now; counts it when so.
    pub fn device_attempt(&self, limit: DeviceLimit, device: &str, now: DateTime<Utc>) -> bool {
        let (most, _) = limit.allowance();
        let mut tries = self.device_tries.lock().expect("poisoned");
        // Forget what's past its window, everyone's (the map stays small).
        tries.retain(|(l, _), seen| {
            let window = l.allowance().1;
            while seen.front().is_some_and(|t| (now - *t).num_seconds() >= window) {
                seen.pop_front();
            }
            !seen.is_empty()
        });
        let seen = tries.entry((limit, device.to_string())).or_default();
        if seen.len() >= most {
            return false;
        }
        seen.push_back(now);
        true
    }

    /// An access request changed: wake the phones waiting on one.
    pub fn pair_requests_changed(&self) {
        self.pair_requests.send_modify(|g| *g = g.wrapping_add(1));
    }

    pub fn pair_request_updates(&self) -> watch::Receiver<u64> {
        self.pair_requests.subscribe()
    }
}

impl AppState {
    /// A device's grant now.
    pub fn grant(&self, device: &DeviceRecord) -> Result<Grant, StoreError> {
        let groups = if Grant::needs_groups(device) {
            self.store.groups()?
        } else {
            Vec::new()
        };
        Ok(Grant::new(device, &groups, self.clock.now()))
    }

    /// Something that changes grants happened: sockets recompute theirs.
    pub fn access_changed(&self) {
        self.access.generation.send_modify(|g| *g = g.wrapping_add(1));
    }

    pub fn access_updates(&self) -> watch::Receiver<u64> {
        self.access.generation.subscribe()
    }

    /// The `Device` the API shows for a paired device.
    pub fn device_view(&self, d: &DeviceRecord, current: bool, presence: Option<DevicePresence>) -> Device {
        let (access, access_from) = Grant::new(d, &[], self.clock.now()).access();
        Device {
            id: d.id.clone(),
            name: d.name.clone(),
            platform: d.platform,
            role: d.role,
            paired_at: d.paired_at,
            last_seen_at: d.last_seen_at,
            current,
            presence,
            scope: if d.role.manages() { Scope::everything() } else { d.scope.clone() },
            guest: if d.role == Role::Guest { d.guest.clone() } else { None },
            access,
            access_from,
            permissions: effective_permissions(d),
            watching: self.watching(&d.id),
            camera_permissions: effective_camera_permissions(d),
        }
    }

    /// The cameras `device_id` has live sessions on now, sorted (ADR 0042).
    pub fn watching(&self, device_id: &str) -> Vec<String> {
        let mut cameras: Vec<String> = self
            .live
            .lock()
            .expect("poisoned")
            .values()
            .filter(|l| l.device_id == device_id)
            .map(|l| l.camera_id.clone())
            .collect();
        cameras.sort();
        cameras.dedup();
        cameras
    }

    /// Tell a device its role, scope or access changed (`access` message).
    pub fn announce_access(&self, device_id: &str) {
        if let Ok(Some(d)) = self.store.device(device_id) {
            let presence = self.presences().into_iter().find(|(id, _)| *id == d.id).map(|(_, p)| p);
            let device = self.device_view(&d, true, presence);
            let _ = self.ws.send(WsMessage::Access { device: Box::new(device) });
        }
    }

    /// The groups changed: every socket gets its own view of them.
    pub fn announce_groups(&self) {
        match self.store.groups() {
            Ok(groups) => {
                let _ = self.ws.send(WsMessage::Groups { groups });
            }
            Err(e) => warn!("reading groups: {e}"),
        }
    }

    /// Close every live session (and its talk) whose device no longer
    /// sees its camera, or no longer exists.
    pub async fn enforce_access(&self) {
        let sessions: Vec<(String, String, String)> = self
            .live
            .lock()
            .expect("poisoned")
            .iter()
            .filter(|(_, l)| l.device_id != crate::dev::DEV_DEVICE)
            .map(|(id, l)| (id.clone(), l.device_id.clone(), l.camera_id.clone()))
            .collect();
        if sessions.is_empty() {
            return;
        }
        let groups = match self.store.groups() {
            Ok(g) => g,
            Err(e) => return warn!("reading groups: {e}"),
        };
        let now = self.clock.now();
        let mut grants: HashMap<String, Option<Grant>> = HashMap::new();
        for (session, device, camera) in sessions {
            if !grants.contains_key(&device) {
                match self.store.device(&device) {
                    Ok(d) => grants.insert(device.clone(), d.map(|d| Grant::new(&d, &groups, now))),
                    // Unsure: leave it open rather than flap.
                    Err(_) => continue,
                };
            }
            if grants[&device].as_ref().is_some_and(|g| g.watches(&camera)) {
                continue;
            }
            self.live.lock().expect("poisoned").remove(&session);
            self.talk.stop(&session).await;
            self.engine.close_viewer(&session).await;
            info!(session, device, camera, "live session closed: no longer allowed");
        }
    }

    /// Remove a paired device: its WebSockets, remote sessions and live
    /// sessions close at once. False when there was no such device.
    pub async fn remove_device(&self, id: &str, actor: Actor<'_>) -> Result<bool, StoreError> {
        let Some(device) = self.store.device(id)? else {
            return Ok(false);
        };
        let account = self.store.device_account(id)?;
        if !self.store.delete_device(id)? {
            return Ok(false);
        }
        // Its account's last phone: the cloud forgets the account too.
        if let Some(a) = account
            && !self.store.device_accounts()?.contains(&a)
        {
            crate::account::changed(self);
        }
        self.access.guests.lock().expect("poisoned").remove(id);
        self.audit(
            actor,
            camstead_core::api::AuditAction::DeviceRemoved,
            Some((id, &device.name)),
            None,
        );
        info!(device = id, "device removed");
        self.access_changed();
        let remote: Vec<String> = self
            .access
            .remote
            .lock()
            .expect("poisoned")
            .iter()
            .filter(|(_, d)| d.as_str() == id)
            .map(|(s, _)| s.clone())
            .collect();
        for session in remote {
            self.engine.close_viewer(&session).await;
        }
        self.enforce_access().await;
        // Its presence went with it; the household may have changed.
        if let Err(e) = self.apply_automation(None) {
            warn!("mode automation: {e}");
        }
        Ok(true)
    }

    pub fn remote_opened(&self, session_id: &str, device_id: &str) {
        self.access
            .remote
            .lock()
            .expect("poisoned")
            .insert(session_id.to_string(), device_id.to_string());
    }

    pub fn remote_closed(&self, session_id: &str) {
        self.access.remote.lock().expect("poisoned").remove(session_id);
    }

    /// Remove guests past their end date, and act on hours that started or
    /// ended: live sessions close, sockets recompute, the guest hears an
    /// `access` message.
    pub async fn check_guests(&self) {
        let devices = match self.store.devices() {
            Ok(d) => d,
            Err(e) => return warn!("reading devices: {e}"),
        };
        let now = self.clock.now();
        let mut changed = Vec::new();
        let mut someone_outside = false;
        for d in devices.iter().filter(|d| d.role == Role::Guest) {
            let state = Grant::new(d, &[], now).state();
            if state == GuestState::Ended {
                if let Err(e) = self.remove_device(&d.id, Actor::Hub(GUEST_ENDED)).await {
                    warn!(device = d.id, "removing a guest: {e}");
                }
                continue;
            }
            let active = state == GuestState::Active;
            someone_outside |= !active;
            let before = self.access.guests.lock().expect("poisoned").insert(d.id.clone(), active);
            if before.is_some_and(|b| b != active) {
                info!(device = d.id, active, "guest hours changed");
                changed.push(d.id.clone());
            }
        }
        self.access
            .guests
            .lock()
            .expect("poisoned")
            .retain(|id, _| devices.iter().any(|d| d.id == *id && d.role == Role::Guest));
        if !changed.is_empty() {
            self.access_changed();
            for id in &changed {
                self.announce_access(id);
            }
        }
        // Also when a guest was first seen outside their hours (paired, or
        // the hub restarted, since the last check).
        if !changed.is_empty() || someone_outside {
            self.enforce_access().await;
        }
        // Access requests past their time (ADR 0107).
        crate::pair_requests::tend(self);
    }
}

/// Check guests every 30 s (end dates and hours; minute precision).
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(GUEST_TICK);
        loop {
            tick.tick().await;
            state.check_guests().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_core::api::{Camera, Clip, Event, Mode, ModeKind, PairRequestInfo, PairRequestState, Platform};

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn each_device_has_its_own_allowance_per_kind() {
        let a = AccessState::default();
        let at = t("2026-12-10T12:00:00Z");
        for _ in 0..20 {
            assert!(a.device_attempt(DeviceLimit::Search, "d1", at));
        }
        assert!(!a.device_attempt(DeviceLimit::Search, "d1", at));
        // Another device, another kind: their own.
        assert!(a.device_attempt(DeviceLimit::Search, "d2", at));
        assert!(a.device_attempt(DeviceLimit::PushTest, "d1", at));
        assert!(!a.device_attempt(DeviceLimit::PushTest, "d1", at + chrono::TimeDelta::seconds(19)));
        assert!(a.device_attempt(DeviceLimit::PushTest, "d1", at + chrono::TimeDelta::seconds(20)));
        // A minute on, searches again; what's done is forgotten.
        let later = at + chrono::TimeDelta::seconds(60);
        assert!(a.device_attempt(DeviceLimit::Search, "d1", later));
        assert_eq!(a.device_tries.lock().unwrap().len(), 1, "only d1's new search");
    }

    fn device(role: Role, scope: Scope, guest: Option<GuestAccess>) -> DeviceRecord {
        DeviceRecord {
            id: "d1".into(),
            name: "Phone".into(),
            platform: Platform::Android,
            role,
            public_key: None,
            push: None,
            paired_at: t("2026-10-01T00:00:00Z"),
            last_seen_at: None,
            scope,
            guest,
            notifications: Default::default(),
            permissions: Default::default(),
            camera_permissions: Default::default(),
        }
    }

    fn scope(groups: &[&str], cameras: &[&str]) -> Scope {
        Scope {
            all: false,
            groups: groups.iter().map(|s| s.to_string()).collect(),
            cameras: cameras.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn groups() -> Vec<Group> {
        vec![
            Group {
                id: "g1".into(),
                name: "Outside".into(),
                camera_ids: vec!["front".into(), "garden".into()],
            },
            Group {
                id: "g2".into(),
                name: "Inside".into(),
                camera_ids: vec!["kitchen".into()],
            },
            Group {
                id: "g3".into(),
                name: "Empty".into(),
                camera_ids: vec![],
            },
        ]
    }

    fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
        let path = format!("{}/../../../contracts/fixtures/hub/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn scopes_resolve_groups_and_cameras() {
        let now = t("2026-10-09T12:00:00Z");
        let viewer = Grant::new(&device(Role::Viewer, scope(&["g1"], &["kitchen"]), None), &groups(), now);
        assert!(viewer.sees("front") && viewer.sees("garden") && viewer.sees("kitchen"));
        assert!(!viewer.sees("garage"));
        assert_eq!(viewer.camera_ids().unwrap(), ["front", "garden", "kitchen"]);
        // Owners and admins always see everything, whatever was stored.
        for role in [Role::Owner, Role::Admin] {
            let g = Grant::new(&device(role, scope(&[], &[]), None), &groups(), now);
            assert!(g.sees("garage") && g.camera_ids().is_none());
        }
        let nothing = Grant::new(&device(Role::Member, scope(&["gone"], &[]), None), &groups(), now);
        assert_eq!(nothing.camera_ids().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn groups_are_cut_to_what_a_device_sees() {
        let now = t("2026-10-09T12:00:00Z");
        let viewer = Grant::new(&device(Role::Viewer, scope(&[], &["garden"]), None), &groups(), now);
        let view = viewer.groups_view(groups());
        assert_eq!(view.len(), 1);
        assert_eq!(
            (view[0].id.as_str(), view[0].camera_ids.clone()),
            ("g1", vec!["garden".to_string()])
        );
        let member = Grant::new(&device(Role::Member, Scope::everything(), None), &groups(), now);
        assert_eq!(member.groups_view(groups()).len(), 2, "no empty groups for members");
        let admin = Grant::new(&device(Role::Admin, Scope::everything(), None), &groups(), now);
        assert_eq!(admin.groups_view(groups()), groups(), "admins get every group");
    }

    /// Access requests (ADR 0107) reach only those who can answer them.
    #[test]
    fn only_owners_and_admins_hear_of_access_requests() {
        let now = t("2026-10-26T10:00:00Z");
        let asked = WsMessage::PairRequest {
            request: PairRequestInfo {
                id: "r1".into(),
                device_name: "Pixel 9".into(),
                platform: Platform::Android,
                requested_at: now,
                expires_at: t("2026-10-27T10:00:00Z"),
                away: false,
            },
        };
        let closed = WsMessage::PairRequestClosed {
            request_id: "r1".into(),
            state: PairRequestState::Denied,
        };
        for (role, hears) in [
            (Role::Owner, true),
            (Role::Admin, true),
            (Role::Member, false),
            (Role::Viewer, false),
        ] {
            let g = Grant::new(&device(role, Scope::everything(), None), &groups(), now);
            assert_eq!(g.ws_view(&asked).is_some(), hears, "{role:?}");
            assert_eq!(g.ws_view(&closed).is_some(), hears, "{role:?}");
        }
    }

    #[test]
    fn guests_outside_hours_hear_nothing_about_cameras() {
        let guest = GuestAccess {
            until: t("2026-12-31T00:00:00Z"),
            hours: Some(camstead_core::api::GuestHours {
                days: vec![camstead_core::api::Weekday::Fri],
                start: "09:00".into(),
                end: "17:00".into(),
                time_zone: "UTC".into(),
            }),
        };
        let d = device(Role::Guest, scope(&[], &["front"]), Some(guest));
        let mut g = Grant::new(&d, &groups(), t("2026-10-09T12:00:00Z")); // Friday noon
        let mut camera: Camera = fixture("camera.json");
        camera.id = "front".into();
        let msg = WsMessage::Camera { camera: Box::new(camera) };
        assert!(g.active() && g.ws_view(&msg).is_some());
        g.refresh(t("2026-10-09T18:00:00Z"));
        assert_eq!(g.access(), (Access::OutsideHours, Some(t("2026-10-16T09:00:00Z"))), "next Friday");
        assert!(!g.sees("front"));
        assert!(g.ws_view(&msg).is_none());
        assert!(g.ws_view(&WsMessage::Ping).is_some());
        g.refresh(t("2026-12-31T00:00:00Z"));
        assert_eq!(g.state(), GuestState::Ended);
    }

    #[test]
    fn live_updates_follow_the_scope() {
        let now = t("2026-10-09T12:00:00Z");
        let viewer = Grant::new(&device(Role::Viewer, scope(&["g2"], &[]), None), &groups(), now);
        let mut event: Event = fixture("event.json");
        event.camera_id = "kitchen".into();
        assert!(
            viewer
                .ws_view(&WsMessage::Event {
                    event: event.clone(),
                    notify: false
                })
                .is_some()
        );
        event.camera_id = "front".into();
        assert!(viewer.ws_view(&WsMessage::Event { event, notify: false }).is_none());
        let mut clip: Clip = fixture("clip.json");
        clip.camera_id = "front".into();
        assert!(viewer.ws_view(&WsMessage::Clip { clip }).is_none());
        let deleted = |camera: Option<&str>| WsMessage::ClipDeleted {
            clip_id: "c".into(),
            camera_id: camera.map(str::to_string),
        };
        assert!(viewer.ws_view(&deleted(Some("kitchen"))).is_some());
        assert!(viewer.ws_view(&deleted(Some("front"))).is_none());
        assert!(viewer.ws_view(&deleted(None)).is_none(), "unknown camera: only for everything");
        let mode = WsMessage::Mode {
            mode: Mode {
                mode: ModeKind::Away,
                since: now,
                changed_by: None,
            },
        };
        assert!(viewer.ws_view(&mode).is_none(), "viewers don't see Home/Away");
        let member = Grant::new(&device(Role::Member, scope(&["g2"], &[]), None), &groups(), now);
        assert!(member.ws_view(&mode).is_some());
        match viewer.ws_view(&WsMessage::Groups { groups: groups() }) {
            Some(WsMessage::Groups { groups }) => assert_eq!(groups.len(), 1),
            other => panic!("{other:?}"),
        }
        let mut other: Device = fixture("device.json");
        other.id = "someone-else".into();
        assert!(
            viewer
                .ws_view(&WsMessage::Access {
                    device: Box::new(other.clone())
                })
                .is_none()
        );
        other.id = "d1".into();
        assert!(viewer.ws_view(&WsMessage::Access { device: Box::new(other) }).is_some());
    }

    #[test]
    fn live_and_history_split_what_a_device_hears() {
        let now = t("2026-10-17T12:00:00Z");
        let with = |role: Role, live: bool, history: bool| {
            let mut d = device(role, scope(&[], &["front"]), None);
            d.permissions = Permissions { live, history };
            Grant::new(&d, &groups(), now)
        };
        let mut event: Event = fixture("event.json");
        event.camera_id = "front".into();
        let ring = WsMessage::Ring {
            event: event.clone(),
            camera_name: "Front".into(),
            quiet: false,
            notify: false,
        };
        let ev = WsMessage::Event { event, notify: false };
        let mut clip: Clip = fixture("clip.json");
        clip.camera_id = "front".into();
        let clip = WsMessage::Clip { clip };
        let stopped = WsMessage::RecordingStopped {
            camera_id: "front".into(),
            clip_id: "c".into(),
            reason: camstead_core::api::RecordingStopReason::TimeLimit,
        };
        let mut camera: Camera = fixture("camera.json");
        camera.id = "front".into();
        let cam = WsMessage::Camera { camera: Box::new(camera) };

        let live_only = with(Role::Viewer, true, false);
        assert!(live_only.ws_view(&ring).is_some() && live_only.ws_view(&cam).is_some());
        for m in [&ev, &clip, &stopped] {
            assert!(live_only.ws_view(m).is_none(), "{m:?}");
        }
        assert!(live_only.ws_view(&WsMessage::Groups { groups: groups() }).is_some());
        assert!(live_only.watches("front") && !live_only.looks_back("front"));
        assert!(live_only.alerted("front", true) && !live_only.alerted("front", false));
        assert!(!live_only.watches("garage"), "the scope still applies");

        let history_only = with(Role::Member, false, true);
        assert!(history_only.ws_view(&ring).is_none());
        for m in [&ev, &clip, &stopped, &cam] {
            assert!(history_only.ws_view(m).is_some(), "{m:?}");
        }
        assert!(!history_only.alerted("front", true) && history_only.alerted("front", false));

        // Owners and admins: both, whatever is stored.
        for role in [Role::Owner, Role::Admin] {
            let g = with(role, false, false);
            assert_eq!(g.permissions(), Permissions::FULL);
            assert!(g.watches("anything") && g.looks_back("anything"));
        }
    }

    // ---- per-camera permissions (2026-10-18, ADR 0046)

    #[test]
    fn each_camera_can_have_its_own_live_view_and_history() {
        let now = t("2026-10-18T12:00:00Z");
        let (live_only, history_only) = (
            Permissions {
                live: true,
                history: false,
            },
            Permissions {
                live: false,
                history: true,
            },
        );
        // Porch: both (the default); garden: history only; the group's
        // kitchen: live only; garage: outside the scope.
        let mut d = device(Role::Viewer, scope(&["g2"], &["front", "garden"]), None);
        d.camera_permissions = CameraPermissions(
            [
                ("garden".to_string(), history_only),
                ("kitchen".to_string(), live_only),
                ("garage".to_string(), live_only),
            ]
            .into(),
        );
        let g = Grant::new(&d, &groups(), now);
        assert!(g.watches("front") && g.looks_back("front"), "the default");
        assert!(!g.watches("garden") && g.looks_back("garden"));
        assert!(g.watches("kitchen") && !g.looks_back("kitchen"));
        assert!(!g.watches("garage") && !g.looks_back("garage"), "an entry doesn't widen the scope");
        assert!(!g.history_everywhere());
        assert!(g.alerted("garden", false) && !g.alerted("garden", true));
        assert!(g.alerted("kitchen", true) && !g.alerted("kitchen", false));

        let on = |camera: &str| {
            let mut event: Event = fixture("event.json");
            event.camera_id = camera.into();
            event
        };
        let ring = |camera: &str| WsMessage::Ring {
            event: on(camera),
            camera_name: "Cam".into(),
            quiet: false,
            notify: false,
        };
        let deleted = |camera: Option<&str>| WsMessage::ClipDeleted {
            clip_id: "c".into(),
            camera_id: camera.map(str::to_string),
        };
        assert!(
            g.ws_view(&WsMessage::Event {
                event: on("front"),
                notify: false
            })
            .is_some()
        );
        assert!(
            g.ws_view(&WsMessage::Event {
                event: on("garden"),
                notify: false
            })
            .is_some()
        );
        assert!(
            g.ws_view(&WsMessage::Event {
                event: on("kitchen"),
                notify: false
            })
            .is_none()
        );
        assert!(g.ws_view(&deleted(Some("kitchen"))).is_none());
        assert!(g.ws_view(&deleted(Some("garden"))).is_some());
        assert!(g.ws_view(&ring("kitchen")).is_some() && g.ws_view(&ring("garden")).is_none());
        let stopped = WsMessage::RecordingStopped {
            camera_id: "kitchen".into(),
            clip_id: "c".into(),
            reason: camstead_core::api::RecordingStopReason::TimeLimit,
        };
        assert!(g.ws_view(&stopped).is_none());

        // Every camera, history off on one: a clip of an unknown camera is
        // no longer for it.
        let mut all = device(Role::Member, Scope::everything(), None);
        all.camera_permissions = CameraPermissions([("garden".to_string(), live_only)].into());
        let g = Grant::new(&all, &groups(), now);
        assert!(!g.history_everywhere() && g.ws_view(&deleted(None)).is_none());
        assert!(g.looks_back("a-camera-added-later") && g.watches("a-camera-added-later"));
        // With the default off, a camera's own entry still turns it on.
        all.permissions = live_only;
        all.camera_permissions = CameraPermissions([("garden".to_string(), Permissions::FULL)].into());
        let g = Grant::new(&all, &groups(), now);
        assert!(g.looks_back("garden") && !g.looks_back("front") && !g.looks_back("later"));

        // Owners and admins: no entries, whatever is stored.
        for role in [Role::Owner, Role::Admin] {
            let mut d = device(role, Scope::everything(), None);
            d.camera_permissions = CameraPermissions([("garden".to_string(), live_only)].into());
            let g = Grant::new(&d, &groups(), now);
            assert!(g.looks_back("garden") && g.history_everywhere());
            assert!(effective_camera_permissions(&d).is_empty());
        }
    }

    // ---- desktop alerts from the live updates (2026-10-26, ADR 0109)

    #[test]
    fn an_alert_reaches_a_device_by_its_scope_and_settings_with_or_without_push() {
        let now = t("2026-10-09T12:00:00Z"); // a Friday, noon UTC
        let mut d = device(Role::Member, scope(&[], &["front", "garden"]), None);
        assert!(d.push.is_none(), "a desktop has no push registration");
        let alert = |d: &DeviceRecord, camera: &str, kind: Detection| {
            let camera = CameraKinds::new(camera, [Detection::Motion, Detection::Visitor]);
            Grant::new(d, &groups(), now).alert(&d.notifications, &camera, kind, Some(ModeKind::Away), now)
        };
        assert_eq!(alert(&d, "front", Detection::Person), Some(Alert::Event));
        assert_eq!(alert(&d, "front", Detection::Visitor), Some(Alert::Ring(Ring::Loud)));
        assert_eq!(alert(&d, "kitchen", Detection::Person), None, "outside its scope");

        // Muted kinds and cameras.
        d.notifications.muted_kinds = vec![Detection::Motion];
        d.notifications.muted_cameras = vec!["garden".into()];
        assert_eq!(alert(&d, "front", Detection::Motion), None);
        assert_eq!(alert(&d, "garden", Detection::Person), None);
        assert_eq!(alert(&d, "garden", Detection::Visitor), None, "a muted camera doesn't ring");
        assert_eq!(alert(&d, "front", Detection::Person), Some(Alert::Event));

        // Quiet hours: no event alert, a quiet ring.
        d.notifications.quiet_hours = Some(camstead_core::api::QuietHours {
            days: vec![camstead_core::api::Weekday::Fri],
            start: "09:00".into(),
            end: "17:00".into(),
            time_zone: "UTC".into(),
        });
        assert_eq!(alert(&d, "front", Detection::Person), None);
        assert_eq!(alert(&d, "front", Detection::Visitor), Some(Alert::Ring(Ring::Quiet)));

        // History off: no event alert; live view off: no ring.
        let mut d = device(Role::Viewer, scope(&[], &["front"]), None);
        d.permissions = Permissions {
            live: true,
            history: false,
        };
        assert_eq!(alert(&d, "front", Detection::Person), None);
        assert_eq!(alert(&d, "front", Detection::Visitor), Some(Alert::Ring(Ring::Loud)));
        d.permissions = Permissions {
            live: false,
            history: true,
        };
        assert_eq!(alert(&d, "front", Detection::Visitor), None);
    }

    #[test]
    fn a_grant_alone_never_says_an_update_alerts() {
        let now = t("2026-10-09T12:00:00Z");
        let g = Grant::new(&device(Role::Owner, Scope::everything(), None), &groups(), now);
        let mut event: Event = fixture("event.json");
        event.camera_id = "front".into();
        let marked = WsMessage::Event {
            event: event.clone(),
            notify: true,
        };
        assert_eq!(
            g.ws_view(&marked),
            Some(WsMessage::Event {
                event: event.clone(),
                notify: false
            }),
            "the device's settings decide (LiveGrant::view)"
        );
        let ring = WsMessage::Ring {
            event,
            camera_name: "Front".into(),
            quiet: false,
            notify: true,
        };
        assert!(matches!(g.ws_view(&ring), Some(WsMessage::Ring { notify: false, .. })));
    }

    #[test]
    fn pairing_attempts_are_rate_limited() {
        let s = AccessState::default();
        let now = t("2026-10-09T12:00:00Z");
        for _ in 0..PAIR_ATTEMPTS_PER_MINUTE {
            assert!(s.pair_attempt(now));
        }
        assert!(!s.pair_attempt(now + chrono::Duration::seconds(59)));
        assert!(s.pair_attempt(now + chrono::Duration::seconds(60)));
    }
}
