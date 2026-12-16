//! The camera's Wi-Fi over the API (`contracts/hub-api.md` → "The camera's
//! Wi-Fi"; ADR 0045): the network it's on, its signal and band, the
//! networks it sees, and a switch to another network.
//!
//! Owners and admins read; only the owner switches. A switch is checked
//! (what Wi-Fi allows), tested by the camera where it can (nothing changes
//! when it can't join), written, then followed: the camera leaves the
//! network the hub reaches it on, and the hub looks for it as after a new
//! address (ADR 0041: its MAC in the neighbour table, the brand's
//! discovery, where it was; a fresh login and its serial at each), then
//! reads which network it's on. The password goes to the camera and
//! nowhere else: never answered, stored, logged, audited or sent to the
//! cloud. Logs don't name the network either.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, State};
use camstead_core::driver::DriverError;
use camstead_core::network::{MoveState, NetworkMove};
use camstead_core::wifi::{CameraWifi, ChangeState, Link, WifiChange, WifiChangeStatus, WifiNetworks};
use tracing::{info, warn};

use crate::admin::{Busy, WAIT, audit, find, within};
use crate::api::{Authed, Body};
use crate::cameras::Login;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// The camera's own test: it may leave its network while it tries the
/// other one (the driver gives it 60 s).
const TEST_WAIT: Duration = Duration::from_secs(75);
/// A scan takes the camera a few seconds (the driver gives it 30 s).
const SCAN_WAIT: Duration = Duration::from_secs(40);
/// A finished switch is shown for this long.
const SHOWN_FOR: chrono::Duration = chrono::Duration::minutes(10);
/// Found, still on its old network, this many times: it stayed (it may
/// only not have left yet the first time).
const STAYED_AFTER: u32 = 3;

fn driver(s: &AppState, id: &str) -> ApiResult<std::sync::Arc<dyn camstead_core::driver::CameraDriver>> {
    s.cameras.admin_driver(id, "Wi-Fi settings", |a| a.wifi)
}

/// `GET /v1/cameras/{id}/wifi` (owner, admin). While a switch is going,
/// what the camera had (it's between networks); then a fresh read, with
/// how the switch ended.
pub async fn get_wifi(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraWifi>> {
    auth.manages()?;
    auth.camera(&id)?;
    let driver = driver(&s, &id)?;
    let last = s.admin.wifi_of(&id, s.clock.now(), SHOWN_FOR);
    if let Some((had, change)) = &last
        && change.state.going()
    {
        return Ok(Json(CameraWifi {
            signal: None,
            change: Some(change.clone()),
            ..had.clone()
        }));
    }
    let mut w = match within(WAIT, "the camera's Wi-Fi", driver.camera_wifi()).await {
        Ok(w) => w,
        // Lost where the hub knew it: what it had, and that it's lost.
        Err(e) => match last {
            Some((had, change)) if change.state == ChangeState::Lost => {
                return Ok(Json(CameraWifi {
                    signal: None,
                    change: Some(change),
                    ..had
                }));
            }
            _ => return Err(e),
        },
    };
    w.change = last.map(|(_, mut change)| {
        // Lost, and it answers now (it came back, or `POST …/locate` found
        // it): how the switch ended after all.
        if change.state == ChangeState::Lost {
            change.state = w.outcome(&change.ssid);
            change.address = s.cameras.login(&id).ok().map(|l| l.host);
            change.since = s.clock.now();
            s.admin.wifi_changed(&id, change.clone());
        }
        change
    });
    Ok(Json(w))
}

/// `GET /v1/cameras/{id}/wifi/networks` (owner, admin): the networks the
/// camera sees now.
pub async fn get_networks(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<WifiNetworks>> {
    auth.manages()?;
    auth.camera(&id)?;
    let driver = driver(&s, &id)?;
    if s.admin.wifi_of(&id, s.clock.now(), SHOWN_FOR).is_some_and(|(_, c)| c.state.going()) {
        return Err(ApiError::conflict("busy", "the camera is switching networks"));
    }
    Ok(Json(within(SCAN_WAIT, "the Wi-Fi scan", driver.scan_wifi()).await?))
}

/// `PUT /v1/cameras/{id}/wifi` (owner): switch the camera to another
/// network. Answers once the camera took it (`change.state`: `switching`,
/// or `saved` on a camera on its cable); `GET …/wifi` says how it ends.
pub async fn put_wifi(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<WifiChange>,
) -> ApiResult<Json<CameraWifi>> {
    auth.owner()?;
    auth.camera(&id)?;
    let driver = driver(&s, &id)?;
    req.check()?;
    let busy = s.admin.busy(&id)?;
    let current = within(WAIT, "the camera's Wi-Fi", driver.camera_wifi()).await?;
    if current.revision != req.revision {
        return Err(DriverError::SettingChanged.into());
    }
    let wired = current.link == Some(Link::Lan);
    let mut login = s.cameras.login(&id)?;
    if !wired && login.mac.is_none() {
        // Its MAC finds it fastest; the network settings have it.
        if let Ok(Ok(n)) = tokio::time::timeout(WAIT, driver.network()).await
            && let Some(mac) = &n.mac
        {
            s.cameras.set_mac(&id, mac);
            login.mac = Some(mac.clone());
        }
    }
    if !wired && login.mac.is_none() && login.serial.is_none() {
        return Err(ApiError::conflict(
            "cant_follow",
            "the hub couldn't find the camera again on another network",
        ));
    }
    // The camera's own test: nothing changes when it can't join.
    if current.can_test && !within(TEST_WAIT, "the Wi-Fi test", driver.test_wifi(&req.ssid, &req.password)).await? {
        return Err(ApiError::conflict(
            "wifi_test_failed",
            "the camera couldn't join that network; nothing changed",
        ));
    }
    match within(WAIT, "the Wi-Fi change", driver.set_camera_wifi(&req.ssid, &req.password)).await {
        Ok(()) => {}
        // No answer: it may have taken it. The hub looks for it.
        Err(e) if e.code == "camera_offline" => {}
        Err(e) => return Err(e),
    }
    audit(&s, &auth, &id, "wifi");
    let status = |state| WifiChangeStatus {
        state,
        ssid: req.ssid.clone(),
        since: s.clock.now(),
        address: None,
    };
    if wired {
        // It stays on its cable and keeps the network for later.
        let after = within(WAIT, "the camera's Wi-Fi", driver.camera_wifi())
            .await
            .unwrap_or(current.clone());
        let change = WifiChangeStatus {
            address: Some(login.host.clone()),
            ..status(after.outcome(&req.ssid))
        };
        s.admin.wifi_began(&id, current, change.clone());
        info!(camera = %id, "camera Wi-Fi saved; it stays on its cable");
        return Ok(Json(CameraWifi {
            change: Some(change),
            ..after
        }));
    }
    let change = status(ChangeState::Switching);
    s.admin.wifi_began(&id, current.clone(), change.clone());
    s.admin.set_move(
        &id,
        NetworkMove {
            state: MoveState::Following,
            from: login.host.clone(),
            to: None,
            since: s.clock.now(),
        },
    );
    info!(camera = %id, from = %login.host, "camera switching Wi-Fi networks; following it");
    tokio::spawn(follow_switch(s.clone(), id.clone(), login, req.ssid.clone(), busy));
    Ok(Json(CameraWifi {
        signal: None,
        change: Some(change),
        ..current
    }))
}

/// Finds the camera after a switch and reads which network it's on. It
/// may not have left yet when first found: found on its old network
/// [`STAYED_AFTER`] times, it stayed. Not found (or never read) in the
/// follow time: `lost`.
async fn follow_switch(s: AppState, id: String, login: Login, ssid: String, _busy: Busy) {
    let (for_, _) = s.admin.timing();
    let settle = s.admin.wifi_settle();
    let started = Instant::now();
    let mut tried = HashSet::new();
    let mut stayed = 0;
    let mut end = (ChangeState::Lost, None);
    while started.elapsed() < for_ {
        tokio::time::sleep(settle).await;
        // Where the hub knows it now (a search may have moved it already).
        let here = s.cameras.login(&id).unwrap_or_else(|_| login.clone());
        let left = for_.saturating_sub(started.elapsed());
        let Some(host) = find(&s, &id, &here, here.mac.as_deref().or(login.mac.as_deref()), None, &mut tried, left).await else {
            // It left (or never answered) and wasn't found.
            end = (ChangeState::Lost, None);
            break;
        };
        let read = match driver(&s, &id) {
            Ok(d) => within(WAIT, "the camera's Wi-Fi", d.camera_wifi()).await.ok(),
            Err(_) => None,
        };
        match read.map(|w| w.outcome(&ssid)) {
            Some(state @ (ChangeState::Joined | ChangeState::Saved)) => {
                end = (state, Some(host));
                break;
            }
            Some(_) => {
                stayed += 1;
                end = (ChangeState::Stayed, Some(host));
                if stayed >= STAYED_AFTER {
                    break;
                }
            }
            // Found, but its Wi-Fi didn't answer: look again.
            None => end = (ChangeState::Lost, None),
        }
    }
    let (state, address) = end;
    match state {
        ChangeState::Lost => warn!(camera = %id, "camera not found on its new network"),
        _ => info!(camera = %id, outcome = ?state, "camera Wi-Fi switch ended"),
    }
    s.admin.wifi_changed(
        &id,
        WifiChangeStatus {
            state,
            ssid,
            since: s.clock.now(),
            address,
        },
    );
}
