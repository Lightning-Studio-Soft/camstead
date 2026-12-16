//! One DVRIP device (a camera, a DVR or NVR kit) and what its channels
//! share: one session (recorders cap them, and lock logins out after a few
//! wrong ones), who it is, configuration reads, and its alarms (one
//! `AlarmSet` per session answers every channel's; each camera keeps its
//! own `Channel`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use bytes::Bytes;
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::debug;

use crate::client::{Endpoint, Error, Guard, Timing};
use crate::events::Alarm;
use crate::frame::msg;
use crate::session::{Conn, Login};
use crate::snapshot;

/// Who the device is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// `SystemInfo.HardWare` (or `DeviceModel`): the board, as the maker
    /// names it (`HI3516EV300_85H50AI`); OEMs rarely change it.
    pub model: Option<String>,
    /// `SoftWareVersion` (`V5.00.R02.000529B2.10010.040600.0000000`).
    pub firmware: Option<String>,
    /// `BuildTime`.
    pub build: Option<String>,
    pub serial: Option<String>,
    /// The login's `DeviceType ` (`IPC`, `NVR`, `DVR`, `HVR`).
    pub device_type: Option<String>,
    /// `VideoInChannel`: a DVR's analogue inputs (one on a camera).
    pub analog: usize,
    /// `DigChannel`: an NVR's network cameras.
    pub digital: usize,
    /// Each channel's title (`ChannelTitle`), one per channel.
    pub channels: Vec<String>,
}

impl Identity {
    pub fn channel_count(&self) -> usize {
        self.channels.len().max(1)
    }

    /// "XMEye camera" stands in for a camera that has no title.
    pub fn title(&self, channel: u8) -> Option<String> {
        self.channels
            .get(usize::from(channel))
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    }
}

fn text(v: &Value, k: &str) -> Option<String> {
    v[k].as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "Unknown")
        .map(str::to_string)
}

fn count(v: &Value, k: &str) -> usize {
    v[k].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
}

/// Who the device is, from the login, `SystemInfo` and the titles.
pub fn identity_of(login: &Login, info: &Value, titles: Option<&Value>) -> Identity {
    let analog = count(info, "VideoInChannel");
    let digital = count(info, "DigChannel");
    let titles: Vec<String> = titles
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|t| t.as_str().or_else(|| t["Name"].as_str()).unwrap_or("").trim().to_string())
                .collect()
        })
        .unwrap_or_default();
    let n = match analog + digital {
        0 => login
            .channels
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n > 0)
            .unwrap_or(titles.len()),
        n => n,
    }
    .clamp(1, 256);
    let channels = (0..n)
        .map(|i| match titles.get(i).filter(|t| !t.is_empty()) {
            Some(t) => t.clone(),
            None => format!("Channel {}", i + 1),
        })
        .collect();
    Identity {
        model: text(info, "HardWare").or_else(|| text(info, "DeviceModel")),
        firmware: text(info, "SoftWareVersion"),
        build: text(info, "BuildTime"),
        serial: text(info, "SerialNo"),
        device_type: login.device_type.clone(),
        analog,
        digital,
        channels,
    }
}

/// An optional read: a refused login stops everything; anything the device
/// doesn't have (or didn't answer) is `None`.
pub fn optional<T>(r: Result<T, Error>) -> Result<Option<T>, Error> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_auth() => Err(e),
        Err(_) => Ok(None),
    }
}

/// One device, shared by its cameras.
pub struct Device {
    pub endpoint: Endpoint,
    username: String,
    password: String,
    guard: Arc<Guard>,
    timing: Timing,
    conn: tokio::sync::Mutex<Option<Arc<Conn>>>,
    identity: tokio::sync::Mutex<Option<(Instant, Identity)>>,
    cache: Mutex<HashMap<String, (Instant, Value)>>,
    /// Cameras holding it; the last to close logs out.
    users: AtomicUsize,
}

/// How long who the device is stays known.
const IDENTITY_TTL: Duration = Duration::from_secs(300);

impl Device {
    pub fn new(endpoint: Endpoint, username: &str, password: &str, guard: Arc<Guard>, timing: Timing) -> Self {
        Self {
            endpoint,
            username: username.to_string(),
            password: password.to_string(),
            guard,
            timing,
            conn: tokio::sync::Mutex::new(None),
            identity: tokio::sync::Mutex::new(None),
            cache: Mutex::new(HashMap::new()),
            users: AtomicUsize::new(0),
        }
    }

    pub fn credentials(&self) -> (&str, &str) {
        (&self.username, &self.password)
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    /// The session, or a new one (a login).
    pub async fn session(&self) -> Result<Arc<Conn>, Error> {
        let mut slot = self.conn.lock().await;
        if let Some(c) = slot.as_ref().filter(|c| !c.is_dead()) {
            return Ok(Arc::clone(c));
        }
        let c = Conn::open(&self.endpoint, &self.username, &self.password, &self.guard, self.timing).await?;
        *slot = Some(Arc::clone(&c));
        Ok(c)
    }

    /// A request built for the session it goes on; once more on a new
    /// session when the device ended the old one.
    pub async fn call(&self, msg: u16, body: impl Fn(&Conn) -> Value) -> Result<Value, Error> {
        let conn = self.session().await?;
        match conn.request(msg, &body(&conn)).await {
            Err(Error::Expired) => {
                let conn = self.session().await?;
                conn.request(msg, &body(&conn)).await
            }
            r => r,
        }
    }

    /// `{ "Name": name }` asked with `msg`: the answer's `name`.
    pub async fn get(&self, msg: u16, name: &str) -> Result<Value, Error> {
        let v = self.call(msg, |c| json!({ "Name": name, "SessionID": c.session_hex() })).await?;
        match &v[name] {
            Value::Null => Err(Error::Bad(format!("no {name} in the answer"))),
            found => Ok(found.clone()),
        }
    }

    async fn cached(
        &self,
        key: String,
        ttl: Duration,
        read: impl std::future::Future<Output = Result<Value, Error>>,
    ) -> Result<Value, Error> {
        if let Some((at, v)) = self.cache.lock().expect("poisoned").get(&key)
            && at.elapsed() < ttl
        {
            return Ok(v.clone());
        }
        let v = read.await?;
        self.cache.lock().expect("poisoned").insert(key, (Instant::now(), v.clone()));
        Ok(v)
    }

    /// A configuration (`CONFIG_GET`), shared by the channels for `ttl`.
    pub async fn config(&self, name: &str, ttl: Duration) -> Result<Value, Error> {
        self.cached(format!("config:{name}"), ttl, self.get(msg::CONFIG_GET, name)).await
    }

    /// What the device can do (`ABILITY_GET`: `SystemFunction`, `EncodeCapability`).
    pub async fn ability(&self, name: &str, ttl: Duration) -> Result<Value, Error> {
        self.cached(format!("ability:{name}"), ttl, self.get(msg::ABILITY_GET, name)).await
    }

    /// Writes a configuration as given (the device's own, spliced).
    pub async fn set_config(&self, name: &str, value: &Value) -> Result<(), Error> {
        let r = self
            .call(
                msg::CONFIG_SET,
                |c| json!({ "Name": name, "SessionID": c.session_hex(), name: value }),
            )
            .await;
        self.forget();
        r.map(|_| ())
    }

    /// An operation (`OPPTZControl`…): `{ "Name": name, name: value }`.
    pub async fn operate(&self, msg: u16, name: &str, value: &Value) -> Result<(), Error> {
        self.call(msg, |c| json!({ "Name": name, "SessionID": c.session_hex(), name: value }))
            .await
            .map(|_| ())
    }

    /// After a write: nothing read before it is trusted.
    pub fn forget(&self) {
        self.cache.lock().expect("poisoned").clear();
    }

    /// Who the device is (a login when there's no session).
    pub async fn identity(&self, fresh: bool) -> Result<Identity, Error> {
        let mut slot = self.identity.lock().await;
        if !fresh
            && let Some((at, id)) = slot.as_ref()
            && at.elapsed() < IDENTITY_TTL
        {
            return Ok(id.clone());
        }
        let login = self.session().await?.login().clone();
        let info = self.get(msg::SYSINFO, "SystemInfo").await?;
        let titles = optional(self.get(msg::CHANNEL_TITLE_GET, "ChannelTitle").await)?;
        let id = identity_of(&login, &info, titles.as_ref());
        *slot = Some((Instant::now(), id.clone()));
        Ok(id)
    }

    /// A recorder's channels for `choose_channel`; a network channel is
    /// online when `NetWork.ChnStatus` says `Connected`.
    pub async fn listing(&self, id: &Identity) -> DeviceChannels {
        let status = match self.config("NetWork.ChnStatus", Duration::from_secs(10)).await {
            Ok(v) => v.as_array().cloned().unwrap_or_default(),
            Err(e) => {
                debug!(camera = %self.endpoint.host, "NetWork.ChnStatus: {e}; every channel counts as online");
                Vec::new()
            }
        };
        let online = |ch: usize| {
            ch < id.analog
                || status
                    .get(ch - id.analog)
                    .is_none_or(|s| s["Status"].as_str().is_none_or(|v| v.trim().eq_ignore_ascii_case("connected")))
        };
        DeviceChannels {
            kind: DeviceKind::Nvr,
            name: id.device_type.clone().map_or_else(|| "Recorder".into(), |t| format!("XMEye {t}")),
            model: id.model.clone(),
            channels: id
                .channels
                .iter()
                .enumerate()
                .filter_map(|(i, name)| {
                    Some(DeviceChannel {
                        channel: u8::try_from(i).ok()?,
                        name: name.clone(),
                        online: online(i),
                        model: None,
                        added: false,
                        capabilities: Capabilities {
                            snapshot: true,
                            detections: vec![Detection::Motion],
                            ..Default::default()
                        },
                    })
                })
                .collect(),
        }
    }

    /// Every channel's alarms, from the session's `AlarmSet`; the receiver
    /// closes when the session ends.
    pub async fn alarms(&self) -> Result<broadcast::Receiver<Arc<Alarm>>, Error> {
        let conn = self.session().await?;
        match conn.alarms().await {
            Err(Error::Expired) => self.session().await?.alarms().await,
            r => r,
        }
    }

    /// A JPEG of `channel` (`OPSNAP`).
    pub async fn snapshot(&self, channel: u8) -> Result<Bytes, Error> {
        let conn = self.session().await?;
        let body = json!({ "Name": "OPSNAP", "SessionID": conn.session_hex(), "OPSNAP": { "Channel": channel } });
        let frames = conn.exchange(msg::SNAP, &body, snapshot::complete).await?;
        snapshot::assemble(&frames)
    }

    /// A camera holds it.
    pub fn hold(&self) {
        self.users.fetch_add(1, Ordering::SeqCst);
    }

    /// A camera let go; the last one logs out.
    pub async fn release(&self) {
        if self.users.fetch_sub(1, Ordering::SeqCst) <= 1 {
            self.users.store(0, Ordering::SeqCst);
            self.logout().await;
        }
    }

    /// Logs out when no camera holds it (an add that didn't end in one).
    pub async fn settle(&self) {
        if self.users.load(Ordering::SeqCst) == 0 {
            self.logout().await;
        }
    }

    async fn logout(&self) {
        let conn = self.conn.lock().await.take();
        if let Some(c) = conn {
            c.logout().await;
        }
    }
}

/// The devices cameras use, one per address and login. Held weakly: a
/// device lives while a camera holds it.
#[derive(Default)]
pub struct Devices {
    map: Mutex<HashMap<String, Weak<Device>>>,
}

impl Devices {
    pub fn get(&self, key: &str) -> Option<Arc<Device>> {
        let mut map = self.map.lock().expect("poisoned");
        map.retain(|_, d| d.strong_count() > 0);
        map.get(key).and_then(Weak::upgrade)
    }

    /// `device` for `key`, unless another got there first.
    pub fn insert(&self, key: String, device: Device) -> Arc<Device> {
        let mut map = self.map.lock().expect("poisoned");
        if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
            return existing;
        }
        let device = Arc::new(device);
        map.insert(key, Arc::downgrade(&device));
        device
    }

    pub fn live(&self) -> usize {
        self.map.lock().expect("poisoned").values().filter(|d| d.strong_count() > 0).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(channels: Option<u32>, kind: &str) -> Login {
        Login {
            session: 1,
            alive: Duration::from_secs(20),
            channels,
            device_type: Some(kind.into()),
        }
    }

    #[test]
    fn a_camera_and_a_kit() {
        let info = json!({ "HardWare": "50H20L_S39", "DeviceModel": "50H20L_S39", "SerialNo": "FAKE0XM0000001",
                           "SoftWareVersion": "V5.00.R02.000529B2.10010.040600.0000000", "BuildTime": "2020-04-16 16:11:57",
                           "VideoInChannel": 1, "DigChannel": 0, "HardWareVersion": "Unknown" });
        let cam = identity_of(&login(Some(1), "IPC"), &info, Some(&json!(["Porch"])));
        assert_eq!(cam.channels, vec!["Porch"]);
        assert_eq!(cam.model.as_deref(), Some("50H20L_S39"));
        assert_eq!(cam.channel_count(), 1);
        // An NVR kit: network channels, a title missing.
        let nvr = json!({ "HardWare": "XM530_NVR", "VideoInChannel": 0, "DigChannel": 4 });
        let kit = identity_of(&login(Some(4), "NVR"), &nvr, Some(&json!(["Gate", "", "Yard"])));
        assert_eq!(kit.channels, vec!["Gate", "Channel 2", "Yard", "Channel 4"]);
        assert_eq!((kit.analog, kit.digital), (0, 4));
        // No counts in SystemInfo: the login's.
        let bare = identity_of(&login(Some(8), "DVR"), &json!({}), None);
        assert_eq!(bare.channel_count(), 8);
        assert_eq!(identity_of(&login(None, "IPC"), &json!({}), None).channel_count(), 1);
    }
}
