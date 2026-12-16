//! `DvripFactory` and `DvripCamera`: the hub's driver for Xiongmai's DVRIP.
//!
//! Adding a camera: log in (one try, see `client`), read who it is and its
//! channels (a kit answers `choose_channel`), the channel's encoders, its
//! RTSP port, whether it turns and keeps presets, the kinds it detects, and
//! whether it answers `OPSNAP`. What a restart needs is kept in `extra`.
//!
//! Video stays RTSP, at the path Xiongmai documents with the login inside
//! it (`/user=…&password=…&channel=N&stream=0.sdp?real_stream`). The link
//! is built with `{user}`/`{pass}` and filled only for the RTSP client
//! (`camstead_rtsp::link`): never stored, never logged.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::api::{Capabilities, Detection, PtzCaps, PtzRequest, StreamId, StreamInfo};
use camstead_core::codec::{CameraCodec, CodecRequest};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_core::ptz::{PtzPreset, PtzPresets};
use camstead_rtsp::link;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::client::{Endpoint, Error, Guard, PORT, Timing, login_key};
use crate::device::{Device, Devices, Identity, optional};
use crate::encode::{self, Encode};
use crate::events::{Activity, Alarm, Kind, Status, detections_of, kind};
use crate::frame::msg;
use crate::ptz;

pub const BRAND: &str = "xiongmai";

/// DVRIP's port: only Xiongmai boards open it.
pub const DISCOVERY_PORT: u16 = PORT;

/// How long the probe waits for the port.
const PROBE_WAIT: Duration = Duration::from_millis(1500);

const SIMPLIFY: &str = "Simplify.Encode";
const PRESETS: &str = "Uart.PTZPreset";

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    /// DVRIP's port.
    port: u16,
    rtsp_port: u16,
    /// 0-based; `None` for a device that is one camera.
    channel: Option<u8>,
    /// The device's channels (alarms are filtered by channel when > 1).
    channels: usize,
    /// It serves a sub stream of its own (`stream=1`).
    sub: bool,
    ptz: bool,
    presets: bool,
    snapshot: bool,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({
            "port": self.port, "rtspPort": self.rtsp_port, "channel": self.channel, "channels": self.channels,
            "sub": self.sub, "ptz": self.ptz, "presets": self.presets, "snapshot": self.snapshot,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let b = |k: &str| v[k].as_bool().unwrap_or(false);
        Some(Self {
            port: v["port"].as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(PORT),
            rtsp_port: v["rtspPort"].as_u64().and_then(|n| u16::try_from(n).ok())?,
            channel: v["channel"].as_u64().and_then(|n| u8::try_from(n).ok()),
            channels: v["channels"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(1).max(1),
            sub: v["sub"].as_bool().unwrap_or(true),
            ptz: b("ptz"),
            presets: b("presets"),
            snapshot: v["snapshot"].as_bool().unwrap_or(true),
        })
    }
}

/// The RTSP link of `stream` (0 main, 1 extra), with the login left as
/// `{user}`/`{pass}`.
fn stream_link(host: &str, rtsp_port: u16, channel: u8, stream: u8) -> String {
    format!(
        "rtsp://{host}:{rtsp_port}/user={}&password={}&channel={}&stream={stream}.sdp?real_stream",
        link::USER,
        link::PASS,
        u32::from(channel) + 1
    )
}

/// `NetWork.RTSP`'s port (`Server.Port`, or `Port`).
fn rtsp_port_of(v: &Value) -> Option<u16> {
    let v = match v {
        Value::Array(rows) => rows.first()?,
        other => other,
    };
    [v.pointer("/Server/Port"), v.get("Port"), v.get("RTSPPort")]
        .into_iter()
        .flatten()
        .find_map(|p| p.as_u64().and_then(|n| u16::try_from(n).ok()))
        .filter(|p| *p > 0)
}

pub struct DvripFactory {
    devices: Devices,
    guard: Arc<Guard>,
    timing: Timing,
}

impl Default for DvripFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl DvripFactory {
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

    fn device(&self, ep: &Endpoint, username: &str, password: &str) -> Arc<Device> {
        let key = login_key(ep, username, password);
        if let Some(d) = self.devices.get(&key) {
            return d;
        }
        self.devices.insert(
            key,
            Device::new(ep.clone(), username, password, Arc::clone(&self.guard), self.timing),
        )
    }
}

/// What one channel is: its info for the hub and what the driver keeps.
/// `snapshot`: whether it answers `OPSNAP`, when known (else one is asked
/// for); `ttl`: how old shared reads may be.
async fn channel_info(
    device: &Device,
    id: &Identity,
    channel: u8,
    listed: bool,
    snapshot: Option<bool>,
    ttl: Duration,
) -> Result<(DriverInfo, Saved), Error> {
    let multi = listed || id.channel_count() > 1;
    let simplify = optional(device.config(SIMPLIFY, ttl).await)?;
    let enc = simplify.as_ref().map(|s| Encode::parse(s, channel)).unwrap_or_default();
    let capability = if enc.any_h265() {
        optional(device.ability("EncodeCapability", Duration::from_secs(300)).await)?
    } else {
        None
    };
    let codec_switch = encode::encoders(&enc, capability.as_ref()).iter().any(encode::Encoder::switchable);
    let rtsp_port = optional(device.config("NetWork.RTSP", Duration::from_secs(60)).await)?
        .as_ref()
        .and_then(rtsp_port_of)
        .unwrap_or(554);
    let function = optional(device.ability("SystemFunction", Duration::from_secs(300)).await)?;
    let uart = optional(device.config("Uart.PTZ", Duration::from_secs(300)).await)?;
    let turns = ptz::has_ptz(function.as_ref(), uart.as_ref(), channel);
    let presets = turns
        && optional(device.config(PRESETS, ttl).await)?
            .as_ref()
            .is_some_and(|v| ptz::presets(v, channel).is_some());
    let snapshot = match snapshot {
        Some(known) => known,
        None => match device.snapshot(channel).await {
            Ok(_) => true,
            Err(e) if e.is_auth() => return Err(e),
            Err(e @ (Error::Missing(_) | Error::Forbidden | Error::Declined(_) | Error::Bad(_))) => {
                info!(camera = %device.endpoint.host, "no snapshots over DVRIP here: {e}");
                false
            }
            // It didn't answer in time: the hub tries later.
            Err(_) => true,
        },
    };
    if !enc
        .main
        .iter()
        .chain(enc.sub())
        .any(|f| matches!(f.codec().as_str(), "h264" | "h265"))
        && simplify.is_some()
    {
        warn!(camera = %device.endpoint.host, "no H.264 or H.265 stream on this channel");
    }
    let caps = Capabilities {
        ptz: turns.then_some(PtzCaps {
            pan: true,
            tilt: true,
            presets,
            ..Default::default()
        }),
        audio: enc.plays_audio(),
        snapshot,
        detections: detections_of(function.as_ref()),
        codec_switch,
        ..Default::default()
    };
    let name = if multi {
        id.title(channel).unwrap_or_else(|| format!("Channel {}", u32::from(channel) + 1))
    } else {
        id.title(0).unwrap_or_else(|| "Xiongmai camera".into())
    };
    let saved = Saved {
        port: device.endpoint.port,
        rtsp_port,
        channel: multi.then_some(channel),
        channels: id.channel_count(),
        sub: enc.has_sub(),
        ptz: turns,
        presets,
        snapshot,
    };
    let info = DriverInfo {
        name,
        model: id.model.clone(),
        firmware: id.firmware.clone(),
        // A recorder's serial is the recorder's, not the camera's.
        serial: if multi { None } else { id.serial.clone() },
        capabilities: caps,
        streams: enc.streams(),
        channel: multi.then_some(channel),
        extra: saved.to_json(),
        factory_login: false,
    };
    Ok((info, saved))
}

#[async_trait]
impl DriverFactory for DvripFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    fn discovery_port(&self) -> Option<u16> {
        Some(DISCOVERY_PORT)
    }

    /// Its own port, 34567, takes a connection. Nothing is sent: on some
    /// boards an unauthenticated request counts as a failed login. An
    /// address typed with another port is only [`Self::guess`]ed at: an
    /// open port there is just as likely another brand's web or RTSP port.
    async fn probe(&self, host: &str) -> bool {
        let ep = Endpoint::parse(host);
        ep.port == PORT && port_open(&ep).await
    }

    /// The typed port takes a connection, once no brand recognised it (a
    /// board whose DVRIP port was moved).
    async fn guess(&self, host: &str) -> bool {
        port_open(&Endpoint::parse(host)).await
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
        let ep = Endpoint::parse(&req.host);
        let device = self.device(&ep, &req.username, &req.password);
        let added = async {
            let id = device.identity(true).await?;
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
            let listed = chosen.is_some() && count > 1;
            let (mut info, saved) = channel_info(&device, &id, channel, listed, None, Duration::from_secs(3)).await?;
            info.factory_login = req.username == "admin" && req.password.is_empty();
            Ok((id, info, saved))
        }
        .await;
        let (id, info, saved) = match added {
            Ok(a) => a,
            Err(e) => {
                device.settle().await;
                return Err(e);
            }
        };
        if info.factory_login {
            warn!(camera = %ep.host, "the camera takes admin with no password: set one in XMEye or iCSee");
        }
        info!(
            camera = %ep.host,
            model = ?info.model,
            kind = ?id.device_type,
            channel = ?saved.channel,
            streams = ?info.streams.iter().map(|s| (s.id.as_str(), s.codec.clone(), s.width, s.height)).collect::<Vec<_>>(),
            "Xiongmai camera connected"
        );
        let camera = DvripCamera::new(ep.host.clone(), device, saved);
        Ok((Arc::new(camera), info))
    }

    /// A login of its own (never the session cameras share), read, logged out.
    async fn check_login(&self, req: &ConnectRequest) -> Result<DriverInfo, DriverError> {
        let ep = Endpoint::parse(&req.host);
        let device = Device::new(ep, &req.username, &req.password, Arc::clone(&self.guard), self.timing);
        let r = async {
            let id = device.identity(true).await?;
            let channel = req.options["channel"].as_u64().and_then(|n| u8::try_from(n).ok());
            let (info, _) = channel_info(
                &device,
                &id,
                channel.unwrap_or(0),
                channel.is_some() && id.channel_count() > 1,
                Some(true),
                Duration::ZERO,
            )
            .await?;
            Ok::<_, Error>(info)
        }
        .await;
        device.settle().await;
        Ok(r?)
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Xiongmai details missing".into()))?;
        let mut ep = Endpoint::parse(host);
        ep.port = saved.port;
        let device = self.device(&ep, username, password);
        Ok(Arc::new(DvripCamera::new(ep.host.clone(), device, saved)))
    }
}

/// One channel of a DVRIP device.
pub struct DvripCamera {
    host: String,
    device: Arc<Device>,
    saved: Mutex<Saved>,
    /// The move running, so its stop names it.
    moving: Mutex<Option<&'static str>>,
    closed: AtomicBool,
}

impl DvripCamera {
    fn new(host: String, device: Arc<Device>, saved: Saved) -> Self {
        device.hold();
        Self {
            host,
            device,
            saved: Mutex::new(saved),
            moving: Mutex::new(None),
            closed: AtomicBool::new(false),
        }
    }

    fn saved(&self) -> Saved {
        self.saved.lock().expect("poisoned").clone()
    }

    /// 0-based.
    fn ch(&self) -> u8 {
        self.saved().channel.unwrap_or(0)
    }

    async fn control(&self, command: &str, preset: i64, step: u8) -> Result<(), DriverError> {
        self.device
            .operate(msg::PTZ, "OPPTZControl", &ptz::control(self.ch(), command, preset, step))
            .await?;
        Ok(())
    }

    fn turns(&self) -> Result<(), DriverError> {
        if self.saved().ptz {
            Ok(())
        } else {
            Err(DriverError::Unsupported("this camera doesn't turn".into()))
        }
    }

    /// `Uart.PTZPreset` now, and this channel's list in it.
    async fn read_presets(&self) -> Result<(Value, Vec<(u32, String)>), DriverError> {
        let v = self.device.config(PRESETS, Duration::ZERO).await?;
        let list = ptz::presets(&v, self.ch()).ok_or_else(|| DriverError::Unsupported("this camera doesn't list its presets".into()))?;
        Ok((v, list))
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

    async fn list_now(&self) -> Result<Vec<(u32, String)>, DriverError> {
        Ok(self.read_presets().await?.1)
    }

    /// The channel's encoders, read now.
    async fn encoders(&self) -> Result<Vec<encode::Encoder>, DriverError> {
        let simplify = self.device.config(SIMPLIFY, Duration::ZERO).await?;
        let enc = Encode::parse(&simplify, self.ch());
        let capability = optional(self.device.ability("EncodeCapability", Duration::from_secs(300)).await)?;
        Ok(encode::encoders(&enc, capability.as_ref()))
    }
}

#[async_trait]
impl CameraDriver for DvripCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        let s = self.saved();
        let n = match stream {
            StreamId::Sub if s.sub => 1,
            _ => 0,
        };
        let (username, password) = self.device.credentials();
        let template = stream_link(&self.host, s.rtsp_port, s.channel.unwrap_or(0), n);
        StreamSource {
            // The login goes into the path here, for the RTSP client only.
            url: link::fill_login(&template, username, password).into_owned(),
            username: username.to_string(),
            password: password.to_string(),
        }
    }

    /// Who it is and its streams again: the codec can change behind the
    /// hub's back (the XMEye app, a reboot).
    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let id = self.device.identity(false).await?;
        let s = self.saved();
        let (info, saved) = channel_info(
            &self.device,
            &id,
            s.channel.unwrap_or(0),
            s.channel.is_some(),
            Some(s.snapshot),
            Duration::ZERO,
        )
        .await?;
        *self.saved.lock().expect("poisoned") = saved;
        Ok(Some(info))
    }

    async fn encoder_streams(&self) -> Result<Option<Vec<StreamInfo>>, DriverError> {
        let simplify = self.device.config(SIMPLIFY, Duration::ZERO).await?;
        Ok(Some(Encode::parse(&simplify, self.ch()).streams()))
    }

    /// The channel's encoders (`Simplify.Encode`, `EncodeCapability`; ADR 0051).
    async fn video_codec(&self) -> Result<CameraCodec, DriverError> {
        Ok(encode::camera_codec(&self.encoders().await?))
    }

    /// Every H.265 encoder that takes H.264 to H.264 (size and rates as
    /// they were), the device's own `Simplify.Encode` written back with
    /// only that changed, read back.
    async fn set_video_codec(&self, codec: &str) -> Result<CameraCodec, DriverError> {
        CodecRequest { codec: codec.to_string() }.check()?;
        let before = self.encoders().await?;
        let heads: Vec<encode::Head> = before.iter().filter(|e| e.switchable()).map(|e| e.head).collect();
        if heads.is_empty() {
            return Err(DriverError::Unsupported("no H.265 encoder here takes H.264".into()));
        }
        let simplify = self.device.config(SIMPLIFY, Duration::ZERO).await?;
        let next = encode::switched(&simplify, self.ch(), &heads).ok_or(DriverError::SettingChanged)?;
        self.device.set_config(SIMPLIFY, &next).await?;
        info!(camera = %self.host, encoders = ?heads, "Xiongmai encoders to H.264");
        let switched = |list: &Vec<encode::Encoder>| !list.iter().any(|e| heads.contains(&e.head) && e.sends_h265());
        let after = self.read_back(4, || self.encoders(), switched).await?;
        if !switched(&after) {
            warn!(camera = %self.host, "an encoder still sends H.265 after the switch");
            return Err(DriverError::Other("the camera kept H.265".into()));
        }
        Ok(encode::camera_codec(&after))
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        if !self.saved().snapshot {
            return Err(DriverError::Unsupported("this camera has no snapshot over DVRIP".into()));
        }
        Ok(self.device.snapshot(self.ch()).await?)
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        self.turns()?;
        match req {
            PtzRequest::Move { direction, speed } => {
                let command = ptz::direction(*direction);
                let step = ptz::speed(*speed);
                let previous = self.moving.lock().expect("poisoned").replace(command);
                if let Some(p) = previous.filter(|p| *p != command) {
                    self.control(p, ptz::STOP, step).await?;
                }
                self.control(command, ptz::START, step).await
            }
            PtzRequest::Stop => {
                let command = self.moving.lock().expect("poisoned").take().unwrap_or("DirectionUp");
                self.control(command, ptz::STOP, ptz::speed(None)).await
            }
            PtzRequest::Preset { preset } => {
                let preset = i64::from(*preset);
                self.control("GotoPreset", preset, ptz::speed(None)).await
            }
            PtzRequest::Guard => Err(DriverError::Unsupported("this camera has no guard position here".into())),
        }
    }

    async fn ptz_presets(&self) -> Result<PtzPresets, DriverError> {
        self.turns()?;
        Ok(PtzPresets {
            presets: self
                .list_now()
                .await?
                .into_iter()
                .map(|(id, name)| PtzPreset { id, name })
                .collect(),
            max_presets: ptz::MAX_PRESETS,
            max_name_length: ptz::MAX_NAME,
        })
    }

    /// `SetPreset` in the first free number, then its name in
    /// `Uart.PTZPreset` when the device didn't keep one.
    async fn save_ptz_preset(&self, name: &str) -> Result<PtzPreset, DriverError> {
        let current = self.ptz_presets().await?;
        let name = current.name(name)?;
        let slot = (1..=u32::from(ptz::MAX_PRESETS))
            .find(|n| current.get(*n).is_none())
            .ok_or_else(|| DriverError::InvalidSetting("every preset slot is taken".into()))?;
        self.control("SetPreset", i64::from(slot), ptz::speed(None)).await?;
        self.device.forget();
        let named = |list: &Vec<(u32, String)>| list.iter().any(|(id, n)| *id == slot && *n == name);
        let mut after = self
            .read_back(4, || self.list_now(), |l: &Vec<(u32, String)>| l.iter().any(|(id, _)| *id == slot))
            .await?;
        if !named(&after) {
            let (v, _) = self.read_presets().await?;
            let next = ptz::renamed(&v, self.ch(), slot, &name).ok_or(DriverError::SettingChanged)?;
            self.device.set_config(PRESETS, &next).await?;
            after = self.read_back(6, || self.list_now(), named).await?;
        }
        match after.into_iter().find(|(id, n)| *id == slot && *n == name) {
            Some((id, name)) => Ok(PtzPreset { id, name }),
            None => Err(DriverError::SettingChanged),
        }
    }

    /// A new name in `Uart.PTZPreset`; the position isn't touched.
    async fn rename_ptz_preset(&self, id: u32, name: &str) -> Result<PtzPreset, DriverError> {
        let current = self.ptz_presets().await?;
        if current.get(id).is_none() {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        let name = current.name(name)?;
        let (v, _) = self.read_presets().await?;
        let next = ptz::renamed(&v, self.ch(), id, &name).ok_or(DriverError::SettingChanged)?;
        self.device.set_config(PRESETS, &next).await?;
        let named = |list: &Vec<(u32, String)>| list.iter().any(|(p, n)| *p == id && *n == name);
        let after = self.read_back(6, || self.list_now(), named).await?;
        match after.into_iter().find(|(p, n)| *p == id && *n == name) {
            Some((id, name)) => Ok(PtzPreset { id, name }),
            None => Err(DriverError::SettingChanged),
        }
    }

    /// `ClearPreset`, and its name out of the list if the device kept it.
    async fn delete_ptz_preset(&self, id: u32) -> Result<(), DriverError> {
        let current = self.ptz_presets().await?;
        if current.get(id).is_none() {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        self.control("ClearPreset", i64::from(id), ptz::speed(None)).await?;
        self.device.forget();
        let gone = |list: &Vec<(u32, String)>| !list.iter().any(|(p, _)| *p == id);
        let mut after = self.read_back(4, || self.list_now(), gone).await?;
        if !gone(&after) {
            let (v, _) = self.read_presets().await?;
            let next = ptz::removed(&v, self.ch(), id).ok_or(DriverError::SettingChanged)?;
            self.device.set_config(PRESETS, &next).await?;
            after = self.read_back(6, || self.list_now(), gone).await?;
        }
        if gone(&after) { Ok(()) } else { Err(DriverError::SettingChanged) }
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("no siren over DVRIP".into()))
    }

    /// The device's alarms (`AlarmSet`): this channel's, as detections.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.device.alarms().await?;
        let s = self.saved();
        let filter = s.channels > 1 || s.channel.is_some();
        let channel = s.channel.unwrap_or(0);
        let timing = self.device.timing();
        struct State {
            rx: tokio::sync::broadcast::Receiver<Arc<Alarm>>,
            activity: Activity,
            shown: BTreeSet<Detection>,
            host: String,
        }
        let state = State {
            rx,
            activity: Activity::default(),
            shown: BTreeSet::new(),
            host: self.host.clone(),
        };
        let stream = futures::stream::unfold(state, move |mut s| async move {
            loop {
                let got = match s.activity.next_end(timing.held_max) {
                    Some(end) => tokio::select! {
                        r = s.rx.recv() => Some(r),
                        () = tokio::time::sleep_until(end) => None,
                    },
                    None => Some(s.rx.recv().await),
                };
                let now = Instant::now();
                match got {
                    Some(Ok(a)) => {
                        if filter && a.channel.unwrap_or(0) != channel {
                            continue;
                        }
                        if kind(&a.event) == Kind::Tampering && a.status == Status::Start {
                            warn!(camera = %s.host, "the camera says its view is blocked (VideoBlind)");
                        }
                        debug!(camera = %s.host, event = %a.event, status = ?a.status, "DVRIP alarm");
                        s.activity.apply(&a, now, timing.pulse);
                    }
                    Some(Err(RecvError::Lagged(n))) => {
                        debug!(camera = %s.host, "DVRIP alarms: {n} missed");
                        continue;
                    }
                    Some(Err(RecvError::Closed)) => return None,
                    None => s.activity.expire(now, timing.held_max),
                }
                let active = s.activity.active(now, timing.held_max);
                if active != s.shown {
                    s.shown = active.clone();
                    return Some((DriverEvent::Detections(active), s));
                }
            }
        });
        Ok(stream.boxed())
    }

    /// The last of a device's cameras to close logs out.
    async fn close(&self) {
        if !self.closed.swap(true, Ordering::SeqCst) {
            self.device.release().await;
        }
    }
}

/// The endpoint takes a TCP connection within [`PROBE_WAIT`].
async fn port_open(ep: &Endpoint) -> bool {
    matches!(
        tokio::time::timeout(PROBE_WAIT, tokio::net::TcpStream::connect(ep.addr())).await,
        Ok(Ok(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_camera_keeps_comes_back() {
        let saved = Saved {
            port: 34567,
            rtsp_port: 554,
            channel: Some(3),
            channels: 8,
            sub: true,
            ptz: true,
            presets: false,
            snapshot: true,
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved));
        assert_eq!(Saved::from_json(&json!({})), None);
    }

    #[test]
    fn links_keep_the_login_out() {
        let l = stream_link("192.168.1.10", 554, 0, 1);
        assert_eq!(
            l,
            "rtsp://192.168.1.10:554/user={user}&password={pass}&channel=1&stream=1.sdp?real_stream"
        );
        let filled = link::fill_login(&l, "admin", "p&ss word");
        assert!(filled.contains("user=admin&password=p%26ss%20word&channel=1"), "{filled}");
        assert_eq!(
            link::redact(&filled),
            "rtsp://192.168.1.10:554/user=***&password=***&channel=1&stream=1.sdp?real_stream"
        );
        assert_eq!(rtsp_port_of(&json!({ "Server": { "Port": 8554 } })), Some(8554));
        assert_eq!(rtsp_port_of(&json!({ "Port": 0 })), None);
        assert_eq!(rtsp_port_of(&json!([{ "Port": 10554 }])), Some(10554));
    }
}
