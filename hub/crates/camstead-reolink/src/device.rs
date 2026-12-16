//! One Reolink device on the network: a camera, an NVR or a Home Hub. Every
//! channel the hub adds from it shares one Baichuan session, one HTTPS token
//! and one SD/HDD queue: an NVR limits sessions and locks logins after too
//! many, and Baichuan carries the channel in each message anyway.
//!
//! [`Devices`] keeps one [`ReolinkDevice`] per (host, port, login) while a
//! channel uses it; each [`crate::ReolinkCamera`] holds it, and the last one
//! closed logs out.
//!
//! How NVRs and Home Hubs are recognised and listed follows reolink_aio
//! (MIT, see NOTICE): `api.py` `map_host_json_response` (`GetDevInfo`
//! `exactType`/`type` in NVR, WIFI_NVR, HOMEHUB; `GetChannelstatus` `count`
//! and `status[]` with `channel`, `name`, `online`, `typeInfo`, `sleep`) and
//! `api_version` (per-channel abilities in `GetAbility` `abilityChn[n]`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use camstead_core::api::{DeviceChannel, DeviceKind};
use serde_json::{Value, json};
use tokio::sync::{Mutex, Semaphore, broadcast};
use tracing::{debug, info};

use crate::baichuan::{BaichuanClient, Credentials, PortState, Push};
use crate::camera::{Abilities, capabilities};
use crate::error::{Error, Result};
use crate::http::HttpApi;

/// After a failed login, channels asking for the session within this long
/// get the same failure instead of logging in again.
const RETRY_LOGIN_AFTER: Duration = Duration::from_secs(2);

/// What a device says about itself (`GetDevInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    /// `None`: a camera on its own (dual-lens cameras included).
    pub kind: Option<DeviceKind>,
    pub name: String,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    /// `channelNum`: how many cameras it can hold.
    pub channel_count: u8,
}

/// One entry of `GetChannelstatus`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelStatus {
    pub channel: u8,
    pub name: Option<String>,
    pub online: bool,
    pub model: Option<String>,
}

/// Which device: the same host reached with the same login.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct DeviceKey {
    host: String,
    port: u16,
    username: String,
    password: String,
}

impl DeviceKey {
    pub(crate) fn new(host: &str, port: u16, creds: &Credentials) -> Self {
        Self {
            host: host.to_string(),
            port,
            username: creds.username.clone(),
            password: creds.password.clone(),
        }
    }
}

/// Why the last login failed (kept for [`RETRY_LOGIN_AFTER`]).
#[derive(Clone, Copy)]
enum Failure {
    Auth,
    Offline,
}

pub struct ReolinkDevice {
    host: String,
    bc_port: u16,
    creds: Credentials,
    pub(crate) http: HttpApi,
    https_port: u16,
    rtsp_port: u16,
    bc: Mutex<Option<BaichuanClient>>,
    last_failure: std::sync::Mutex<Option<(Instant, Failure)>>,
    /// Settings writes, one at a time.
    pub(crate) settings_lock: Mutex<()>,
    /// One SD card request at a time, a download until its last byte: the
    /// camera stalls (and garbles replies) when they overlap.
    pub(crate) sd_turn: Arc<Semaphore>,
    /// The camera's clock as last read, to place card files
    /// ([crate::sd::CLOCK_KEPT]).
    clock: std::sync::Mutex<Option<crate::sd::ClockReading>>,
    /// One Baichuan snapshot at a time (reolink_aio never overlaps them).
    pub(crate) snap_turn: Mutex<()>,
    /// Cameras (channels) using it that weren't closed.
    holders: AtomicUsize,
}

impl ReolinkDevice {
    fn new(host: &str, bc_port: u16, creds: Credentials, https_port: u16, rtsp_port: u16, bc: Option<BaichuanClient>) -> Result<Self> {
        Ok(Self {
            host: host.to_string(),
            bc_port,
            http: HttpApi::new(host, https_port, creds.clone())?,
            creds,
            https_port,
            rtsp_port,
            bc: Mutex::new(bc),
            last_failure: std::sync::Mutex::new(None),
            settings_lock: Mutex::new(()),
            sd_turn: Arc::new(Semaphore::new(1)),
            clock: std::sync::Mutex::new(None),
            snap_turn: Mutex::new(()),
            holders: AtomicUsize::new(0),
        })
    }

    /// Log in over Baichuan and switch on HTTPS and RTSP if they're off (new
    /// firmware ships with them off). Returns whether a service was switched
    /// on (its web server then takes a few seconds to start).
    /// The camera's local time now and its summer time shift: the last
    /// reading moved on while it's young ([crate::sd::CLOCK_KEPT]), else
    /// `GetTime` (an HTTPS request, seconds on a busy E1 Pro).
    pub(crate) async fn clock_now(&self) -> Result<(chrono::NaiveDateTime, i64)> {
        let kept = *self.clock.lock().expect("poisoned");
        if let Some(now) = kept.and_then(|r| r.at_instant(Instant::now())) {
            return Ok(now);
        }
        let time = self.http.query_slow("GetTime", json!({})).await?;
        let (local, dst_offset_secs) = crate::sd::parse_clock(&time).ok_or_else(|| Error::Protocol("GetTime without a time".into()))?;
        *self.clock.lock().expect("poisoned") = Some(crate::sd::ClockReading {
            at: Instant::now(),
            local,
            dst_offset_secs,
        });
        Ok((local, dst_offset_secs))
    }

    /// The camera's zone or clock was written: read it again next time.
    pub(crate) fn forget_clock(&self) {
        *self.clock.lock().expect("poisoned") = None;
    }

    pub(crate) async fn connect(host: &str, bc_port: u16, creds: Credentials) -> Result<(Self, bool)> {
        let bc = BaichuanClient::connect(host, bc_port, &creds).await?;
        info!(host, holders = 0, "logged in over Baichuan");
        let ports = bc.ports().await?;
        let https = ports.https.unwrap_or(PortState { port: 443, enabled: false });
        let rtsp = ports.rtsp.unwrap_or(PortState { port: 554, enabled: false });
        let mut switched = false;
        if !https.enabled {
            info!(host, "switching on the camera's HTTPS API");
            bc.set_port_enabled("https", true).await?;
            switched = true;
        }
        if !rtsp.enabled {
            info!(host, "switching on the camera's RTSP server");
            bc.set_port_enabled("rtsp", true).await?;
            switched = true;
        }
        Ok((Self::new(host, bc_port, creds, https.port, rtsp.port, Some(bc))?, switched))
    }

    /// A device added earlier, without contacting it.
    pub(crate) fn known(host: &str, bc_port: u16, creds: Credentials, https_port: u16, rtsp_port: u16) -> Result<Self> {
        Self::new(host, bc_port, creds, https_port, rtsp_port, None)
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn credentials(&self) -> &Credentials {
        &self.creds
    }

    pub fn https_port(&self) -> u16 {
        self.https_port
    }

    pub fn rtsp_port(&self) -> u16 {
        self.rtsp_port
    }

    /// Cameras (channels) using this device right now.
    pub fn holders(&self) -> usize {
        self.holders.load(Ordering::SeqCst)
    }

    pub(crate) fn hold(&self) {
        self.holders.fetch_add(1, Ordering::SeqCst);
    }

    /// One holder fewer; true when it was the last.
    pub(crate) fn release(&self) -> bool {
        self.holders.fetch_sub(1, Ordering::SeqCst) == 1
    }

    /// `GetDevInfo`: what the device is. `attempts`: a web server that was
    /// just switched on needs a few seconds.
    pub async fn identify(&self, attempts: u32) -> Result<Identity> {
        let mut last = None;
        for i in 0..attempts.max(1) {
            match self.http.cmd("GetDevInfo", 0, json!({})).await {
                Ok(dev) => return Ok(parse_identity(&dev)),
                Err(e @ Error::AuthFailed) => return Err(e),
                Err(e) => last = Some(e),
            }
            if i + 1 < attempts {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        Err(last.unwrap_or(Error::Disconnected))
    }

    /// `GetChannelstatus`, or every channel online when the firmware
    /// doesn't have it (as reolink_aio does).
    pub async fn channel_status(&self, id: &Identity) -> Vec<ChannelStatus> {
        match self.http.cmd("GetChannelstatus", 0, json!({})).await {
            Ok(v) => parse_channel_status(&v),
            Err(e) => {
                debug!(host = %self.host, "GetChannelstatus unavailable ({e}); every channel counts as online");
                (0..id.channel_count)
                    .map(|channel| ChannelStatus {
                        channel,
                        name: None,
                        online: true,
                        model: None,
                    })
                    .collect()
            }
        }
    }

    /// The device's cameras with what each can do (`GetChannelstatus` +
    /// `GetAbility`). `added` is left false: the hub knows.
    pub async fn channels(&self, id: &Identity) -> Result<Vec<DeviceChannel>> {
        let status = self.channel_status(id).await;
        let ability = self
            .http
            .cmd("GetAbility", 0, json!({ "User": { "userName": self.creds.username } }))
            .await?;
        Ok(list_channels(&status, &ability))
    }

    /// The Baichuan session, logging in again when it closed. After a
    /// failed login, callers within [`RETRY_LOGIN_AFTER`] get the same
    /// failure: an NVR's channels reconnecting together log in once.
    pub async fn baichuan(&self) -> Result<BaichuanClient> {
        let mut guard = self.bc.lock().await;
        if let Some(bc) = guard.as_ref()
            && !bc.is_closed()
        {
            return Ok(bc.clone());
        }
        if let Some((at, failure)) = *self.last_failure.lock().expect("poisoned")
            && at.elapsed() < RETRY_LOGIN_AFTER
        {
            return Err(match failure {
                Failure::Auth => Error::AuthFailed,
                Failure::Offline => Error::Disconnected,
            });
        }
        match BaichuanClient::connect(&self.host, self.bc_port, &self.creds).await {
            Ok(bc) => {
                // One line per login: an NVR's channels should share one.
                info!(host = %self.host, holders = self.holders(), "logged in over Baichuan");
                *self.last_failure.lock().expect("poisoned") = None;
                *guard = Some(bc.clone());
                Ok(bc)
            }
            Err(e) => {
                let failure = if matches!(e, Error::AuthFailed) {
                    Failure::Auth
                } else {
                    Failure::Offline
                };
                *self.last_failure.lock().expect("poisoned") = Some((Instant::now(), failure));
                Err(e)
            }
        }
    }

    /// The hub's network changed (ADR 0048): a connection that failed
    /// before says nothing about now, so the next caller connects again
    /// instead of getting that failure for [`RETRY_LOGIN_AFTER`]. A refused
    /// login is kept: it would be refused again, and wrong logins count
    /// toward the camera's lockout.
    pub fn network_changed(&self) {
        let mut last = self.last_failure.lock().expect("poisoned");
        if matches!(*last, Some((_, Failure::Offline))) {
            *last = None;
        }
    }

    /// Pushes from the device (every channel's). The session subscribes
    /// once; a [`Push::Disconnected`] means call again.
    pub async fn events(&self) -> Result<broadcast::Receiver<Push>> {
        self.baichuan().await?.subscribe().await
    }

    /// Log out and close the session (nothing uses the device any more).
    pub(crate) async fn shutdown(&self) {
        self.http.logout().await;
        *self.bc.lock().await = None;
    }
}

/// The devices channels use, one per (host, port, login). Holds them weakly:
/// a device lives while a camera holds it.
#[derive(Default)]
pub struct Devices {
    map: std::sync::Mutex<HashMap<DeviceKey, Weak<ReolinkDevice>>>,
}

impl Devices {
    pub(crate) fn get(&self, key: &DeviceKey) -> Option<Arc<ReolinkDevice>> {
        let mut map = self.map.lock().expect("poisoned");
        map.retain(|_, d| d.strong_count() > 0);
        map.get(key).and_then(Weak::upgrade)
    }

    /// Keep `device` for `key`, unless another one got there first (two
    /// channels added at once): that one is used and `device` is dropped.
    pub(crate) fn insert(&self, key: DeviceKey, device: ReolinkDevice) -> Arc<ReolinkDevice> {
        let mut map = self.map.lock().expect("poisoned");
        if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
            return existing;
        }
        let device = Arc::new(device);
        map.insert(key, Arc::downgrade(&device));
        device
    }

    /// Devices some camera still holds.
    pub fn live(&self) -> usize {
        let map = self.map.lock().expect("poisoned");
        map.values().filter(|d| d.strong_count() > 0).count()
    }
}

/// `GetDevInfo` → what the device is. NVR, WIFI_NVR and HOMEHUB in
/// `exactType` or `type` hold channels; HOMEHUB is a Home Hub.
pub fn parse_identity(dev: &Value) -> Identity {
    let d = &dev["DevInfo"];
    let s = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let types = [d["exactType"].as_str().unwrap_or("IPC"), d["type"].as_str().unwrap_or("IPC")];
    let kind = if types.contains(&"HOMEHUB") {
        Some(DeviceKind::Hub)
    } else if types.iter().any(|t| matches!(*t, "NVR" | "WIFI_NVR")) {
        Some(DeviceKind::Nvr)
    } else {
        None
    };
    Identity {
        kind,
        name: s(&d["name"]).unwrap_or_else(|| "Camera".to_string()),
        model: s(&d["model"]),
        firmware: s(&d["firmVer"]),
        serial: s(&d["serial"]),
        channel_count: d["channelNum"].as_u64().map_or(1, |n| n.min(u64::from(u8::MAX)) as u8),
    }
}

/// `GetChannelstatus` → its channels. reolink_aio ignores the names "0" and
/// "1" some firmware reports.
pub fn parse_channel_status(value: &Value) -> Vec<ChannelStatus> {
    let s = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let mut out: Vec<ChannelStatus> = value["status"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let channel = u8::try_from(c["channel"].as_u64()?).ok()?;
            Some(ChannelStatus {
                channel,
                name: s(&c["name"]).filter(|n| n != "0" && n != "1"),
                online: c["online"].as_u64() == Some(1),
                model: s(&c["typeInfo"]),
            })
        })
        .collect();
    out.sort_by_key(|c| c.channel);
    out.dedup_by_key(|c| c.channel);
    out
}

/// A channel's name: the device's, else "Channel N" (1-based, as Reolink's
/// apps show them).
pub fn channel_name(status: &ChannelStatus) -> String {
    status
        .name
        .clone()
        .unwrap_or_else(|| format!("Channel {}", u16::from(status.channel) + 1))
}

/// The channel listing the app chooses from.
pub fn list_channels(status: &[ChannelStatus], ability: &Value) -> Vec<DeviceChannel> {
    status
        .iter()
        .map(|s| {
            let mut caps = capabilities(Abilities::channel(ability, s.channel), None, None);
            // Every channel of an NVR or Home Hub serves snapshots
            // (reolink_aio adds them for each stream channel).
            caps.snapshot = s.online;
            DeviceChannel {
                channel: s.channel,
                name: channel_name(s),
                online: s.online,
                model: s.model.clone(),
                added: false,
                capabilities: caps,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_nvrs_and_home_hubs_like_reolink_aio() {
        let kind = |exact: &str, ty: &str| parse_identity(&json!({ "DevInfo": { "exactType": exact, "type": ty, "channelNum": 4 } })).kind;
        assert_eq!(kind("NVR", "NVR"), Some(DeviceKind::Nvr));
        assert_eq!(kind("WIFI_NVR", "NVR"), Some(DeviceKind::Nvr));
        assert_eq!(kind("IPC", "HOMEHUB"), Some(DeviceKind::Hub), "either field says it");
        assert_eq!(kind("HOMEHUB", "NVR"), Some(DeviceKind::Hub));
        assert_eq!(kind("IPC", "IPC"), None);
        // Older cameras send neither.
        let old = parse_identity(&json!({ "DevInfo": { "name": "Porch", "model": "RLC-410" } }));
        assert_eq!((old.kind, old.channel_count, old.name.as_str()), (None, 1, "Porch"));
        let unnamed = parse_identity(&json!({ "DevInfo": { "name": " ", "channelNum": 300 } }));
        assert_eq!((unnamed.name.as_str(), unnamed.channel_count), ("Camera", 255));
    }

    #[test]
    fn channel_status_ignores_placeholder_names_and_sorts() {
        let status = parse_channel_status(&json!({ "count": 3, "status": [
            { "channel": 2, "name": "1", "online": 1 },
            { "channel": 0, "name": " Gate ", "online": 1, "typeInfo": "RLC-510A" },
            { "channel": 1, "online": 0 },
            { "channel": 0, "name": "duplicate", "online": 0 },
            { "name": "no channel", "online": 1 }
        ]}));
        assert_eq!(status.len(), 3);
        assert_eq!(status[0].name.as_deref(), Some("Gate"));
        assert_eq!(status[0].model.as_deref(), Some("RLC-510A"));
        assert!(status[0].online && !status[1].online);
        assert_eq!(channel_name(&status[2]), "Channel 3");
    }

    #[test]
    fn devices_are_kept_while_held() {
        let devices = Devices::default();
        let creds = Credentials {
            username: "admin".into(),
            password: "pw".into(),
        };
        let device = || ReolinkDevice::known("10.0.0.9", 9000, creds.clone(), 443, 554).unwrap();
        let key = DeviceKey::new("10.0.0.9", 9000, &creds);
        let first = devices.insert(key.clone(), device());
        // Two channels added at once: the second device isn't kept.
        let second = devices.insert(key.clone(), device());
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(devices.live(), 1);
        // Another login is another device.
        let viewer = Credentials {
            username: "viewer".into(),
            password: "pw".into(),
        };
        assert!(devices.get(&DeviceKey::new("10.0.0.9", 9000, &viewer)).is_none());
        drop((first, second));
        assert!(devices.get(&key).is_none());
        assert_eq!(devices.live(), 0);
    }

    /// A failed connection is remembered for 2 s so an NVR's channels log
    /// in once; after a network change (ADR 0048) the next caller connects
    /// again. A refused login is kept.
    #[tokio::test]
    async fn a_network_change_forgets_a_failed_connection_but_not_a_refused_login() {
        // A port that takes each connection and closes it: every login fails.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let a = Arc::clone(&accepted);
        tokio::spawn(async move {
            while let Ok((conn, _)) = listener.accept().await {
                a.fetch_add(1, Ordering::SeqCst);
                drop(conn);
            }
        });
        let creds = Credentials {
            username: "admin".into(),
            password: "pw".into(),
        };
        let device = ReolinkDevice::known("127.0.0.1", port, creds, 443, 554).unwrap();
        assert!(device.baichuan().await.is_err());
        assert_eq!(accepted.load(Ordering::SeqCst), 1);
        assert!(device.baichuan().await.is_err());
        assert_eq!(accepted.load(Ordering::SeqCst), 1, "remembered: not tried again");

        device.network_changed();
        assert!(device.baichuan().await.is_err());
        assert_eq!(accepted.load(Ordering::SeqCst), 2, "tried again after the network changed");

        *device.last_failure.lock().unwrap() = Some((Instant::now(), Failure::Auth));
        device.network_changed();
        assert!(matches!(device.baichuan().await, Err(Error::AuthFailed)));
        assert_eq!(accepted.load(Ordering::SeqCst), 2, "a refused login isn't tried again");
    }
}
