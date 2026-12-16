//! `DahuaFactory` and `DahuaCamera`: the hub's driver for Dahua's HTTP API.
//!
//! Adding a camera: log in (one try, see `client`), read who it is, its
//! channels (a recorder answers `choose_channel`), the channel's encoder
//! (codecs, sizes), its PTZ protocol, white light and siren, speaker, lens
//! mask and the events it has. What a restart needs is kept in `extra`.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::api::{Capabilities, Detection, LightRequest, LightState, PtzRequest, StreamId};
use camstead_core::codec::{CameraCodec, CodecRequest};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource, TalkSink};
use camstead_core::ptz::{PtzPreset, PtzPresets};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::client::{Client, Endpoint, Error, Guard, Timing, login_key};
use crate::device::{DahuaDevice, Devices, Identity};
use crate::encode::{self, Encode};
use crate::events::{Activity, detections_of, is_tampering};
use crate::kv::Table;
use crate::ptz;
use crate::talk::DahuaTalk;

pub const BRAND: &str = "dahua";

/// Dahua's private protocol (DVRIP): only Dahua-made devices open it.
pub const DISCOVERY_PORT: u16 = 37777;

/// The longest preset name written (the HTTP API allows more; apps show
/// about this much).
const MAX_PRESET_NAME: u8 = 63;

const ENCODE: &str = "/cgi-bin/configManager.cgi?action=getConfig&name=Encode";
/// How long the device's `Encode` table answers for its channels.
const ENCODE_TTL: Duration = Duration::from_secs(3);

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    https: bool,
    port: Option<u16>,
    rtsp_port: u16,
    /// 0-based; `None` for a device that is one camera.
    channel: Option<u8>,
    /// The device's channels (events are filtered by channel when > 1).
    channels: usize,
    /// The extra stream used as `sub` (`subtype=`), if any.
    subtype: Option<u8>,
    talk: bool,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({
            "https": self.https, "port": self.port, "rtspPort": self.rtsp_port, "channel": self.channel,
            "channels": self.channels, "subtype": self.subtype, "talk": self.talk,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let u8_of = |k: &str| v[k].as_u64().and_then(|n| u8::try_from(n).ok());
        Some(Self {
            https: v["https"].as_bool().unwrap_or(false),
            port: v["port"].as_u64().and_then(|n| u16::try_from(n).ok()),
            rtsp_port: v["rtspPort"].as_u64().and_then(|n| u16::try_from(n).ok())?,
            channel: u8_of("channel"),
            channels: v["channels"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(1).max(1),
            subtype: u8_of("subtype"),
            talk: v["talk"].as_bool().unwrap_or(false),
        })
    }
}

pub struct DahuaFactory {
    devices: Devices,
    guard: Arc<Guard>,
    timing: Timing,
}

impl Default for DahuaFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl DahuaFactory {
    pub fn new() -> Self {
        Self::with_timing(Timing::default())
    }

    pub fn with_timing(timing: Timing) -> Self {
        Self {
            devices: Devices::default(),
            guard: Arc::new(Guard::default()),
            timing,
        }
    }

    /// Devices some camera still holds (tests).
    pub fn live_devices(&self) -> usize {
        self.devices.live()
    }

    fn device(&self, ep: &Endpoint, username: &str, password: &str) -> Result<Arc<DahuaDevice>, Error> {
        let key = login_key(ep, username, password);
        if let Some(d) = self.devices.get(&key) {
            return Ok(d);
        }
        let client = Client::new(ep.clone(), username, password, Arc::clone(&self.guard), self.timing)?;
        Ok(self.devices.insert(key, DahuaDevice::new(client)))
    }

    /// Logs in and reads who it is, over HTTP, else HTTPS when nothing
    /// listens on HTTP (HTTPS can switch itself on after an update).
    async fn open(&self, ep: Endpoint, username: &str, password: &str) -> Result<(Arc<DahuaDevice>, Identity), Error> {
        let device = self.device(&ep, username, password)?;
        match device.identity(true).await {
            Err(Error::Unreachable(_)) if !ep.https => {
                let https = ep.over_https();
                let device = self.device(&https, username, password)?;
                let id = device.identity(true).await?;
                Ok((device, id))
            }
            r => r.map(|id| (device, id)),
        }
    }
}

/// `host` without its port.
fn bare_host(host: &str) -> String {
    Endpoint::parse(host).host
}

/// An optional read: a refused login stops everything, an answer the
/// camera doesn't have is `None`.
fn optional(r: Result<Table, Error>) -> Result<Option<Table>, Error> {
    match r {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.is_auth() => Err(e),
        Err(_) => Ok(None),
    }
}

/// What one channel is: its info for the hub and what the driver keeps.
/// `encode_ttl`: how old a read of the encoder may be (a recorder's
/// channels added together share one; a refresh reads it again).
async fn channel_info(
    device: &DahuaDevice,
    id: &Identity,
    channel: u8,
    listed: bool,
    encode_ttl: Duration,
) -> Result<(DriverInfo, Saved), Error> {
    let c = &device.client;
    let n = u32::from(channel) + 1;
    let channels = id.channel_count();
    let multi = listed || channels > 1;
    let enc_table = optional(device.table(ENCODE, encode_ttl).await)?.unwrap_or_default();
    let enc = Encode::parse(&enc_table, channel);
    let max_extra = encode::max_extra(
        &optional(
            device
                .table(
                    "/cgi-bin/magicBox.cgi?action=getProductDefinition&name=MaxExtraStream",
                    Duration::from_secs(300),
                )
                .await,
        )?
        .unwrap_or_default(),
    );
    let rtsp_port = optional(
        device
            .table("/cgi-bin/configManager.cgi?action=getConfig&name=RTSP", Duration::from_secs(60))
            .await,
    )?
    .and_then(|t| t.int("table.RTSP.Port"))
    .and_then(|p| u16::try_from(p).ok())
    .filter(|p| *p > 0)
    .unwrap_or(554);
    let ptz = optional(
        c.get_table(&format!("/cgi-bin/ptz.cgi?action=getCurrentProtocolCaps&channel={n}"))
            .await,
    )?
    .map(|t| ptz::Caps::parse(&t))
    .unwrap_or_default();
    let coax = optional(
        c.get_table(&format!("/cgi-bin/coaxialControlIO.cgi?action=getStatus&channel={n}"))
            .await,
    )?
    .unwrap_or_default();
    let siren = coax.ending_ci(".speaker").is_some();
    let light = coax.ending_ci(".whitelight").is_some();
    // A recorder's channels: talk through it isn't known to work.
    let talk = !multi
        && optional(c.get_table("/cgi-bin/devAudioOutput.cgi?action=getCollect").await)?
            .and_then(|t| t.int("result"))
            .is_some_and(|n| n > 0);
    let codes: Vec<String> = optional(
        device
            .table("/cgi-bin/eventManager.cgi?action=getExposureEvents", Duration::from_secs(300))
            .await,
    )?
    .map(|t| t.with_prefix("events[").map(|(_, v)| v.to_string()).collect())
    .unwrap_or_default();
    let privacy = optional(
        device
            .table(
                "/cgi-bin/configManager.cgi?action=getConfig&name=LeLensMask",
                Duration::from_secs(60),
            )
            .await,
    )?
    .is_some_and(|t| lens_row(&t, channel).is_some());
    let streams = enc.streams(max_extra);
    if !enc.main.iter().chain(enc.sub(max_extra)).any(encode::Format::plays_video) {
        warn!(camera = %c.endpoint().host, "no H.264 or H.265 stream on this channel");
    }
    // The hub's codec switch (ADR 0051): an H.265 encoder that takes H.264.
    let encoders = if enc.main.iter().chain(enc.extra.iter().flatten()).any(|f| f.codec() == "h265") {
        let codec_caps = optional(c.get_table(&format!("/cgi-bin/encode.cgi?action=getConfigCaps&channel={n}")).await)?;
        encode::encoders(&enc, codec_caps.as_ref(), max_extra)
    } else {
        encode::encoders(&enc, None, max_extra)
    };
    let codec_switch = encoders.iter().any(encode::Encoder::switchable);
    let subtype = enc.sub_index(max_extra).and_then(|k| u8::try_from(k + 1).ok());
    let caps = Capabilities {
        ptz: ptz.to_caps(),
        siren,
        light,
        talk,
        audio: enc.plays_audio(max_extra),
        snapshot: true,
        detections: detections_of(&codes, id.doorbell()),
        privacy,
        codec_switch,
        ..Default::default()
    };
    let name = if multi {
        id.channels.get(usize::from(channel)).cloned()
    } else {
        id.name.clone().or_else(|| id.model.clone())
    }
    .unwrap_or_else(|| "Dahua camera".into());
    let saved = Saved {
        https: c.endpoint().https,
        port: c.endpoint().port,
        rtsp_port,
        channel: multi.then_some(channel),
        channels,
        subtype,
        talk,
    };
    let info = DriverInfo {
        name,
        model: id.display_model(),
        firmware: id.firmware.clone(),
        // A recorder's serial is the recorder's, not the camera's.
        serial: if multi { None } else { id.serial.clone() },
        capabilities: caps,
        streams,
        channel: multi.then_some(channel),
        extra: saved.to_json(),
        factory_login: false,
    };
    Ok((info, saved))
}

/// The `LeLensMask` row for `channel` (or the lowest one), with its state.
fn lens_row(t: &Table, channel: u8) -> Option<(usize, bool)> {
    let rows = t.indexes("table.LeLensMask");
    let row = rows
        .iter()
        .copied()
        .find(|r| *r == usize::from(channel))
        .or_else(|| rows.first().copied())?;
    t.bool(&format!("table.LeLensMask[{row}].Enable")).map(|on| (row, on))
}

/// Whether `host` answers like a Dahua: its CGI asks for a login with
/// Dahua's realm, or answers a device type with none. `None`: nothing
/// listens there.
async fn fingerprint(ep: &Endpoint) -> Option<bool> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .connect_timeout(Duration::from_millis(1500))
        .tls_danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    let resp = match http
        .get(format!("{}/cgi-bin/magicBox.cgi?action=getDeviceType", ep.base()))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) if e.is_connect() => return None,
        Err(_) => return Some(false),
    };
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Some(
            resp.headers()
                .get_all(reqwest::header::WWW_AUTHENTICATE)
                .iter()
                .filter_map(|v| v.to_str().ok())
                .any(crate::digest::dahua_realm),
        );
    }
    if resp.status().is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Some(text.lines().any(|l| l.starts_with("type=")));
    }
    Some(false)
}

#[async_trait]
impl DriverFactory for DahuaFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn discovery_port(&self) -> Option<u16> {
        Some(DISCOVERY_PORT)
    }

    async fn probe(&self, host: &str) -> bool {
        let ep = Endpoint::parse(host);
        let look = async {
            match fingerprint(&ep).await {
                Some(found) => found,
                None if !ep.https => fingerprint(&ep.over_https()).await.unwrap_or(false),
                None => false,
            }
        };
        tokio::time::timeout(Duration::from_secs(5), look).await.unwrap_or(false)
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let chosen = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let (device, id) = self.open(Endpoint::parse(&req.host), &req.username, &req.password).await?;
        let count = id.channel_count();
        if count > 1 && chosen.is_none() {
            return Err(DriverError::ChooseChannel(Box::new(device.listing(&id).await)));
        }
        let channel = chosen.unwrap_or(0);
        if usize::from(channel) >= count {
            return Err(DriverError::Unsupported(format!(
                "this device has no channel {}",
                u32::from(channel) + 1
            )));
        }
        let (info, saved) = channel_info(&device, &id, channel, chosen.is_some() && count > 1, ENCODE_TTL).await?;
        info!(
            camera = %device.client.endpoint().host,
            model = ?info.model,
            channel = ?saved.channel,
            streams = ?info.streams.iter().map(|s| (s.id.as_str(), s.codec.clone(), s.width, s.height)).collect::<Vec<_>>(),
            "Dahua camera connected"
        );
        let camera = DahuaCamera::new(bare_host(&req.host), device, saved);
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Dahua details missing".into()))?;
        let mut ep = Endpoint::parse(host);
        ep.https = saved.https;
        ep.port = saved.port.or(ep.port);
        let device = self.device(&ep, username, password).map_err(DriverError::from)?;
        Ok(Arc::new(DahuaCamera::new(bare_host(host), device, saved)))
    }
}

/// One channel of a Dahua device.
pub struct DahuaCamera {
    host: String,
    device: Arc<DahuaDevice>,
    saved: Mutex<Saved>,
    /// The move running, so its stop names it.
    moving: Mutex<Option<&'static str>>,
}

impl DahuaCamera {
    fn new(host: String, device: Arc<DahuaDevice>, saved: Saved) -> Self {
        Self {
            host,
            device,
            saved: Mutex::new(saved),
            moving: Mutex::new(None),
        }
    }

    fn saved(&self) -> Saved {
        self.saved.lock().expect("poisoned").clone()
    }

    /// 0-based.
    fn ch(&self) -> u8 {
        self.saved().channel.unwrap_or(0)
    }

    /// 1-based, as the CGI counts.
    fn n(&self) -> u32 {
        u32::from(self.ch()) + 1
    }

    fn client(&self) -> &Client {
        &self.device.client
    }

    async fn caps(&self) -> Result<ptz::Caps, DriverError> {
        let t = self
            .client()
            .get_table(&format!("/cgi-bin/ptz.cgi?action=getCurrentProtocolCaps&channel={}", self.n()))
            .await?;
        Ok(ptz::Caps::parse(&t))
    }

    async fn read_presets(&self) -> Result<Vec<(u32, String)>, DriverError> {
        let t = self
            .client()
            .get_table(&format!("/cgi-bin/ptz.cgi?action=getPresets&channel={}", self.n()))
            .await?;
        Ok(ptz::presets(&t))
    }

    /// Reads `read` up to `tries` times, half a second apart, until `ok`.
    async fn read_back<T, F, Fut>(&self, tries: u32, read: F, ok: impl Fn(&T) -> bool) -> Result<T, DriverError>
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Result<T, DriverError>>,
    {
        let mut last = read().await?;
        for _ in 1..tries {
            if ok(&last) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            last = read().await?;
        }
        Ok(last)
    }

    async fn coax(&self, kind: u8, on: bool) -> Result<(), DriverError> {
        let io = if on { 1 } else { 2 };
        self.client()
            .write(&format!(
                "/cgi-bin/coaxialControlIO.cgi?action=control&channel={}&info[0].Type={kind}&info[0].IO={io}&info[0].TriggerMode=2",
                self.n()
            ))
            .await?;
        Ok(())
    }

    async fn coax_status(&self) -> Result<Table, DriverError> {
        Ok(self
            .client()
            .get_table(&format!("/cgi-bin/coaxialControlIO.cgi?action=getStatus&channel={}", self.n()))
            .await?)
    }

    /// The channel's encoders, read now, with what each takes.
    async fn encoders(&self) -> Result<Vec<encode::Encoder>, DriverError> {
        let t = self.device.table(ENCODE, Duration::ZERO).await?;
        let enc = Encode::parse(&t, self.ch());
        let max_extra = encode::max_extra(
            &self
                .device
                .table(
                    "/cgi-bin/magicBox.cgi?action=getProductDefinition&name=MaxExtraStream",
                    Duration::from_secs(300),
                )
                .await
                .unwrap_or_default(),
        );
        let caps = optional(
            self.client()
                .get_table(&format!("/cgi-bin/encode.cgi?action=getConfigCaps&channel={}", self.n()))
                .await,
        )?;
        Ok(encode::encoders(&enc, caps.as_ref(), max_extra))
    }
}

#[async_trait]
impl CameraDriver for DahuaCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        let s = self.saved();
        let subtype = match stream {
            StreamId::Main => 0,
            StreamId::Sub => s.subtype.unwrap_or(0),
        };
        let (username, password) = self.client().credentials();
        StreamSource {
            url: format!(
                "rtsp://{}:{}/cam/realmonitor?channel={}&subtype={subtype}",
                self.host,
                s.rtsp_port,
                u32::from(s.channel.unwrap_or(0)) + 1
            ),
            username: username.to_string(),
            password: password.to_string(),
        }
    }

    /// Who it is and its streams again: the codec can change behind the
    /// hub's back (a recorder's H.265 Auto Switch, a reboot).
    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let id = self.device.identity(false).await?;
        let s = self.saved();
        let (info, saved) = channel_info(&self.device, &id, s.channel.unwrap_or(0), s.channel.is_some(), Duration::ZERO).await?;
        *self.saved.lock().expect("poisoned") = saved;
        Ok(Some(info))
    }

    /// The channel's encoders (`Encode`, `getConfigCaps`; ADR 0051).
    async fn video_codec(&self) -> Result<CameraCodec, DriverError> {
        Ok(encode::camera_codec(&self.encoders().await?))
    }

    /// Every H.265 encoder that takes H.264 to H.264 (Main profile; its size
    /// and rates stay), in one `setConfig`, read back. The hub reads the
    /// camera again a moment later (`refresh_info`).
    async fn set_video_codec(&self, codec: &str) -> Result<CameraCodec, DriverError> {
        CodecRequest { codec: codec.to_string() }.check()?;
        let before = self.encoders().await?;
        let heads: Vec<&str> = before.iter().filter(|e| e.switchable()).map(|e| e.head.as_str()).collect();
        if heads.is_empty() {
            return Err(DriverError::Unsupported("no H.265 encoder here takes H.264".into()));
        }
        self.client().write(&encode::switch_query(self.ch(), &heads)).await?;
        self.device.forget();
        info!(camera = %self.host, encoders = ?heads, "Dahua encoders to H.264");
        let switched = |list: &Vec<encode::Encoder>| !list.iter().any(|e| heads.contains(&e.head.as_str()) && e.sends_h265());
        let after = self.read_back(4, || self.encoders(), switched).await?;
        if !switched(&after) {
            warn!(camera = %self.host, "an encoder still sends H.265 after the switch");
            return Err(DriverError::Other("the camera kept H.265".into()));
        }
        Ok(encode::camera_codec(&after))
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        let jpeg = self
            .client()
            .get_bytes(&format!("/cgi-bin/snapshot.cgi?channel={}", self.n()))
            .await?;
        let jpeg = crate::snapshot::repaired(jpeg);
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(DriverError::Other("the snapshot isn't a JPEG".into()));
        }
        Ok(jpeg)
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        let n = self.n();
        match req {
            PtzRequest::Move { direction, speed } => {
                let (code, a1, a2) = ptz::move_args(*direction, ptz::speed(*speed));
                let previous = self.moving.lock().expect("poisoned").replace(code);
                if let Some(p) = previous.filter(|p| *p != code) {
                    self.client().write(&ptz::stop_query(n, p)).await?;
                }
                self.client().write(&ptz::start_query(n, code, a1.into(), a2.into())).await?;
            }
            PtzRequest::Stop => {
                let code = self.moving.lock().expect("poisoned").take().unwrap_or("Up");
                self.client().write(&ptz::stop_query(n, code)).await?;
            }
            PtzRequest::Preset { preset } => self.client().write(&ptz::goto_query(n, *preset)).await?,
            PtzRequest::Guard => return Err(DriverError::Unsupported("this camera has no guard position here".into())),
        }
        Ok(())
    }

    async fn ptz_position(&self) -> Result<Option<(i64, i64)>, DriverError> {
        match self
            .client()
            .get_table(&format!("/cgi-bin/ptz.cgi?action=getStatus&channel={}", self.n()))
            .await
        {
            Ok(t) => Ok(ptz::position(&t)),
            Err(e) if e.is_auth() => Err(e.into()),
            Err(_) => Ok(None),
        }
    }

    async fn ptz_presets(&self) -> Result<PtzPresets, DriverError> {
        let caps = self.caps().await?;
        let presets = self.read_presets().await?;
        Ok(PtzPresets {
            presets: presets.into_iter().map(|(id, name)| PtzPreset { id, name }).collect(),
            max_presets: u16::try_from(caps.preset_max.saturating_sub(caps.preset_min) + 1).unwrap_or(u16::MAX),
            max_name_length: MAX_PRESET_NAME,
        })
    }

    async fn save_ptz_preset(&self, name: &str) -> Result<PtzPreset, DriverError> {
        let caps = self.caps().await?;
        let current = self.ptz_presets().await?;
        let name = current.name(name)?;
        let slot = (caps.preset_min..=caps.preset_max)
            .find(|n| current.get(*n).is_none())
            .ok_or_else(|| DriverError::InvalidSetting("every preset slot is taken".into()))?;
        let n = self.n();
        self.client().write(&ptz::save_query(n, slot)).await?;
        self.client().write(&ptz::name_query(n, slot, &name)).await?;
        let after = self
            .read_back(
                6,
                || self.read_presets(),
                |list: &Vec<(u32, String)>| list.iter().any(|(id, nm)| *id == slot && *nm == name),
            )
            .await?;
        match after.into_iter().find(|(id, _)| *id == slot) {
            Some((id, name)) => Ok(PtzPreset { id, name }),
            None => Err(DriverError::SettingChanged),
        }
    }

    async fn rename_ptz_preset(&self, id: u32, name: &str) -> Result<PtzPreset, DriverError> {
        let current = self.ptz_presets().await?;
        if current.get(id).is_none() {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        let name = current.name(name)?;
        self.client().write(&ptz::name_query(self.n(), id, &name)).await?;
        let after = self
            .read_back(
                6,
                || self.read_presets(),
                |list: &Vec<(u32, String)>| list.iter().any(|(p, nm)| *p == id && *nm == name),
            )
            .await?;
        match after.into_iter().find(|(p, nm)| *p == id && *nm == name) {
            Some((id, name)) => Ok(PtzPreset { id, name }),
            None => Err(DriverError::SettingChanged),
        }
    }

    async fn delete_ptz_preset(&self, id: u32) -> Result<(), DriverError> {
        let current = self.ptz_presets().await?;
        if current.get(id).is_none() {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        self.client().write(&ptz::clear_query(self.n(), id)).await?;
        let after = self
            .read_back(
                6,
                || self.read_presets(),
                |list: &Vec<(u32, String)>| !list.iter().any(|(p, _)| *p == id),
            )
            .await?;
        if after.iter().any(|(p, _)| *p == id) {
            return Err(DriverError::SettingChanged);
        }
        Ok(())
    }

    /// The siren (coaxial control, type 2: the speaker's alarm). It stops by
    /// itself after 10–15 s on the models measured; `duration_seconds` stops
    /// it sooner. Never sounded by this crate's tests or QA.
    async fn siren(&self, on: bool, duration_seconds: Option<u32>) -> Result<(), DriverError> {
        self.coax(2, on).await?;
        if on && let Some(secs) = duration_seconds {
            let device = Arc::clone(&self.device);
            let n = self.n();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(u64::from(secs))).await;
                let off =
                    format!("/cgi-bin/coaxialControlIO.cgi?action=control&channel={n}&info[0].Type=2&info[0].IO=2&info[0].TriggerMode=2");
                if let Err(e) = device.client.write(&off).await {
                    warn!("siren off after {secs} s failed: {e}");
                }
            });
        }
        Ok(())
    }

    async fn light(&self) -> Result<LightState, DriverError> {
        let t = self.coax_status().await?;
        let on = t
            .ending_ci(".whitelight")
            .ok_or_else(|| DriverError::Unsupported("this camera has no white light".into()))?;
        Ok(LightState {
            on: on.eq_ignore_ascii_case("on"),
            brightness: None,
        })
    }

    async fn set_light(&self, req: &LightRequest) -> Result<LightState, DriverError> {
        self.coax(1, req.on).await?;
        self.read_back(4, || self.light(), |s: &LightState| s.on == req.on).await
    }

    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        if !self.saved().talk {
            return Err(DriverError::Unsupported("this camera has no speaker".into()));
        }
        let talk = DahuaTalk::open(Arc::clone(&self.device.client), 1).await?;
        Ok(Box::new(talk))
    }

    /// The lens mask (`LeLensMask`, Amcrest's and Imou's privacy mode).
    async fn privacy(&self) -> Result<bool, DriverError> {
        let t = self
            .device
            .table("/cgi-bin/configManager.cgi?action=getConfig&name=LeLensMask", Duration::ZERO)
            .await?;
        lens_row(&t, self.ch())
            .map(|(_, on)| on)
            .ok_or_else(|| DriverError::Unsupported("privacy mode".into()))
    }

    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        let t = self
            .device
            .table("/cgi-bin/configManager.cgi?action=getConfig&name=LeLensMask", Duration::ZERO)
            .await?;
        let (row, _) = lens_row(&t, self.ch()).ok_or_else(|| DriverError::Unsupported("privacy mode".into()))?;
        // Only Enable: the camera keeps its own schedule.
        self.client()
            .write(&format!(
                "/cgi-bin/configManager.cgi?action=setConfig&LeLensMask[{row}].Enable={on}"
            ))
            .await?;
        self.device.forget();
        self.read_back(4, || self.privacy(), |state: &bool| *state == on).await
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.device.subscribe().await?;
        let s = self.saved();
        let filter = s.channels > 1 || s.channel.is_some();
        let channel = s.channel.unwrap_or(0);
        let pulse = self.client().timing().pulse;
        struct State {
            rx: tokio::sync::broadcast::Receiver<Arc<crate::events::Event>>,
            activity: Activity,
            shown: BTreeSet<Detection>,
            /// The boxes last sent (ADR 0112): none until the camera gives some.
            shown_boxes: Vec<camstead_core::hub_zones::Position>,
            /// Detections to send after their boxes.
            pending: Option<DriverEvent>,
            host: String,
        }
        let state = State {
            rx,
            activity: Activity::default(),
            shown: BTreeSet::new(),
            shown_boxes: Vec::new(),
            pending: None,
            host: self.host.clone(),
        };
        let stream = futures::stream::unfold(state, move |mut s| async move {
            if let Some(next) = s.pending.take() {
                return Some((next, s));
            }
            loop {
                let got = match s.activity.next_end() {
                    Some(end) => tokio::select! {
                        r = s.rx.recv() => Some(r),
                        () = tokio::time::sleep_until(end) => None,
                    },
                    None => Some(s.rx.recv().await),
                };
                let now = Instant::now();
                match got {
                    Some(Ok(e)) => {
                        if filter && e.index.unwrap_or(0) != channel {
                            continue;
                        }
                        if is_tampering(&e) {
                            warn!(camera = %s.host, "the camera says its view is blocked (VideoBlind)");
                        }
                        debug!(camera = %s.host, code = %e.code, action = ?e.action, "Dahua event");
                        s.activity.apply(&e, now, pulse);
                    }
                    Some(Err(RecvError::Lagged(n))) => {
                        debug!(camera = %s.host, "Dahua events: {n} missed");
                        continue;
                    }
                    Some(Err(RecvError::Closed)) => return None,
                    None => s.activity.expire(now),
                }
                let active = s.activity.active(now);
                // Where they are first, then what (ADR 0112).
                let boxes = s.activity.positions(now);
                if boxes != s.shown_boxes {
                    s.shown_boxes.clone_from(&boxes);
                    if active != s.shown {
                        s.shown = active.clone();
                        s.pending = Some(DriverEvent::Detections(active));
                    }
                    return Some((DriverEvent::Positions(boxes), s));
                }
                if active != s.shown {
                    s.shown = active.clone();
                    return Some((DriverEvent::Detections(active), s));
                }
            }
        });
        Ok(stream.boxed())
    }

    async fn close(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_camera_keeps_comes_back() {
        let saved = Saved {
            https: false,
            port: Some(8080),
            rtsp_port: 554,
            channel: Some(3),
            channels: 8,
            subtype: Some(2),
            talk: false,
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved));
        assert_eq!(Saved::from_json(&json!({})), None);
        assert_eq!(bare_host("192.168.1.9:8080"), "192.168.1.9");
    }
}
