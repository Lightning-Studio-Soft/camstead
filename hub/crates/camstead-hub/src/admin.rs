//! Camera administration and advanced network over the API
//! (`contracts/hub-api.md` → "Camera administration" and "Advanced
//! network"; ADR 0041):
//!
//! - users: list (owners, admins), add, a new password, delete (the owner);
//!   the hub's own login is never deleted and gets a new password only
//!   through `POST …/secure`;
//! - "Secure this camera": a strong password the hub makes (injected
//!   randomness), set on the camera, checked with a fresh login, then kept.
//!   All or nothing: the new one waits in the store beside the old one
//!   (`pending_password`) until the camera is known to take it; anything
//!   short of that keeps the old one;
//! - time: zone, daylight saving, formats, and the camera's clock from the
//!   hub's (kept in step by `crate::camera_time` while it follows the hub:
//!   then the zone isn't edited here, ADR 0043);
//! - firmware: version, an online check (the camera asks its maker's
//!   servers, only when asked), a file sent with an explicit confirmation;
//! - restart now, and factory reset (the camera then leaves the hub);
//! - network: address, DNS, services, UPnP (off only), the maker's cloud
//!   connection (P2P: the owner's switch, off recommended, ADR 0043).
//!   A new address is a move: the hub follows the camera there, or finds it
//!   again by its MAC and serial, before it changes anything it stores.
//!
//! Owners and admins read; only the owner writes. Passwords pass through to
//! the camera and are never answered back or logged.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use camstead_core::admin::{
    CameraTime, CameraTimePatch, CameraUsers, FactoryResetRequest, Firmware, FirmwareCheck, FirmwareInstall, InstallState, NewCameraUser,
    PasswordRequest, STRONG_LENGTH, check_firmware_file, strong_password, valid_password,
};
use camstead_core::api::{AuditAction, CameraStatus};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError};
use camstead_core::network::{AddressChange, MoveState, NetworkMove, NetworkPatch, NetworkSettings, parse_v4, same_subnet};
use camstead_core::random::Random;
use camstead_core::wifi::{CameraWifi, WifiChangeStatus};
use serde::Deserialize;
use tracing::{info, warn};

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::cameras::Login;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// A call over the camera's slow HTTPS API (`cameras::CAMERA_HTTPS_WAIT`).
pub(crate) const WAIT: Duration = Duration::from_secs(14);
/// A fresh login: Baichuan, the HTTPS handshake, the camera's details.
const LOGIN_WAIT: Duration = Duration::from_secs(30);
/// Sending a firmware file over the camera's HTTPS API, 40 KB at a time.
const UPLOAD_WAIT: Duration = Duration::from_secs(30 * 60);
/// A firmware install the hub hears nothing more of is forgotten.
const INSTALL_FORGOTTEN: chrono::Duration = chrono::Duration::minutes(20);

/// The operating system's randomness (aws-lc), for passwords.
pub struct SystemRandom;

impl Random for SystemRandom {
    fn fill(&self, dest: &mut [u8]) {
        use aws_lc_rs::rand::SecureRandom;
        aws_lc_rs::rand::SystemRandom::new().fill(dest).expect("the system's random source");
    }
}

#[derive(Default)]
struct Memory {
    checks: HashMap<String, FirmwareCheck>,
    /// An install, and the firmware version from before it.
    installs: HashMap<String, (FirmwareInstall, Option<String>)>,
    moves: HashMap<String, NetworkMove>,
    /// Cameras with an administration change running (secure, network,
    /// firmware): one at a time.
    busy: HashSet<String>,
    /// The Wi-Fi each camera had when a switch began (answered while it's
    /// between networks), and the switch (ADR 0045). Never a password.
    wifi: HashMap<String, (CameraWifi, WifiChangeStatus)>,
}

/// What the hub remembers about cameras' administration, and its
/// randomness.
pub struct Admin {
    random: Arc<dyn Random>,
    memory: Mutex<Memory>,
    /// How long, and how often, the hub looks for a camera that moved.
    timing: Mutex<(Duration, Duration)>,
    /// How long a camera takes to leave its network and join another
    /// before the hub looks for it (ADR 0045).
    wifi_settle: Mutex<Duration>,
}

/// One change at a time per camera; the slot frees itself when dropped.
pub struct Busy {
    admin: Arc<Admin>,
    id: String,
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.admin.memory.lock().expect("poisoned").busy.remove(&self.id);
    }
}

impl Admin {
    pub fn new(random: Arc<dyn Random>) -> Self {
        Self {
            random,
            memory: Mutex::new(Memory::default()),
            timing: Mutex::new((Duration::from_secs(180), Duration::from_secs(5))),
            wifi_settle: Mutex::new(Duration::from_secs(10)),
        }
    }

    /// How long the hub waits after a Wi-Fi switch before it looks (tests
    /// shorten it).
    pub fn set_wifi_settle(&self, settle: Duration) {
        *self.wifi_settle.lock().expect("poisoned") = settle;
    }

    pub(crate) fn wifi_settle(&self) -> Duration {
        *self.wifi_settle.lock().expect("poisoned")
    }

    /// A Wi-Fi switch begins: what the camera had, and the switch.
    pub(crate) fn wifi_began(&self, id: &str, had: CameraWifi, change: WifiChangeStatus) {
        self.memory.lock().expect("poisoned").wifi.insert(id.to_string(), (had, change));
    }

    /// How the switch is going or ended.
    pub(crate) fn wifi_changed(&self, id: &str, change: WifiChangeStatus) {
        if let Some(slot) = self.memory.lock().expect("poisoned").wifi.get_mut(id) {
            slot.1 = change;
        }
    }

    /// The camera's last switch, and what it had before it; one that ended
    /// more than `shown` ago is forgotten.
    pub(crate) fn wifi_of(
        &self,
        id: &str,
        now: chrono::DateTime<chrono::Utc>,
        shown: chrono::Duration,
    ) -> Option<(CameraWifi, WifiChangeStatus)> {
        let mut m = self.memory.lock().expect("poisoned");
        if m.wifi.get(id).is_some_and(|(_, c)| !c.state.going() && now - c.since > shown) {
            m.wifi.remove(id);
        }
        m.wifi.get(id).cloned()
    }

    /// How long the hub follows a moved camera and how often it looks
    /// (tests shorten it).
    pub fn set_follow_timing(&self, for_: Duration, every: Duration) {
        *self.timing.lock().expect("poisoned") = (for_, every);
    }

    pub(crate) fn timing(&self) -> (Duration, Duration) {
        *self.timing.lock().expect("poisoned")
    }

    pub(crate) fn busy(self: &Arc<Self>, id: &str) -> ApiResult<Busy> {
        if !self.memory.lock().expect("poisoned").busy.insert(id.to_string()) {
            return Err(ApiError::conflict("busy", "another change to this camera is running"));
        }
        Ok(Busy {
            admin: Arc::clone(self),
            id: id.to_string(),
        })
    }

    pub(crate) fn set_move(&self, id: &str, m: NetworkMove) {
        self.memory.lock().expect("poisoned").moves.insert(id.to_string(), m);
    }

    pub fn move_of(&self, id: &str) -> Option<NetworkMove> {
        self.memory.lock().expect("poisoned").moves.get(id).cloned()
    }

    /// The hub's part of the firmware: its last check and an install it
    /// sent (done once the version changed, forgotten after a while).
    fn decorate(&self, id: &str, f: &mut Firmware, now: chrono::DateTime<chrono::Utc>) {
        let mut m = self.memory.lock().expect("poisoned");
        f.last_check = m.checks.get(id).cloned();
        let done = m.installs.get(id).is_some_and(|(install, before)| {
            (install.state != InstallState::Sending && f.version.is_some() && f.version != *before)
                || now - install.since > INSTALL_FORGOTTEN
        });
        if done {
            m.installs.remove(id);
        }
        f.installing = m.installs.get(id).map(|(i, _)| i.clone());
    }
}

pub(crate) async fn within<T>(wait: Duration, what: &str, call: impl std::future::Future<Output = Result<T, DriverError>>) -> ApiResult<T> {
    tokio::time::timeout(wait, call)
        .await
        .map_err(|_| ApiError::conflict("camera_offline", format!("{what} timed out; reload to check")))?
        .map_err(ApiError::from)
}

pub(crate) fn audit(s: &AppState, auth: &Authed, id: &str, detail: &str) {
    let (cid, cname) = s.camera_subject(id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some(detail),
    );
}

fn refused(r: camstead_core::admin::Refusal) -> ApiError {
    ApiError::conflict(r.code, r.message)
}

fn connect_request(login: &Login, host: &str, password: &str) -> ConnectRequest {
    ConnectRequest {
        host: host.to_string(),
        username: login.username.clone(),
        password: password.to_string(),
        // A camera whose keys come from its maker's cloud keeps its owner's
        // opt-in and account country (ADR 0060); Tapo's TP-Link password
        // goes with it (ADR 0059).
        options: serde_json::json!({
            "mainUrl": null, "subUrl": null, "channel": null,
            camstead_core::driver::CLOUD_PASSWORD: login.cloud_password,
            "makerCloud": login.extra["makerCloud"], "country": login.extra["country"],
        }),
    }
}

/// A fresh login at `host` with `password` reached this very camera (its
/// serial, when the hub knows it).
async fn logs_in(s: &AppState, login: &Login, host: &str, password: &str) -> bool {
    let Some(factory) = s.cameras.factory_of(&login.brand) else {
        return false;
    };
    match tokio::time::timeout(LOGIN_WAIT, factory.check_login(&connect_request(login, host, password))).await {
        Ok(Ok(info)) => login.serial.is_none() || info.serial.as_deref().map(str::trim) == login.serial.as_deref(),
        _ => false,
    }
}

// ------------------------------------------------------------------ users

pub async fn get_users(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraUsers>> {
    auth.manages()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "users", |a| a.users)?;
    let mut users = within(WAIT, "the camera's users", driver.camera_users()).await?;
    users.factory_password = s.cameras.login(&id)?.password.is_empty();
    Ok(Json(users))
}

pub async fn add_user(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(user): Body<NewCameraUser>,
) -> ApiResult<(StatusCode, Json<CameraUsers>)> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "users", |a| a.users)?;
    within(WAIT, "the camera's users", driver.camera_users()).await?.check_new(&user)?;
    let mut users = within(WAIT * 2, "adding the user", driver.add_camera_user(&user)).await?;
    users.factory_password = s.cameras.login(&id)?.password.is_empty();
    audit(&s, &auth, &id, "userAdded");
    Ok((StatusCode::CREATED, Json(users)))
}

pub async fn set_user_password(
    State(s): State<AppState>,
    auth: Authed,
    Path((id, name)): Path<(String, String)>,
    Body(req): Body<PasswordRequest>,
) -> ApiResult<StatusCode> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "users", |a| a.users)?;
    let users = within(WAIT, "the camera's users", driver.camera_users()).await?;
    users.user(&name).ok_or_else(|| ApiError::not_found("user"))?;
    if let Some(r) = users.refuse_password(&name) {
        return Err(refused(r));
    }
    if !valid_password(&req.password, users.password_length) {
        return Err(ApiError::bad_request(
            "a password is printable characters without spaces, within the camera's length",
        ));
    }
    within(WAIT * 2, "the new password", driver.set_camera_user_password(&name, &req.password)).await?;
    audit(&s, &auth, &id, "userPassword");
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_user(
    State(s): State<AppState>,
    auth: Authed,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<CameraUsers>> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "users", |a| a.users)?;
    let users = within(WAIT, "the camera's users", driver.camera_users()).await?;
    users.user(&name).ok_or_else(|| ApiError::not_found("user"))?;
    if let Some(r) = users.refuse_delete(&name) {
        return Err(refused(r));
    }
    let mut users = within(WAIT * 2, "deleting the user", driver.delete_camera_user(&name)).await?;
    users.factory_password = s.cameras.login(&id)?.password.is_empty();
    audit(&s, &auth, &id, "userDeleted");
    Ok(Json(users))
}

/// Which of the camera's passwords works now.
enum Works {
    Old,
    New,
    Neither,
}

async fn which_works(s: &AppState, login: &Login, new: &str) -> Works {
    if logs_in(s, login, &login.host, &login.password).await {
        Works::Old
    } else if logs_in(s, login, &login.host, new).await {
        Works::New
    } else {
        Works::Neither
    }
}

/// Keeps the pending password: the store's, then the camera's driver.
async fn keep_new(s: &AppState, id: &str, new: &str) -> ApiResult<()> {
    s.store.commit_pending_password(id)?;
    s.cameras.restart_with(id, None, Some(new)).await?;
    info!(camera = id, "the camera's new password is kept");
    Ok(())
}

/// Sets `new` as the hub's login password on the camera, all or nothing.
async fn change_login(s: &AppState, id: &str, driver: &Arc<dyn CameraDriver>, login: &Login, new: &str) -> ApiResult<()> {
    // Written first: a hub that stops from here on knows both.
    s.store.set_pending_password(id, Some(new))?;
    let changed = within(WAIT * 2, "the new password", driver.change_login_password(new)).await;
    if changed.is_ok() && logs_in(s, login, &login.host, new).await {
        return keep_new(s, id, new).await;
    }
    if changed.is_ok() {
        // The camera took it and the hub can't log in with it: put the
        // old one back with the session it has.
        warn!(camera = id, "the new password didn't log in; putting the old one back");
        let _ = within(WAIT * 2, "the old password", driver.change_login_password(&login.password)).await;
    }
    match which_works(s, login, new).await {
        Works::Old => {
            s.store.set_pending_password(id, None)?;
            Err(match changed {
                Err(e) => e,
                Ok(()) => ApiError::conflict("secure_failed", "the camera kept its password"),
            })
        }
        // A lost answer, and the camera had taken it after all.
        Works::New => keep_new(s, id, new).await,
        Works::Neither => Err(ApiError::conflict(
            "camera_offline",
            "the camera didn't answer; the hub keeps both passwords until it does",
        )),
    }
}

/// `PUT /v1/cameras/{id}/password` (owner, admin; ADR 0044): the camera's
/// password given again: the hub lost it (`needsPassword`, Phone only after
/// the key that sealed it was lost) or the camera's changed (`auth_failed`).
/// Kept only once a fresh login with it reaches this very camera; a wrong
/// one changes nothing (`camera_auth_failed`). A camera kept with a cloud
/// password (Tapo, ADR 0059) takes `cloudPassword` too; an empty
/// `password` keeps its own login (the Camera Account) as it is.
pub async fn set_login(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<camstead_core::api::CameraPasswordRequest>,
) -> ApiResult<Json<camstead_core::api::Camera>> {
    auth.manages()?;
    auth.camera(&id)?;
    let cloud = req.cloud_password.as_deref().filter(|p| !p.is_empty());
    if req.password.len() > 128 || cloud.is_some_and(|c| c.len() > 128) || req.maker_code.as_ref().is_some_and(|c| c.len() > 16) {
        return Err(ApiError::bad_request("the password is too long"));
    }
    if req.oauth.as_ref().is_some_and(crate::cameras::oauth_too_long) {
        return Err(ApiError::bad_request("the sign-in's details are too long"));
    }
    if req.maker_key.as_ref().is_some_and(crate::cameras::maker_key_too_long) {
        return Err(ApiError::bad_request("the API key is too long"));
    }
    let _busy = s.admin.busy(&id)?;
    let login = s.cameras.login(&id)?;
    let takes_cloud = crate::cameras::CLOUD_PASSWORD_BRANDS.contains(&login.brand.as_str());
    if cloud.is_some() && !takes_cloud {
        return Err(ApiError::bad_request("this camera has no cloud password"));
    }
    // Google Nest's sign-in again (ADR 0064): the kept login carries the
    // camera's OAuth client; the consent's code comes in `oauth`.
    let password = if ((takes_cloud && cloud.is_some()) || req.oauth.is_some()) && req.password.is_empty() {
        login.password.clone()
    } else {
        req.password.clone()
    };
    let cloud = cloud.map(str::to_string).or_else(|| login.cloud_password.clone());
    let factory = s
        .cameras
        .factory_of(&login.brand)
        .ok_or_else(|| ApiError::internal("no driver for the camera's brand"))?;
    let connect = ConnectRequest {
        host: login.host.clone(),
        username: login.username.clone(),
        password: password.clone(),
        options: serde_json::json!({
            "mainUrl": login.extra["mainUrl"], "subUrl": login.extra["subUrl"], "channel": login.channel,
            // An RTSPS camera's certificate: checked before the password goes (ADR 0055).
            camstead_rtsp::TLS_PIN: login.tls_pin,
            camstead_core::driver::CLOUD_PASSWORD: cloud,
            // The code a maker's login sent (Ring's sign-in again, ADR 0061).
            "makerCode": req.maker_code,
            // Google Nest's consent (ADR 0064).
            "oauth": req.oauth,
            // Wyze's developer API key (ADR 0070).
            "makerKey": req.maker_key,
            // The stored opt-in and account country (ADR 0060).
            "makerCloud": login.extra["makerCloud"], "country": login.extra["country"],
        }),
    };
    let info = within(LOGIN_WAIT, "the camera's login", factory.check_login(&connect)).await?;
    if login.serial.is_some() && info.serial.as_deref().map(str::trim) != login.serial.as_deref() {
        return Err(ApiError::conflict(
            "camera_offline",
            "another camera answers at this camera's address",
        ));
    }
    // What the driver keeps in place of the typed password (Ring's new
    // refresh token; the account's other cameras get it from the driver).
    let password = info.extra[camstead_core::driver::KEEP_AS_PASSWORD]
        .as_str()
        .map_or(password, str::to_string);
    s.store.set_camera_password(&id, &password)?;
    if takes_cloud {
        s.store.set_camera_cloud_password(&id, cloud.as_deref())?;
    }
    let camera = s.cameras.restart_with_login(&id, None, Some(&password), cloud.as_deref()).await?;
    info!(camera = id, "the camera's password was given again");
    audit(&s, &auth, &id, "password");
    Ok(Json(camera))
}

/// `PUT /v1/cameras/{id}/cloud-video` (owner, admin; ADR 0061): whether a
/// camera's video may come through its maker's cloud (a Ring camera's
/// only way). Off by default; off again closes its viewers at once.
pub async fn set_cloud_video(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<camstead_core::api::CloudVideoRequest>,
) -> ApiResult<Json<camstead_core::api::Camera>> {
    auth.manages()?;
    auth.camera(&id)?;
    let camera = s.cameras.set_cloud_video(&id, req.on).await?;
    info!(camera = id, on = req.on, "video through the maker's cloud");
    audit(&s, &auth, &id, "cloudVideo");
    Ok(Json(camera))
}

/// `POST /v1/cameras/{id}/certificate` (owner, ADR 0055): the certificate an
/// RTSPS camera offers now, accepted. The owner was shown it
/// (`certificateChanged.offered`) and sends it back, so a certificate that
/// changed again in between isn't taken.
pub async fn accept_certificate(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<camstead_core::api::CertificateAccept>,
) -> ApiResult<Json<camstead_core::api::Camera>> {
    auth.owner()?;
    auth.camera(&id)?;
    let camera = s.cameras.accept_certificate(&id, &req.fingerprint)?;
    audit(&s, &auth, &id, "certificate");
    Ok(Json(camera))
}

pub async fn secure(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraUsers>> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "users", |a| a.users)?;
    if s.cameras.get(&id)?.status != CameraStatus::Online {
        return Err(ApiError::conflict("camera_offline", "the camera isn't online"));
    }
    let _busy = s.admin.busy(&id)?;
    let login = s.cameras.login(&id)?;
    let users = within(WAIT, "the camera's users", driver.camera_users()).await?;
    if users.hub_user().is_none() {
        return Err(ApiError::conflict("unsupported", "the hub's login isn't among the camera's users"));
    }
    let len = (STRONG_LENGTH as i64).clamp(users.password_length.min, users.password_length.max);
    if len < 16 {
        return Err(ApiError::conflict(
            "unsupported",
            "the camera's passwords are too short to be strong",
        ));
    }
    let new = strong_password(&*s.admin.random, len as usize);
    change_login(&s, &id, &driver, &login, &new).await?;
    audit(&s, &auth, &id, "secured");
    let mut users = match s.cameras.admin_driver(&id, "users", |a| a.users) {
        Ok(d) => within(WAIT, "the camera's users", d.camera_users()).await.unwrap_or(users),
        Err(_) => users,
    };
    users.factory_password = false;
    Ok(Json(users))
}

/// At start: a password a stopped hub was setting is kept or forgotten
/// once the camera says which works (a try every 2 minutes, an hour at
/// most: each try is a login or two, under the camera's lockout).
pub fn resume(s: &AppState) {
    let Ok(ids) = s.store.cameras_with_pending_password() else { return };
    for id in ids {
        let s = s.clone();
        tokio::spawn(async move {
            for _ in 0..30 {
                let (Ok(login), Ok(Some(new))) = (s.cameras.login(&id), s.store.pending_password(&id)) else {
                    return;
                };
                match which_works(&s, &login, &new).await {
                    Works::Old => {
                        let _ = s.store.set_pending_password(&id, None);
                        return;
                    }
                    Works::New => {
                        let _ = keep_new(&s, &id, &new).await;
                        return;
                    }
                    Works::Neither => tokio::time::sleep(Duration::from_secs(120)).await,
                }
            }
        });
    }
}

// ------------------------------------------------------------------- time

fn with_drift(s: &AppState, id: &str, mut t: CameraTime) -> CameraTime {
    t.drift_seconds = Some(t.drift_at(s.clock.now()));
    // Camera time from the hub (ADR 0043).
    t.follows = crate::camera_time::follows(s, id);
    t
}

pub async fn get_time(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraTime>> {
    auth.manages()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "time settings", |a| a.time)?;
    let t = within(WAIT, "the camera's time", driver.camera_time()).await?;
    Ok(Json(with_drift(&s, &id, t)))
}

pub async fn put_time(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<CameraTimePatch>,
) -> ApiResult<Json<CameraTime>> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "time settings", |a| a.time)?;
    // The hub would put the zone back (camera time from the hub, ADR 0043).
    let zone_edit = patch.zone.is_some() || patch.utc_offset_minutes.is_some() || patch.dst.is_some();
    if zone_edit && crate::camera_time::follows(&s, &id).is_some() {
        return Err(ApiError::conflict(
            "follows_hub",
            "the camera follows the hub's time zone; switch that off first",
        ));
    }
    let current = within(WAIT, "the camera's time", driver.camera_time()).await?;
    let resolved = patch.resolve(&current, s.clock.now())?;
    current.check(&resolved)?;
    let after = within(WAIT * 2, "the camera's time", driver.set_camera_time(&resolved, s.clock.now())).await?;
    audit(&s, &auth, &id, "time");
    Ok(Json(with_drift(&s, &id, after)))
}

/// The camera's clock from the hub's, its settings as they are.
pub async fn sync_time(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraTime>> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "time settings", |a| a.time)?;
    let current = within(WAIT, "the camera's time", driver.camera_time()).await?;
    let patch = CameraTimePatch {
        revision: current.revision.clone(),
        zone: None,
        utc_offset_minutes: None,
        dst: None,
        hour_format: None,
        date_format: None,
    };
    let after = within(WAIT * 2, "the camera's time", driver.set_camera_time(&patch, s.clock.now())).await?;
    audit(&s, &auth, &id, "timeSync");
    Ok(Json(with_drift(&s, &id, after)))
}

// --------------------------------------------------------------- firmware

pub async fn get_firmware(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Firmware>> {
    auth.manages()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "firmware details", |a| a.firmware)?;
    let mut f = within(WAIT, "the camera's firmware", driver.firmware()).await?;
    s.admin.decorate(&id, &mut f, s.clock.now());
    Ok(Json(f))
}

/// The camera asks its maker's servers (Reolink's); nothing is installed.
pub async fn check_firmware(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<FirmwareCheck>> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "firmware details", |a| a.firmware)?;
    let f = within(WAIT, "the camera's firmware", driver.firmware()).await?;
    if !f.online_check {
        return Err(ApiError::conflict("unsupported", "this camera can't check online"));
    }
    let (available, version) = within(Duration::from_secs(30), "the firmware check", driver.check_firmware()).await?;
    let check = FirmwareCheck {
        checked_at: s.clock.now(),
        available,
        version,
    };
    s.admin.memory.lock().expect("poisoned").checks.insert(id.clone(), check.clone());
    audit(&s, &auth, &id, "firmwareCheck");
    Ok(Json(check))
}

#[derive(Deserialize)]
pub struct FirmwareQuery {
    name: String,
}

/// The header an upload must carry: nothing installs firmware by accident.
pub const CONFIRM_HEADER: &str = "x-camstead-confirm";

/// `POST /v1/cameras/{id}/firmware?name=<file>`, the file as the body and
/// `X-Camstead-Confirm: install`. Answers at once; the file goes to the
/// camera in the background (`GET …/firmware` says how it's going).
pub async fn upload_firmware(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Query(q): Query<FirmwareQuery>,
    headers: HeaderMap,
    file: Bytes,
) -> ApiResult<(StatusCode, Json<Firmware>)> {
    auth.owner()?;
    auth.camera(&id)?;
    if headers.get(CONFIRM_HEADER).and_then(|v| v.to_str().ok()) != Some("install") {
        return Err(ApiError::bad_request("confirm the install (X-Camstead-Confirm: install)"));
    }
    let driver = s.cameras.admin_driver(&id, "firmware details", |a| a.firmware)?;
    let mut f = within(WAIT, "the camera's firmware", driver.firmware()).await?;
    if !f.upload {
        return Err(ApiError::conflict("unsupported", "this camera takes no firmware file from the hub"));
    }
    check_firmware_file(&q.name, file.len(), &f.file_types)?;
    let busy = s.admin.busy(&id)?;
    let install = FirmwareInstall {
        file: q.name.clone(),
        state: InstallState::Sending,
        since: s.clock.now(),
    };
    s.admin
        .memory
        .lock()
        .expect("poisoned")
        .installs
        .insert(id.clone(), (install, f.version.clone()));
    audit(&s, &auth, &id, "firmware");
    info!(camera = %id, file = %q.name, bytes = file.len(), "sending firmware");
    let (s2, id2, name) = (s.clone(), id.clone(), q.name.clone());
    tokio::spawn(async move {
        let _busy = busy;
        let state = match within(UPLOAD_WAIT, "sending the firmware", driver.install_firmware(&name, file)).await {
            Ok(()) => InstallState::Installing,
            Err(e) => {
                warn!(camera = %id2, "firmware not sent: {}", e.message);
                InstallState::Failed
            }
        };
        if let Some((i, _)) = s2.admin.memory.lock().expect("poisoned").installs.get_mut(&id2) {
            i.state = state;
        }
    });
    s.admin.decorate(&id, &mut f, s.clock.now());
    Ok((StatusCode::ACCEPTED, Json(f)))
}

// ------------------------------------------------------ restart and reset

pub async fn restart(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "restart", |a| a.restart)?;
    within(WAIT, "the restart", driver.restart()).await?;
    audit(&s, &auth, &id, "restart");
    info!(camera = %id, "camera restarting");
    Ok(StatusCode::NO_CONTENT)
}

/// Back to the factory's settings; the camera leaves the hub (its login
/// and, on Wi-Fi, its network are gone), with its history.
pub async fn factory_reset(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<FactoryResetRequest>,
) -> ApiResult<StatusCode> {
    auth.owner()?;
    auth.camera(&id)?;
    if req.confirm != id {
        return Err(ApiError::bad_request("confirm with the camera's id"));
    }
    let driver = s.cameras.admin_driver(&id, "factory reset", |a| a.factory_reset)?;
    let _busy = s.admin.busy(&id)?;
    within(WAIT, "the factory reset", driver.factory_reset()).await?;
    audit(&s, &auth, &id, "factoryReset");
    warn!(camera = %id, "camera reset to factory settings; removing it");
    crate::api::remove_camera(&s, &auth, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- network

pub async fn get_network(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<NetworkSettings>> {
    auth.manages()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "network settings", |a| a.network)?;
    let mut n = within(WAIT, "the camera's network", driver.network()).await?;
    if let Some(mac) = &n.mac {
        s.cameras.set_mac(&id, mac);
    }
    n.moving = s.admin.move_of(&id);
    Ok(Json(n))
}

fn hub_lan(s: &AppState) -> Vec<Ipv4Addr> {
    s.reach
        .interfaces()
        .lan
        .into_iter()
        .filter_map(|ip| match ip {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        })
        .collect()
}

/// Something answers at `ip` (a TCP connection, or a refusal: a host is
/// there). Silence counts as free.
pub async fn address_in_use(ip: Ipv4Addr) -> bool {
    let tries = [80u16, 443, 554, 9000, 22].map(|port| async move {
        match tokio::time::timeout(Duration::from_millis(700), tokio::net::TcpStream::connect((ip, port))).await {
            Ok(Ok(_)) => true,
            Ok(Err(e)) => e.kind() == std::io::ErrorKind::ConnectionRefused,
            Err(_) => false,
        }
    });
    futures::future::join_all(tries).await.into_iter().any(|x| x)
}

/// What only the hub can check before the camera moves: it's on that
/// network, nothing else is at that address, and it can find a camera the
/// router gives an address to.
async fn check_move(s: &AppState, id: &str, current: &NetworkSettings, next: &NetworkSettings, change: AddressChange) -> ApiResult<()> {
    let lan = hub_lan(s);
    match change {
        AddressChange::Same => Ok(()),
        AddressChange::To(ip) => {
            let mask = parse_v4(&next.mask).ok_or_else(|| ApiError::bad_request("the mask isn't an IPv4 mask"))?;
            if !lan.iter().any(|h| same_subnet(*h, ip, mask)) {
                return Err(ApiError::conflict(
                    "not_hub_network",
                    "the hub isn't on that network, so it couldn't reach the camera there",
                ));
            }
            if lan.contains(&ip) {
                return Err(ApiError::conflict("address_in_use", "that's the hub's own address"));
            }
            let ours = s.cameras.login(id)?.host;
            if s.cameras.hosts().iter().any(|(h, _)| *h == ip.to_string() && *h != ours) {
                return Err(ApiError::conflict("address_in_use", "another camera has that address"));
            }
            if address_in_use(ip).await {
                return Err(ApiError::conflict(
                    "address_in_use",
                    "something on the network answers at that address",
                ));
            }
            Ok(())
        }
        AddressChange::Unknown => {
            let login = s.cameras.login(id)?;
            let here = parse_v4(&current.address).or_else(|| parse_v4(&login.host));
            let reachable = here.is_some_and(|ip| lan.iter().any(|h| h.octets()[..3] == ip.octets()[..3]));
            if !reachable || (current.mac.is_none() && login.serial.is_none()) {
                return Err(ApiError::conflict(
                    "cant_follow",
                    "the hub couldn't find the camera again at an address the router picks",
                ));
            }
            Ok(())
        }
    }
}

pub async fn put_network(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<NetworkPatch>,
) -> ApiResult<Json<NetworkSettings>> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = s.cameras.admin_driver(&id, "network settings", |a| a.network)?;
    let busy = s.admin.busy(&id)?;
    let current = within(WAIT, "the camera's network", driver.network()).await?;
    if let Some(mac) = &current.mac {
        s.cameras.set_mac(&id, mac);
    }
    let next = current.after(&patch)?;
    let change = current.address_change(&next);
    check_move(&s, &id, &current, &next, change).await?;
    let login = s.cameras.login(&id)?;
    let written = within(WAIT * 3, "the camera's network", driver.set_network(&current, &next)).await?;
    audit(&s, &auth, &id, "network");
    if let (AddressChange::Same, Some(after)) = (change, &written) {
        return Ok(Json(after.clone()));
    }
    // Its link restarted: follow it where it went.
    let to = match change {
        AddressChange::To(ip) => Some(ip.to_string()),
        AddressChange::Same => Some(login.host.clone()),
        AddressChange::Unknown => None,
    };
    let m = NetworkMove {
        state: MoveState::Following,
        from: login.host.clone(),
        to: to.clone(),
        since: s.clock.now(),
    };
    s.admin.set_move(&id, m.clone());
    info!(camera = %id, from = %login.host, to = ?to, "following the camera to its new address");
    tokio::spawn(follow(s.clone(), id.clone(), login, current.mac.clone(), to, busy));
    let mut shown = written.unwrap_or(next);
    shown.moving = Some(m);
    Ok(Json(shown))
}

/// The hub looks for the camera now (it moved by itself, or the hub lost
/// it after a change).
pub async fn locate(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<NetworkMove>> {
    auth.manages()?;
    auth.camera(&id)?;
    s.cameras.admin_driver(&id, "network settings", |a| a.network)?;
    let busy = s.admin.busy(&id)?;
    let login = s.cameras.login(&id)?;
    let m = NetworkMove {
        state: MoveState::Following,
        from: login.host.clone(),
        to: None,
        since: s.clock.now(),
    };
    s.admin.set_move(&id, m.clone());
    let mac = login.mac.clone();
    tokio::spawn(follow(s.clone(), id, login, mac, None, busy));
    Ok(Json(m))
}

/// Addresses the hub's neighbour table (ARP) has for `mac`: Linux's
/// `/proc/net/arp`, or what `arp` lists on macOS and Windows. Empty where
/// it can't be read (Android).
pub fn neighbours_with(mac: &str) -> Vec<String> {
    #[cfg(any(target_os = "macos", windows))]
    {
        arp_listing().map(|t| parse_arp_listing(&t, mac)).unwrap_or_default()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::fs::read_to_string("/proc/net/arp")
            .map(|t| parse_arp(&t, mac))
            .unwrap_or_default()
    }
}

/// `arp -an` on macOS, `arp -a` on Windows (both by their full path: a
/// hub started by a service manager may have no PATH).
#[cfg(any(target_os = "macos", windows))]
fn arp_listing() -> Option<String> {
    #[cfg(target_os = "macos")]
    let (program, args) = (std::path::PathBuf::from("/usr/sbin/arp"), ["-an"]);
    #[cfg(windows)]
    let (program, args) = (
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32")
            .join("ARP.EXE"),
        ["-a"],
    );
    let out = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The addresses `arp` lists for `mac`: macOS's `? (192.168.1.60) at
/// ec:71:db:0:0:1 on en0 …` (octets without their leading zero) and
/// Windows' `192.168.1.60   ec-71-db-00-00-01   dynamic`. An entry still
/// waiting for its MAC (`(incomplete)`) has none, and a Windows interface
/// heading (`Interface: 192.168.1.2 --- 0x7`) only an address.
pub fn parse_arp_listing(listing: &str, mac: &str) -> Vec<String> {
    let Some(want) = normal_mac(mac) else {
        return Vec::new();
    };
    listing
        .lines()
        .filter_map(|line| {
            let (mut ip, mut hw) = (None, None);
            for word in line.split_whitespace() {
                let word = word.trim_start_matches('(').trim_end_matches(')');
                match word.parse::<Ipv4Addr>() {
                    Ok(a) if ip.is_none() => ip = Some(a),
                    _ if hw.is_none() => hw = normal_mac(word),
                    _ => {}
                }
            }
            (hw.as_deref() == Some(want.as_str())).then_some(ip?.to_string())
        })
        .collect()
}

/// `ec:71:db:0:0:1` or `EC-71-DB-00-00-01` as `ec:71:db:00:00:01`; None
/// for anything that isn't six hex octets.
fn normal_mac(s: &str) -> Option<String> {
    let octets = s
        .split([':', '-'])
        .map(|p| (1..=2).contains(&p.len()).then(|| u8::from_str_radix(p, 16).ok()).flatten())
        .collect::<Option<Vec<u8>>>()?;
    (octets.len() == 6).then(|| octets.iter().map(|o| format!("{o:02x}")).collect::<Vec<_>>().join(":"))
}

pub fn parse_arp(table: &str, mac: &str) -> Vec<String> {
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let cols: Vec<&str> = l.split_whitespace().collect();
            let (ip, flags, hw) = (cols.first()?, cols.get(2)?, cols.get(3)?);
            (*flags != "0x0" && hw.eq_ignore_ascii_case(mac)).then(|| ip.to_string())
        })
        .collect()
}

/// Follows a camera to `expected` (or finds it: its MAC in the neighbour
/// table, then the brand's discovery), logging in afresh with its login and
/// checking its serial. Every other device is tried once, so a wrong guess
/// costs it one failed login. Only a camera found changes what the hub
/// stores; one not found is `lost`, and stays where the hub knew it.
async fn follow(s: AppState, id: String, login: Login, mac: Option<String>, expected: Option<String>, _busy: Busy) {
    let for_ = s.admin.timing().0;
    find(&s, &id, &login, mac.as_deref(), expected, &mut HashSet::new(), for_).await;
}

/// [`follow`]'s search, for up to `for_`: where it found the camera (and
/// started it there), or `None` when it's `lost`. `tried` holds the other
/// devices already tried once, across searches (a Wi-Fi switch may look
/// more than once, ADR 0045).
pub(crate) async fn find(
    s: &AppState,
    id: &str,
    login: &Login,
    mac: Option<&str>,
    expected: Option<String>,
    tried: &mut HashSet<String>,
    for_: Duration,
) -> Option<String> {
    let every = s.admin.timing().1;
    let started = Instant::now();
    let mut round = 0u32;
    loop {
        let late = round >= 6;
        let mut candidates: Vec<String> = expected.iter().cloned().collect();
        if expected.is_none() || late {
            if let Some(mac) = mac {
                candidates.extend(neighbours_with(mac));
            }
            let lan: Vec<IpAddr> = hub_lan(s).into_iter().map(IpAddr::V4).collect();
            candidates.extend(
                s.cameras
                    .discover(&lan)
                    .await
                    .into_iter()
                    .filter(|d| d.brand == login.brand && (!d.added || d.host == login.host))
                    .map(|d| d.host),
            );
        }
        // It may not have taken the change: where it was, after a while.
        if late || expected.is_none() {
            candidates.push(login.host.clone());
        }
        let others: HashSet<String> = s.cameras.hosts().into_iter().map(|(h, _)| h).filter(|h| *h != login.host).collect();
        let mut seen = HashSet::new();
        for host in candidates {
            if !seen.insert(host.clone()) || others.contains(&host) {
                continue;
            }
            let guess = Some(&host) != expected.as_ref() && host != login.host;
            if guess && !tried.insert(host.clone()) {
                continue;
            }
            if logs_in(s, login, &host, &login.password).await {
                let moved = host != login.host;
                let result = s.cameras.restart_with(id, moved.then_some(host.as_str()), None).await;
                if let Err(e) = result {
                    warn!(camera = %id, "found at {host} but couldn't start it there: {}", e.message);
                    break;
                }
                s.admin.set_move(
                    id,
                    NetworkMove {
                        state: MoveState::Moved,
                        from: login.host.clone(),
                        to: Some(host.clone()),
                        since: s.clock.now(),
                    },
                );
                let (cid, cname) = s.camera_subject(id);
                s.audit(
                    Actor::Hub("network"),
                    AuditAction::CameraSettings,
                    Some((&cid, &cname)),
                    Some(if moved { "moved" } else { "found" }),
                );
                info!(camera = %id, from = %login.host, to = %host, "camera found");
                return Some(host);
            }
        }
        if started.elapsed() >= for_ {
            break;
        }
        round += 1;
        tokio::time::sleep(every).await;
    }
    warn!(camera = %id, "camera not found after its network change");
    s.admin.set_move(
        id,
        NetworkMove {
            state: MoveState::Lost,
            from: login.host.clone(),
            to: expected,
            since: s.clock.now(),
        },
    );
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_neighbour_table_gives_a_macs_addresses() {
        let table = "IP address       HW type     Flags       HW address            Mask     Device\n\
                     192.168.1.1      0x1         0x2         aa:bb:cc:dd:ee:ff     *        wlan0\n\
                     192.168.1.60     0x1         0x2         EC:71:DB:00:00:01     *        wlan0\n\
                     192.168.1.61     0x1         0x0         ec:71:db:00:00:01     *        wlan0\n";
        assert_eq!(parse_arp(table, "ec:71:db:00:00:01"), vec!["192.168.1.60"]);
        assert!(parse_arp(table, "00:00:00:00:00:00").is_empty());
        assert!(parse_arp("", "ec:71:db:00:00:01").is_empty());
    }

    #[test]
    fn macos_and_windows_arp_listings_give_a_macs_addresses() {
        let macos = "? (192.168.1.1) at aa:bb:cc:dd:ee:ff on en0 ifscope [ethernet]\n\
                     ? (192.168.1.60) at ec:71:db:0:0:1 on en0 ifscope [ethernet]\n\
                     ? (192.168.1.61) at (incomplete) on en0 ifscope [ethernet]\n\
                     ? (192.168.1.255) at ff:ff:ff:ff:ff:ff on en0 ifscope [ethernet]\n";
        assert_eq!(parse_arp_listing(macos, "EC:71:DB:00:00:01"), vec!["192.168.1.60"]);
        let windows = "\r\nInterface: 192.168.1.123 --- 0x7\r\n  \
                       Internet Address      Physical Address      Type\r\n  \
                       192.168.1.1           aa-bb-cc-dd-ee-ff     dynamic\r\n  \
                       192.168.1.60          ec-71-db-00-00-01     dynamic\r\n  \
                       192.168.1.255         ff-ff-ff-ff-ff-ff     static\r\n";
        assert_eq!(parse_arp_listing(windows, "ec:71:db:00:00:01"), vec!["192.168.1.60"]);
        assert!(parse_arp_listing(windows, "00:00:00:00:00:00").is_empty());
        assert!(parse_arp_listing(windows, "not a mac").is_empty());
        assert_eq!(normal_mac("0:e:c7:1:db:ff").as_deref(), Some("00:0e:c7:01:db:ff"));
        assert_eq!(normal_mac("ec:71:db:00:00"), None);
        assert_eq!(normal_mac("ec:71:db:00:00:001"), None);
    }

    #[test]
    fn system_randomness_draws_different_passwords() {
        let a = strong_password(&SystemRandom, STRONG_LENGTH);
        let b = strong_password(&SystemRandom, STRONG_LENGTH);
        assert_ne!(a, b);
        assert_eq!(a.len(), STRONG_LENGTH);
    }
}
