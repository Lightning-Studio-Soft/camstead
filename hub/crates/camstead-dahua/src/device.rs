//! One Dahua device (a camera, a recorder, a doorbell) and what its
//! channels share: the login, who it is, and one event stream.
//!
//! A recorder's channels are one device: one login (recorders cap their
//! sessions and lock a login out after a few failures), and one event
//! stream, since attaching answers every channel's events whoever asked
//! (rroller/dahua found an NVR's eleven channels holding eleven streams).
//! Each camera keeps the events whose `index` is its channel.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind};
use reqwest::Method;
use serde_json::json;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::client::{Client, Error, Opts};
use crate::events::{Event, Parts, parse_part, payload};
use crate::kv::Table;

/// Who the device is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// `getDeviceType` (`IPC-HDW3849H-AS-PV`, `IP4M-1041B`, `NVR4108HS-8P-4KS2`).
    pub model: Option<String>,
    /// `getSystemInfo`'s `updateSerial`: the Dahua model behind an OEM name.
    pub dahua_model: Option<String>,
    /// `getVendor` (`Dahua`, `Amcrest`, `General` for neutral firmware).
    pub vendor: Option<String>,
    /// `getSoftwareVersion`'s version (`2.800.0000000.8.R`).
    pub firmware: Option<String>,
    /// Its build date (`2021-07-12`).
    pub build: Option<String>,
    pub serial: Option<String>,
    /// `getMachineName`.
    pub name: Option<String>,
    /// `getDeviceClass` (`IPC`, `NVR`, `XVR`, `VTO`, `SD`…).
    pub class: Option<String>,
    /// Each channel's title, from `ChannelTitle` (one for a camera).
    pub channels: Vec<String>,
}

impl Identity {
    pub fn recorder(&self) -> bool {
        self.class.as_deref().is_some_and(|c| {
            let c = c.to_ascii_uppercase();
            ["NVR", "XVR", "DVR", "HCVR", "HDVR", "EVS"].iter().any(|k| c.contains(k))
        })
    }

    /// A door station or video doorbell (Dahua VTO, Amcrest AD110/AD410,
    /// Imou DB6x).
    pub fn doorbell(&self) -> bool {
        let model = self.model.as_deref().unwrap_or("").to_ascii_uppercase();
        self.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("VTO"))
            || ["VTO", "AD110", "AD410", "AD310", "DB6", "DB1"]
                .iter()
                .any(|m| model.starts_with(m))
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len().max(1)
    }

    /// "Amcrest IP4M-1041B": the vendor when the model doesn't say it and
    /// the firmware isn't neutral.
    pub fn display_model(&self) -> Option<String> {
        let model = self.model.clone().or_else(|| self.dahua_model.clone())?;
        match self.vendor.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) if !v.eq_ignore_ascii_case("general") && !model.to_ascii_lowercase().contains(&v.to_ascii_lowercase()) => {
                Some(format!("{v} {model}"))
            }
            _ => Some(model),
        }
    }
}

/// `version=2.800.0000000.8.R,build:2021-07-12` → the version and the date.
pub fn software_version(t: &Table) -> (Option<String>, Option<String>) {
    let Some(v) = t.get("version") else {
        return (None, None);
    };
    let (version, build) = match v.split_once(',') {
        Some((a, b)) => (a, b.trim().strip_prefix("build:").map(str::trim)),
        None => (v, None),
    };
    let version = Some(version.trim().to_string()).filter(|s| !s.is_empty());
    (version, build.filter(|b| !b.is_empty()).map(str::to_string))
}

/// Firmware built before July 2021 lets anyone in (CVE-2021-33044 and
/// 33045, exploited at scale in 2026): worth a warning in the log.
pub fn vulnerable_build(build: &str) -> bool {
    let digits: String = build.chars().filter(char::is_ascii_digit).take(6).collect();
    digits.len() == 6 && digits.as_str() < "202107"
}

/// One device, shared by its cameras.
pub struct DahuaDevice {
    pub client: Arc<Client>,
    identity: tokio::sync::Mutex<Option<(Instant, Identity)>>,
    attach: tokio::sync::Mutex<Option<broadcast::WeakSender<Arc<Event>>>>,
    cache: Mutex<HashMap<String, (Instant, Table)>>,
}

/// How long who the device is stays known.
const IDENTITY_TTL: Duration = Duration::from_secs(300);

impl DahuaDevice {
    pub fn new(client: Client) -> Self {
        Self {
            client: Arc::new(client),
            identity: tokio::sync::Mutex::new(None),
            attach: tokio::sync::Mutex::new(None),
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// A read shared by the device's channels for `ttl` (the `Encode`
    /// table holds every channel's).
    pub async fn table(&self, pq: &str, ttl: Duration) -> Result<Table, Error> {
        if let Some((at, t)) = self.cache.lock().expect("poisoned").get(pq)
            && at.elapsed() < ttl
        {
            return Ok(t.clone());
        }
        let t = self.client.get_table(pq).await?;
        self.cache
            .lock()
            .expect("poisoned")
            .insert(pq.to_string(), (Instant::now(), t.clone()));
        Ok(t)
    }

    /// After a write: nothing read before it is trusted.
    pub fn forget(&self) {
        self.cache.lock().expect("poisoned").clear();
    }

    /// Who the device is. The first read of a login is the one a `403`
    /// refuses too ([`Opts::verify`]).
    pub async fn identity(&self, fresh: bool) -> Result<Identity, Error> {
        let mut slot = self.identity.lock().await;
        if !fresh
            && let Some((at, id)) = slot.as_ref()
            && at.elapsed() < IDENTITY_TTL
        {
            return Ok(id.clone());
        }
        let c = &self.client;
        let verify = Opts {
            verify: true,
            ..Opts::default()
        };
        let info = match c.get_text("/cgi-bin/magicBox.cgi?action=getSystemInfo", verify).await {
            Ok(text) => Table::parse(&text),
            Err(Error::NotFound(_)) => {
                // Old firmware without it: the device type must answer.
                match c.get_text("/cgi-bin/magicBox.cgi?action=getDeviceType", verify).await {
                    Ok(_) => Table::default(),
                    Err(Error::NotFound(_)) => {
                        return Err(Error::Unanswerable(
                            "the camera's CGI is off (its web page: Network, Access Platform or Advanced, CGI)".into(),
                        ));
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        };
        // The rest is what it is: a refused login stops everything, an
        // answer the firmware doesn't have leaves a field empty.
        let read = |pq: &'static str| async move {
            match c.get_table(pq).await {
                Ok(t) => Ok(Some(t)),
                Err(e) if e.is_auth() => Err(e),
                Err(e) => {
                    debug!(camera = %c.endpoint().host, "{pq}: {e}");
                    Ok(None)
                }
            }
        };
        let s = |t: &Option<Table>, k: &str| {
            t.as_ref()
                .and_then(|t| t.get(k))
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        let device_type = read("/cgi-bin/magicBox.cgi?action=getDeviceType").await?;
        let version = read("/cgi-bin/magicBox.cgi?action=getSoftwareVersion").await?;
        let vendor = read("/cgi-bin/magicBox.cgi?action=getVendor").await?;
        let machine = read("/cgi-bin/magicBox.cgi?action=getMachineName").await?;
        let class = read("/cgi-bin/magicBox.cgi?action=getDeviceClass").await?;
        let titles = read("/cgi-bin/configManager.cgi?action=getConfig&name=ChannelTitle").await?;
        let (firmware, build) = version.as_ref().map(software_version).unwrap_or_default();
        let info = Some(info);
        let mut channels: Vec<String> = match &titles {
            Some(t) => t
                .indexes("table.ChannelTitle")
                .into_iter()
                .map(|i| {
                    t.get(&format!("table.ChannelTitle[{i}].Name"))
                        .map(|n| n.replace('|', " ").trim().to_string())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| format!("Channel {}", i + 1))
                })
                .collect(),
            None => Vec::new(),
        };
        if channels.is_empty() {
            let inputs = read("/cgi-bin/devVideoInput.cgi?action=getCollect").await?;
            let n = inputs
                .as_ref()
                .and_then(|t| t.int("result"))
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(1);
            channels = (1..=n.clamp(1, 256)).map(|i| format!("Channel {i}")).collect();
        }
        channels.truncate(256);
        let id = Identity {
            model: s(&device_type, "type").or_else(|| s(&info, "deviceType")),
            dahua_model: s(&info, "updateSerial"),
            vendor: s(&vendor, "vendor"),
            firmware,
            build,
            serial: s(&info, "serialNumber"),
            name: s(&machine, "name"),
            class: s(&class, "class"),
            channels,
        };
        if let Some(b) = &id.build
            && vulnerable_build(b)
        {
            warn!(
                camera = %c.endpoint().host,
                build = %b,
                "this Dahua firmware was built before July 2021: CVE-2021-33044/33045 let anyone log in; update it"
            );
        }
        *slot = Some((Instant::now(), id.clone()));
        Ok(id)
    }

    /// A recorder's channels for `choose_channel`; `online` from
    /// `getCameraState` where the recorder has it.
    pub async fn listing(&self, id: &Identity) -> DeviceChannels {
        let states = match self
            .client
            .post_json("/cgi-bin/api/LogicDeviceManager/getCameraState", &json!({ "uniqueChannels": [-1] }))
            .await
        {
            Ok(v) => v["states"].as_array().cloned().unwrap_or_default(),
            Err(e) => {
                debug!(camera = %self.client.endpoint().host, "getCameraState: {e}; every channel counts as online");
                Vec::new()
            }
        };
        let online = |ch: usize| {
            states
                .iter()
                .find(|s| s["channel"].as_u64().and_then(|n| usize::try_from(n).ok()) == Some(ch))
                .map_or(states.is_empty(), |s| s["connectionState"].as_str() == Some("Connected"))
        };
        DeviceChannels {
            kind: DeviceKind::Nvr,
            name: id.name.clone().unwrap_or_else(|| "Recorder".into()),
            model: id.display_model(),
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

    /// The device's events, every channel's: the stream that's open, or a
    /// new one. Its receiver closes when the stream ends; ask again.
    pub async fn subscribe(&self) -> Result<broadcast::Receiver<Arc<Event>>, Error> {
        let mut slot = self.attach.lock().await;
        if let Some(tx) = slot.as_ref().and_then(broadcast::WeakSender::upgrade) {
            return Ok(tx.subscribe());
        }
        let t = self.client.timing();
        let pq = format!("/cgi-bin/eventManager.cgi?action=attach&codes=[All]&heartbeat={}", t.heartbeat);
        let resp = self
            .client
            .send(
                Method::GET,
                &pq,
                None,
                Opts {
                    long: true,
                    ..Opts::default()
                },
            )
            .await?;
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let (tx, rx) = broadcast::channel(64);
        *slot = Some(tx.downgrade());
        let host = self.client.endpoint().host.clone();
        info!(camera = %host, "Dahua events: attached");
        tokio::spawn(read_events(resp, content_type, tx, t.stall, host));
        Ok(rx)
    }
}

/// Reads the event stream until it ends, goes quiet past `stall`, or nobody
/// listens; each event goes to every subscriber.
async fn read_events(mut resp: reqwest::Response, content_type: String, tx: broadcast::Sender<Arc<Event>>, stall: Duration, host: String) {
    let mut parts = Parts::new(&content_type);
    let why = loop {
        if tx.receiver_count() == 0 {
            break "nobody listens".to_string();
        }
        match tokio::time::timeout(stall, resp.chunk()).await {
            Err(_) => break format!("nothing for {} s", stall.as_secs()),
            Ok(Err(e)) => break format!("cut ({e})"),
            Ok(Ok(None)) => break "the camera closed it".to_string(),
            Ok(Ok(Some(chunk))) => {
                for part in parts.push(&chunk) {
                    for event in parse_part(&payload(&part)) {
                        let _ = tx.send(Arc::new(event));
                    }
                }
            }
        }
    };
    info!(camera = %host, "Dahua events: stream ended ({why})");
}

/// The devices cameras use, one per login. Held weakly: a device lives
/// while a camera holds it.
#[derive(Default)]
pub struct Devices {
    map: Mutex<HashMap<String, Weak<DahuaDevice>>>,
}

impl Devices {
    pub fn get(&self, key: &str) -> Option<Arc<DahuaDevice>> {
        let mut map = self.map.lock().expect("poisoned");
        map.retain(|_, d| d.strong_count() > 0);
        map.get(key).and_then(Weak::upgrade)
    }

    /// `device` for `key`, unless another got there first.
    pub fn insert(&self, key: String, device: DahuaDevice) -> Arc<DahuaDevice> {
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

    #[test]
    fn versions_models_and_old_firmware() {
        let (v, b) = software_version(&Table::parse("version=2.800.0000000.8.R,build:2021-07-12\n"));
        assert_eq!((v.as_deref(), b.as_deref()), (Some("2.800.0000000.8.R"), Some("2021-07-12")));
        assert_eq!(software_version(&Table::parse("version=2.212.0000.0.R\n")).1, None);
        assert!(vulnerable_build("2020-11-03"));
        assert!(!vulnerable_build("2021-07-12"));
        assert!(!vulnerable_build("unknown"));
        let id = Identity {
            model: Some("IP4M-1041B".into()),
            vendor: Some("Amcrest".into()),
            ..Default::default()
        };
        assert_eq!(id.display_model().as_deref(), Some("Amcrest IP4M-1041B"));
        let general = Identity {
            model: Some("IPC-T5442TM-AS".into()),
            vendor: Some("General".into()),
            ..Default::default()
        };
        assert_eq!(general.display_model().as_deref(), Some("IPC-T5442TM-AS"));
        let nvr = Identity {
            class: Some("NVR".into()),
            ..Default::default()
        };
        assert!(nvr.recorder());
        assert_eq!(nvr.channel_count(), 1);
        let ad = Identity {
            model: Some("AD410".into()),
            ..Default::default()
        };
        assert!(ad.doorbell());
    }
}
