//! The hub's Hikvision driver (brand `hikvision`, ADR 0053).
//!
//! Adding a camera: the address is asked anonymously over HTTPS and HTTP
//! (no login, so nothing counts toward the device's lock), the login is
//! sent once (`deviceInfo`), and only if the device took it does the rest
//! follow: its streams, ports, capability documents, PTZ, two-way audio,
//! light and privacy mask, and the event linkages the hub needs. An NVR or
//! DVR answers with its channels to choose from. What a restart needs is
//! kept in `extra` (`Saved`), the HTTPS certificate's pin with it.
//!
//! An NVR's channels share one [`Device`]: one client (so one refused
//! login stops them all) and one alert stream, whose alerts each channel
//! filters by its number.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::api::{
    Capabilities, DeviceChannel, DeviceChannels, DeviceKind, LightRequest, LightState, PtzRequest, StreamId, StreamInfo,
};
use camstead_core::codec::{CameraCodec, H264};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource, TalkSink};
use camstead_core::ptz::{PtzPreset, PtzPresets};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};
use tracing::{debug, info, warn};

use crate::client::{self, Endpoint, Error, Guard, Isapi, Transport, split_host};
use crate::device::{self, Caps, DeviceInfo};
use crate::events::{self, Activity, Alert, Scanner};
use crate::streams::{self, Stream};
use crate::talk::{G711, Talk};
use crate::{auth, light, privacy, ptz, triggers};

pub const BRAND: &str = "hikvision";

/// How long the anonymous look at an address may take.
const PROBE_WAIT: Duration = Duration::from_millis(2500);
/// Without a byte for this long, the alert stream is dead (devices send a
/// heartbeat every few seconds; pyHik reads with a 60 s limit).
const SILENCE: Duration = Duration::from_secs(60);
/// Quick reconnects of the alert stream before its cameras' events end
/// (the hub then subscribes again).
const RECONNECT_WAITS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];
/// How long a camera's event subscription waits for the stream to come up.
const SUBSCRIBE_WAIT: Duration = Duration::from_secs(20);
/// Read backs after a write the camera applies a moment later.
const READ_BACKS: u32 = 6;
const READ_BACK_GAP: Duration = Duration::from_millis(500);

/// What a camera keeps (`DriverInfo::extra`) to come back without asking
/// the device again.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    pub transport: Transport,
    pub port: u16,
    /// The HTTPS certificate's SHA-256.
    pub pin: Option<String>,
    pub rtsp_port: u16,
    /// The device's channel (1-based).
    pub channel: u32,
    /// An NVR or DVR's channel.
    pub kind: Option<DeviceKind>,
    /// The sub stream exists.
    pub sub: bool,
    /// Where stream settings are (`/ISAPI/Streaming/channels`, or an NVR's
    /// `/ISAPI/ContentMgmt/StreamingProxy/channels`).
    pub stream_path: String,
    pub ptz: Option<ptz::Caps>,
    /// The two-way audio channel and its codec.
    pub talk: Option<(String, G711)>,
    /// The supplement light's modes (one of them white).
    pub light: Option<Vec<String>>,
    pub privacy: bool,
}

const STREAMING: &str = "/ISAPI/Streaming/channels";
const STREAMING_PROXY: &str = "/ISAPI/ContentMgmt/StreamingProxy/channels";

impl Saved {
    pub fn to_json(&self) -> Value {
        json!({
            "transport": self.transport.as_str(),
            "port": self.port,
            "pin": self.pin,
            "rtspPort": self.rtsp_port,
            "httpsPort": (self.transport == Transport::Https).then_some(self.port),
            "channel": self.channel,
            "kind": self.kind,
            "sub": self.sub,
            "streamPath": self.stream_path,
            "ptz": self.ptz.map(|p| json!({ "panTilt": p.pan_tilt, "zoom": p.zoom, "maxPresets": p.max_presets, "nameLength": p.name_length })),
            "talk": self.talk.as_ref().map(|(id, codec)| json!({ "channel": id, "codec": match codec { G711::MuLaw => "G.711ulaw", G711::ALaw => "G.711alaw" } })),
            "light": self.light,
            "privacy": self.privacy,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let ptz = v["ptz"].as_object().map(|p| ptz::Caps {
            pan_tilt: p.get("panTilt").and_then(Value::as_bool).unwrap_or(false),
            zoom: p.get("zoom").and_then(Value::as_bool).unwrap_or(false),
            max_presets: p
                .get("maxPresets")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
            name_length: p
                .get("nameLength")
                .and_then(Value::as_u64)
                .and_then(|n| u8::try_from(n).ok())
                .unwrap_or(32),
        });
        let talk = v["talk"]
            .as_object()
            .and_then(|t| Some((t.get("channel")?.as_str()?.to_string(), G711::parse(t.get("codec")?.as_str()?)?)));
        Some(Self {
            transport: Transport::parse(v["transport"].as_str()?)?,
            port: u16::try_from(v["port"].as_u64()?).ok()?,
            pin: v["pin"].as_str().map(str::to_string),
            rtsp_port: v["rtspPort"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(554),
            channel: v["channel"].as_u64().and_then(|c| u32::try_from(c).ok()).unwrap_or(1),
            kind: serde_json::from_value(v["kind"].clone()).ok(),
            sub: v["sub"].as_bool().unwrap_or(true),
            stream_path: v["streamPath"].as_str().unwrap_or(STREAMING).to_string(),
            ptz,
            talk,
            light: v["light"]
                .as_array()
                .map(|m| m.iter().filter_map(Value::as_str).map(str::to_string).collect()),
            privacy: v["privacy"].as_bool().unwrap_or(false),
        })
    }
}

// ------------------------------------------------------------------ device

/// Which device: the same address reached with the same login.
#[derive(Clone, PartialEq, Eq, Hash)]
struct DeviceKey {
    endpoint: Endpoint,
    username: String,
    password: String,
}

/// The alert stream's state, as its cameras see it.
#[derive(Debug, Clone, PartialEq)]
enum Feed {
    Idle,
    Connecting,
    Up,
    Down(DriverError),
}

/// One Hikvision device on the network (a camera, an NVR): its client and
/// its alert stream, shared by its channels.
pub struct Device {
    isapi: Arc<Isapi>,
    alerts: broadcast::Sender<Arc<Alert>>,
    feed: watch::Sender<Feed>,
    /// The alert reader, while one runs.
    reader: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Device {
    fn new(isapi: Isapi) -> Arc<Self> {
        Arc::new(Self {
            isapi: Arc::new(isapi),
            alerts: broadcast::channel(256).0,
            feed: watch::channel(Feed::Idle).0,
            reader: Mutex::new(None),
        })
    }

    pub fn isapi(&self) -> &Isapi {
        &self.isapi
    }

    /// A receiver of the device's alerts and of the stream's state; starts
    /// the reader when none runs.
    fn subscribe(self: &Arc<Self>) -> (broadcast::Receiver<Arc<Alert>>, watch::Receiver<Feed>) {
        let mut reader = self.reader.lock().expect("poisoned");
        let alerts = self.alerts.subscribe();
        let feed = self.feed.subscribe();
        if reader.as_ref().is_none_or(tokio::task::JoinHandle::is_finished) {
            self.feed.send_replace(Feed::Connecting);
            *reader = Some(tokio::spawn(read_alerts(Arc::clone(self))));
        }
        (alerts, feed)
    }

    /// Nobody listens: the reader stops (true). Checked under the reader's
    /// lock, so a camera subscribing meanwhile starts a new one.
    fn stop_if_unwatched(&self) -> bool {
        let mut reader = self.reader.lock().expect("poisoned");
        if self.alerts.receiver_count() > 0 {
            return false;
        }
        self.feed.send_replace(Feed::Idle);
        *reader = None;
        true
    }

    fn down(&self, e: DriverError) {
        let mut reader = self.reader.lock().expect("poisoned");
        self.feed.send_replace(Feed::Down(e));
        *reader = None;
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if let Some(r) = self.reader.get_mut().ok().and_then(Option::take) {
            r.abort();
        }
    }
}

/// Reads the device's alert stream while anyone listens: reconnects on
/// its own after a drop (or a silent connection), and gives up (its
/// cameras' events end) after [`RECONNECT_WAITS`], or at once when the
/// login was refused.
async fn read_alerts(device: Arc<Device>) {
    let mut path = events::ALERT_STREAM;
    let mut tries = 0usize;
    let host = device.isapi.endpoint().host.clone();
    loop {
        if device.stop_if_unwatched() {
            return;
        }
        let resp = match device.isapi.stream(path).await {
            Ok(r) => r,
            // Old devices answer without `/ISAPI` (pyHik).
            Err(Error::NotSupported(_)) if path == events::ALERT_STREAM => {
                path = events::OLD_ALERT_STREAM;
                continue;
            }
            Err(e @ (Error::Rejected { .. } | Error::Locked(_) | Error::NotActivated | Error::CertChanged)) => {
                return device.down(e.into());
            }
            Err(e) => match RECONNECT_WAITS.get(tries) {
                Some(wait) if *device.feed.borrow() == Feed::Up => {
                    debug!(%host, "alert stream: {e}; again in {wait:?}");
                    tries += 1;
                    tokio::time::sleep(*wait).await;
                    continue;
                }
                _ => return device.down(e.into()),
            },
        };
        if *device.feed.borrow() != Feed::Up {
            info!(%host, "alert stream up");
        }
        device.feed.send_replace(Feed::Up);
        let mut body = resp.bytes_stream();
        let mut scanner = Scanner::new();
        let mut watch = tokio::time::interval(Duration::from_secs(1));
        let mut last = tokio::time::Instant::now();
        let why = loop {
            tokio::select! {
                chunk = body.next() => match chunk {
                    Some(Ok(bytes)) => {
                        last = tokio::time::Instant::now();
                        tries = 0;
                        for alert in scanner.push(&bytes) {
                            let _ = device.alerts.send(Arc::new(alert));
                        }
                    }
                    Some(Err(e)) => break format!("dropped ({})", e.without_url()),
                    None => break "closed by the camera".to_string(),
                },
                _ = watch.tick() => {
                    if device.stop_if_unwatched() {
                        return;
                    }
                    if last.elapsed() > SILENCE {
                        break format!("silent for {} s", SILENCE.as_secs());
                    }
                }
            }
        };
        drop(body);
        match RECONNECT_WAITS.get(tries) {
            Some(wait) => {
                debug!(%host, "alert stream {why}; again in {wait:?}");
                tries += 1;
                tokio::time::sleep(*wait).await;
            }
            None => {
                warn!(%host, "alert stream {why}; giving up for now");
                return device.down(DriverError::Offline(format!("the camera's alert stream {why}")));
            }
        }
    }
}

/// The devices cameras hold, one per address and login.
#[derive(Default)]
pub struct Devices {
    map: Mutex<HashMap<DeviceKey, Weak<Device>>>,
}

impl Devices {
    fn get_or(&self, key: DeviceKey, make: impl FnOnce() -> Result<Isapi, Error>) -> Result<Arc<Device>, Error> {
        let mut map = self.map.lock().expect("poisoned");
        map.retain(|_, d| d.strong_count() > 0);
        if let Some(d) = map.get(&key).and_then(Weak::upgrade) {
            return Ok(d);
        }
        let device = Device::new(make()?);
        map.insert(key, Arc::downgrade(&device));
        Ok(device)
    }

    /// Devices some camera still holds.
    pub fn live(&self) -> usize {
        self.map.lock().expect("poisoned").values().filter(|d| d.strong_count() > 0).count()
    }
}

// ------------------------------------------------------------------ factory

/// Creates Hikvision drivers. Cameras on the same device (an NVR's
/// channels) share one connection to it, and every driver the factory
/// makes shares its [`Guard`] of refused logins.
#[derive(Default)]
pub struct HikvisionFactory {
    devices: Devices,
    guard: Arc<Guard>,
}

impl HikvisionFactory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn devices(&self) -> &Devices {
        &self.devices
    }
}

/// Where to ask: a port the owner typed, else HTTPS 443 and HTTP 80.
fn candidates(host: &str, port: Option<u16>) -> [Endpoint; 2] {
    [
        Endpoint::new(Transport::Https, host, port.unwrap_or(443)),
        Endpoint::new(Transport::Http, host, port.unwrap_or(80)),
    ]
}

/// HTTPS when it answers like Hikvision (or HTTP doesn't answer), else
/// HTTP. Anonymous: nothing counts toward the lock.
async fn choose_endpoint(host: &str, port: Option<u16>) -> Result<(Endpoint, client::Anonymous), DriverError> {
    let [https, http] = candidates(host, port);
    let (s, p) = tokio::join!(Isapi::anonymous(&https, PROBE_WAIT * 2), Isapi::anonymous(&http, PROBE_WAIT * 2));
    let pick = match (s, p) {
        (Ok(s), Ok(p)) if !s.is_hikvision() && p.is_hikvision() => (http, p),
        (Ok(s), _) => (https, s),
        (Err(_), Ok(p)) => (http, p),
        (Err(e), Err(_)) => return Err(e.into()),
    };
    if auth::user_check(&pick.1.body).not_activated {
        return Err(Error::NotActivated.into());
    }
    Ok(pick)
}

#[async_trait]
impl DriverFactory for HikvisionFactory {
    fn brand(&self) -> &'static str {
        BRAND
    }

    /// Its web server's name, its realm or ISAPI's XML, asked anonymously
    /// (SADP, Hikvision's own discovery, is the preset catalog's).
    async fn probe(&self, host: &str) -> bool {
        let (h, port) = split_host(host);
        let checks = candidates(&h, port).map(|e| async move { Isapi::anonymous(&e, PROBE_WAIT).await.is_ok_and(|a| a.is_hikvision()) });
        futures::future::join_all(checks).await.into_iter().any(|is| is)
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let channel = channel_option(req)?;
        // No factory login since V5.3 (a new device is activated with its
        // own password): an empty one would only cost a try.
        if req.password.is_empty() {
            return Err(DriverError::AuthFailed);
        }
        let (host, port) = split_host(&req.host);
        let (endpoint, _) = choose_endpoint(&host, port).await?;
        let key = DeviceKey {
            endpoint: endpoint.clone(),
            username: req.username.clone(),
            password: req.password.clone(),
        };
        let device = self
            .devices
            .get_or(key, || {
                Isapi::new(endpoint, &req.username, &req.password, None, Arc::clone(&self.guard))
            })
            .map_err(DriverError::from)?;
        connect_on(&device, &host, channel, true).await
    }

    /// A device of its own: an open client says nothing about whether a
    /// new password works.
    async fn check_login(&self, req: &ConnectRequest) -> Result<DriverInfo, DriverError> {
        if req.password.is_empty() {
            return Err(DriverError::AuthFailed);
        }
        let (host, port) = split_host(&req.host);
        let (endpoint, _) = choose_endpoint(&host, port).await?;
        let device =
            Device::new(Isapi::new(endpoint, &req.username, &req.password, None, Arc::clone(&self.guard)).map_err(DriverError::from)?);
        connect_on(&device, &host, channel_option(req)?, false).await.map(|(_, info)| info)
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Hikvision details missing".into()))?;
        let (host, _) = split_host(host);
        let endpoint = Endpoint::new(saved.transport, &host, saved.port);
        let key = DeviceKey {
            endpoint: endpoint.clone(),
            username: username.to_string(),
            password: password.to_string(),
        };
        let pin = saved.pin.clone();
        let device = self
            .devices
            .get_or(key, || Isapi::new(endpoint, username, password, pin, Arc::clone(&self.guard)))
            .map_err(DriverError::from)?;
        Ok(Arc::new(HikvisionCamera::new(&host, device, saved)))
    }
}

/// `options.channel` (0-based, as the hub numbers channels).
fn channel_option(req: &ConnectRequest) -> Result<Option<u8>, DriverError> {
    match &req.options["channel"] {
        Value::Null => Ok(None),
        v => v
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into())),
    }
}

/// A login refused, a lock, an inactive device or a changed certificate
/// stop everything; anything else only leaves a feature out.
fn fatal(e: &Error) -> bool {
    matches!(
        e,
        Error::Rejected { .. } | Error::Locked(_) | Error::NotActivated | Error::CertChanged
    )
}

/// An optional read: `None` when it failed for a reason other than a
/// [`fatal`] one.
fn optional<T>(r: Result<T, Error>, what: &str) -> Result<Option<T>, DriverError> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if fatal(&e) => Err(e.into()),
        Err(e) => {
            debug!("{what}: {e}");
            Ok(None)
        }
    }
}

/// Names devices ship with, not worth showing.
fn generic_name(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n.is_empty()
        || [
            "ip camera",
            "ipcamera",
            "ipdome",
            "network video recorder",
            "embedded net dvr",
            "camera 01",
        ]
        .contains(&n.as_str())
}

/// The first connection of a camera, or a channel of an NVR.
async fn connect_on(
    device: &Arc<Device>,
    host: &str,
    channel: Option<u8>,
    adding: bool,
) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
    // The login, once: refused, nothing else is sent.
    let text = device.isapi.get("/ISAPI/System/deviceInfo").await.map_err(|e| match e {
        Error::NotSupported(_) => DriverError::Unsupported("this device has no ISAPI (not a Hikvision camera?)".into()),
        e => e.into(),
    })?;
    let info = device::parse_device_info(&text).map_err(|e| DriverError::Other(format!("deviceInfo: {e}")))?;
    if let Some(cves) = info.known_exploited() {
        warn!(
            %host,
            firmware = ?info.firmware,
            built = ?info.firmware_date,
            "this camera's firmware has known-exploited flaws ({cves}): update it, or keep it off the internet"
        );
    }
    let (channel, listed) = if info.is_recorder() {
        let listed = list_channels(device, &info).await?;
        match channel {
            None => {
                info!(%host, channels = listed.len(), "a Hikvision recorder with several cameras");
                return Err(DriverError::ChooseChannel(Box::new(DeviceChannels {
                    kind: DeviceKind::Nvr,
                    name: info.name.clone().filter(|n| !generic_name(n)).unwrap_or_else(|| "NVR".into()),
                    model: info.model.clone(),
                    channels: listed.iter().map(|(c, _)| c.clone()).collect(),
                })));
            }
            Some(n) => {
                let id = u32::from(n) + 1;
                let found = listed.into_iter().find(|(_, d)| d.id == id).map(|(_, d)| d);
                if found.is_none() {
                    return Err(DriverError::Unsupported(format!("this recorder has no channel {n}")));
                }
                (id, found)
            }
        }
    } else {
        match channel {
            None | Some(0) => (1, None),
            Some(n) => return Err(DriverError::Unsupported(format!("this camera has no channel {n}"))),
        }
    };
    let reading = read_channel(device, &info, channel, listed.is_some()).await?;
    if adding {
        notify_center(device, channel).await?;
    }
    let camera = HikvisionCamera::new(host, Arc::clone(device), reading.saved.clone());
    let info = reading.driver_info(&info, listed.as_ref());
    Ok((Arc::new(camera), info))
}

/// An NVR's channels (and a hybrid DVR's analog inputs) for the owner to
/// choose from.
async fn list_channels(device: &Device, info: &DeviceInfo) -> Result<Vec<(DeviceChannel, device::Channel)>, DriverError> {
    let isapi = &device.isapi;
    let (proxied, status, analog) = tokio::join!(
        isapi.get("/ISAPI/ContentMgmt/InputProxy/channels"),
        isapi.get("/ISAPI/ContentMgmt/InputProxy/channels/status"),
        async {
            if info.has_analog_inputs() {
                isapi.get("/ISAPI/System/Video/inputs/channels").await
            } else {
                Err(Error::NotSupported("analog inputs".into()))
            }
        }
    );
    let mut channels = Vec::new();
    if let Some(text) = optional(analog, "analog inputs")? {
        channels.extend(device::parse_channels(&text));
    }
    if let Some(text) = optional(proxied, "IP channels")? {
        let online = optional(status, "IP channel status")?
            .map(|s| device::parse_online(&s))
            .unwrap_or_default();
        channels.extend(device::parse_channels(&text).into_iter().map(|mut c| {
            if let Some((_, up)) = online.iter().find(|(id, _)| *id == c.id) {
                c.online = *up;
            }
            c
        }));
    }
    channels.sort_by_key(|c| c.id);
    channels.dedup_by_key(|c| c.id);
    Ok(channels
        .into_iter()
        .filter_map(|c| {
            let channel = u8::try_from(c.id.checked_sub(1)?).ok()?;
            Some((
                DeviceChannel {
                    channel,
                    name: c.name.clone().unwrap_or_else(|| format!("Channel {}", c.id)),
                    online: c.online,
                    model: c.model.clone(),
                    added: false,
                    capabilities: Capabilities {
                        snapshot: c.online,
                        detections: vec![camstead_core::api::Detection::Motion],
                        ..Capabilities::default()
                    },
                },
                c,
            ))
        })
        .collect())
}

/// Adds "Notify Surveillance Center" where the hub's events lack it.
async fn notify_center(device: &Device, channel: u32) -> Result<(), DriverError> {
    let Some(text) = optional(device.isapi.get("/ISAPI/Event/triggers").await, "event triggers")? else {
        return Ok(());
    };
    let mut added = Vec::new();
    for (id, body) in triggers::missing_center(&text, channel) {
        match device.isapi.put(&format!("/ISAPI/Event/triggers/{id}"), Some(body)).await {
            Ok(_) => added.push(id),
            Err(e) if fatal(&e) => return Err(e.into()),
            Err(e) => warn!(trigger = %id, "couldn't make the camera send this event to the hub: {e}"),
        }
    }
    if !added.is_empty() {
        info!(?added, "the camera now sends these events to the hub (Notify Surveillance Center)");
    }
    Ok(())
}

/// Everything the hub reads of a channel.
struct Reading {
    saved: Saved,
    main: Option<Stream>,
    sub: Option<Stream>,
    caps: Caps,
    device_type: Option<String>,
    codec_switch: bool,
}

impl Reading {
    fn capabilities(&self) -> Capabilities {
        let ptz = self.saved.ptz.and_then(|p| p.hub());
        Capabilities {
            ptz,
            light: self.saved.light.is_some(),
            talk: self.saved.talk.is_some(),
            audio: self.main.as_ref().is_some_and(Stream::audio_supported) || self.sub.as_ref().is_some_and(Stream::audio_supported),
            snapshot: true,
            detections: self.caps.detections(self.device_type.as_deref()),
            privacy: self.saved.privacy,
            codec_switch: self.codec_switch,
            ..Capabilities::default()
        }
    }

    fn streams(&self) -> Vec<StreamInfo> {
        let fallback = |id| StreamInfo {
            id,
            codec: "h264".into(),
            width: 0,
            height: 0,
            fps: 0,
            bitrate_kbps: 0,
        };
        let mut out = vec![
            self.main
                .as_ref()
                .map_or_else(|| fallback(StreamId::Main), |s| s.info(StreamId::Main)),
        ];
        if self.saved.sub {
            out.push(self.sub.as_ref().map_or_else(|| fallback(StreamId::Sub), |s| s.info(StreamId::Sub)));
        }
        out
    }

    fn driver_info(&self, info: &DeviceInfo, channel: Option<&device::Channel>) -> DriverInfo {
        let with_brand = |m: &str| format!("{} {m}", device::brand_of(m));
        let (name, model, firmware, serial) = match channel {
            // An NVR's channel: the camera's name and model as the NVR
            // lists them; the recorder's firmware and serial aren't the
            // camera's.
            Some(c) => (
                c.name.clone().unwrap_or_else(|| format!("Channel {}", c.id)),
                c.model.as_deref().map(with_brand),
                None,
                None,
            ),
            None => (
                info.name
                    .clone()
                    .filter(|n| !generic_name(n))
                    .or_else(|| info.model.clone())
                    .unwrap_or_else(|| "Hikvision camera".into()),
                info.model.as_deref().map(with_brand),
                info.firmware.as_ref().map(|f| match &info.firmware_date {
                    Some(d) => format!("{f} {d}"),
                    None => f.clone(),
                }),
                info.serial.clone(),
            ),
        };
        DriverInfo {
            name,
            model,
            firmware,
            serial,
            capabilities: self.capabilities(),
            streams: self.streams(),
            channel: self.saved.kind.map(|_| u8::try_from(self.saved.channel - 1).unwrap_or(0)),
            extra: self.saved.to_json(),
            // Hikvision has no factory login (activation sets the password).
            factory_login: false,
        }
    }
}

/// Reads a stream's `StreamingChannel`, from the camera or (an NVR) its
/// proxy: the text, and where it was.
async fn stream_text(isapi: &Isapi, id: u32, proxy_first: bool) -> Result<(String, &'static str), Error> {
    let order = if proxy_first {
        [STREAMING_PROXY, STREAMING]
    } else {
        [STREAMING, STREAMING_PROXY]
    };
    let mut last = Error::NotSupported("stream settings".into());
    for base in order {
        match isapi.get(&format!("{base}/{id}")).await {
            Ok(t) => return Ok((t, base)),
            Err(e @ Error::NotSupported(_)) => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

async fn read_channel(device: &Device, info: &DeviceInfo, channel: u32, recorder: bool) -> Result<Reading, DriverError> {
    let isapi = &device.isapi;
    let main_id = streams::stream_id(channel, StreamId::Main);
    let sub_id = streams::stream_id(channel, StreamId::Sub);
    // What only a camera of its own answers for itself.
    let own = move |path: String| async move {
        if recorder {
            Err(Error::NotSupported(path))
        } else {
            isapi.get(&path).await
        }
    };
    let ptz_path = format!("/ISAPI/PTZCtrl/channels/{channel}/capabilities");
    let (main, sub, ports, system_caps, smart_caps, ptz_caps, talk, light_caps, mask) = tokio::join!(
        stream_text(isapi, main_id, recorder),
        stream_text(isapi, sub_id, recorder),
        isapi.get("/ISAPI/Security/adminAccesses"),
        own("/ISAPI/System/capabilities".into()),
        isapi.get("/ISAPI/Smart/capabilities"),
        isapi.get(&ptz_path),
        own("/ISAPI/System/TwoWayAudio/channels".into()),
        own(format!("/ISAPI/Image/channels/{channel}/supplementLight/capabilities")),
        own(format!("/ISAPI/System/Video/inputs/channels/{channel}/privacyMask")),
    );
    let main = optional(main, "main stream")?;
    let sub = optional(sub, "sub stream")?;
    let stream_path = main
        .as_ref()
        .map_or(if recorder { STREAMING_PROXY } else { STREAMING }, |(_, p)| *p);
    let parse = |s: Option<(String, &str)>, what: &str| match s {
        Some((t, _)) => streams::parse_stream(&t).inspect_err(|e| warn!("{what}: {e}")).ok(),
        None => None,
    };
    let main = parse(main, "main stream");
    let sub_exists = sub.is_some() || recorder;
    let sub = parse(sub, "sub stream");
    // The codec switch (ADR 0051): a stream in H.265 that can send H.264.
    let mut codec_switch = false;
    for (stream, id) in [(&main, main_id), (&sub, sub_id)] {
        if let Some(s) = stream.as_ref().filter(|s| s.codec == camstead_core::codec::H265) {
            let options = optional(stream_options(isapi, stream_path, id).await, "stream capabilities")?.unwrap_or_default();
            codec_switch |= streams::switchable(s, &options);
        }
    }
    let ports = optional(ports, "ports")?;
    let rtsp_port = ports.as_deref().map_or(554, device::rtsp_port);
    let system_caps = optional(system_caps, "capabilities")?;
    let smart_caps = optional(smart_caps, "smart capabilities")?;
    let caps = Caps::read(&[system_caps.as_deref().unwrap_or(""), smart_caps.as_deref().unwrap_or("")]);
    let ptz = optional(ptz_caps, "PTZ")?
        .as_deref()
        .and_then(ptz::parse_caps)
        .filter(|c| c.pan_tilt);
    let talk = optional(talk, "two-way audio")?.as_deref().and_then(crate::talk::parse_channels);
    let light = optional(light_caps, "supplement light")?.as_deref().and_then(light::modes);
    let privacy = optional(mask, "privacy mask")?.is_some_and(|m| privacy::is_on(&m).is_ok());
    let isapi_endpoint = isapi.endpoint();
    let saved = Saved {
        transport: isapi_endpoint.transport,
        port: isapi_endpoint.port,
        pin: isapi.certificate(),
        rtsp_port,
        channel,
        kind: recorder.then_some(DeviceKind::Nvr),
        sub: sub_exists,
        stream_path: stream_path.to_string(),
        ptz,
        talk,
        light,
        privacy,
    };
    Ok(Reading {
        saved,
        main,
        sub,
        caps,
        device_type: info.device_type.clone(),
        codec_switch,
    })
}

/// The codecs a stream can send, from its capabilities.
async fn stream_options(isapi: &Isapi, base: &str, id: u32) -> Result<Vec<String>, Error> {
    Ok(streams::codec_options(&isapi.get(&format!("{base}/{id}/capabilities")).await?))
}

// ------------------------------------------------------------------ camera

pub struct HikvisionCamera {
    host: String,
    device: Arc<Device>,
    saved: Mutex<Saved>,
    /// The light's mode before the hub turned it white (what "off" means).
    light_off: Mutex<Option<String>>,
    /// Settings writes, one at a time.
    writing: tokio::sync::Mutex<()>,
}

impl HikvisionCamera {
    fn new(host: &str, device: Arc<Device>, saved: Saved) -> Self {
        Self {
            host: host.to_string(),
            device,
            saved: Mutex::new(saved),
            light_off: Mutex::new(None),
            writing: tokio::sync::Mutex::new(()),
        }
    }

    fn saved(&self) -> Saved {
        self.saved.lock().expect("poisoned").clone()
    }

    fn isapi(&self) -> &Isapi {
        &self.device.isapi
    }

    fn channel(&self) -> u32 {
        self.saved.lock().expect("poisoned").channel
    }

    fn ptz_caps(&self) -> Result<ptz::Caps, DriverError> {
        self.saved()
            .ptz
            .ok_or_else(|| DriverError::Unsupported("this camera can't move".into()))
    }

    fn ptz_path(&self, rest: &str) -> String {
        format!("/ISAPI/PTZCtrl/channels/{}/{rest}", self.channel())
    }

    fn stream_path(&self, stream: StreamId) -> String {
        let saved = self.saved();
        format!("{}/{}", saved.stream_path, streams::stream_id(saved.channel, stream))
    }

    /// Each stream as it is now and the codecs it can send; the hub's codec
    /// view of them (ADR 0051).
    async fn read_codec(&self) -> Result<(CameraCodec, Vec<(StreamId, Stream, Vec<String>)>), DriverError> {
        let mut ids = vec![StreamId::Main];
        if self.saved().sub {
            ids.push(StreamId::Sub);
        }
        let mut read = Vec::new();
        for id in ids {
            let path = self.stream_path(id);
            let text = self.isapi().get(&path).await.map_err(DriverError::from)?;
            let s = streams::parse_stream(&text).map_err(DriverError::Other)?;
            let options = match self.isapi().get(&format!("{path}/capabilities")).await {
                Ok(c) => streams::codec_options(&c),
                Err(e) if fatal(&e) => return Err(e.into()),
                Err(_) => Vec::new(),
            };
            read.push((id, s, options));
        }
        let codec = CameraCodec {
            encoders: read.iter().map(|(id, s, o)| streams::encoder(s, o, *id)).collect(),
            can_switch: read.iter().any(|(_, s, o)| streams::switchable(s, o)),
        };
        Ok((codec, read))
    }

    async fn presets_now(&self) -> Result<(PtzPresets, ptz::Caps), DriverError> {
        let caps = self.ptz_caps()?;
        let text = self.isapi().get(&self.ptz_path("presets")).await.map_err(DriverError::from)?;
        Ok((ptz::parse_presets(&text, &caps).map_err(DriverError::Other)?, caps))
    }

    /// Reads the presets until `done` says the write shows (the camera
    /// lists a change a moment after it answered).
    async fn presets_until(&self, done: impl Fn(&PtzPresets) -> bool) -> Result<PtzPresets, DriverError> {
        let mut last = None;
        for _ in 0..READ_BACKS {
            let (p, _) = self.presets_now().await?;
            if done(&p) {
                return Ok(p);
            }
            last = Some(p);
            tokio::time::sleep(READ_BACK_GAP).await;
        }
        Err(DriverError::Other(format!(
            "the camera didn't show the change ({} presets read back)",
            last.map_or(0, |p| p.presets.len())
        )))
    }

    /// Waits for the motors to stop (two positions 0.4 s apart agree);
    /// a camera that doesn't report them gets 3 s.
    async fn settle(&self) {
        let mut last: Option<(i64, i64)> = None;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(400)).await;
            match self.ptz_position().await {
                Ok(Some(p)) if last == Some(p) => return,
                Ok(Some(p)) => last = Some(p),
                _ => {
                    tokio::time::sleep(Duration::from_millis(2600)).await;
                    return;
                }
            }
        }
    }

    async fn mask(&self) -> Result<String, DriverError> {
        if !self.saved().privacy {
            return Err(DriverError::Unsupported("privacy mode".into()));
        }
        self.isapi()
            .get(&format!("/ISAPI/System/Video/inputs/channels/{}/privacyMask", self.channel()))
            .await
            .map_err(DriverError::from)
    }

    fn light_modes(&self) -> Result<Vec<String>, DriverError> {
        self.saved().light.ok_or_else(|| DriverError::Unsupported("light".into()))
    }

    fn light_path(&self) -> String {
        format!("/ISAPI/Image/channels/{}/supplementLight", self.channel())
    }
}

#[async_trait]
impl CameraDriver for HikvisionCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        let saved = self.saved();
        let stream = if saved.sub { stream } else { StreamId::Main };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        StreamSource {
            url: format!(
                "rtsp://{host}:{}/Streaming/Channels/{}",
                saved.rtsp_port,
                streams::stream_id(saved.channel, stream)
            ),
            username: self.isapi().username().to_string(),
            password: self.isapi().password().to_string(),
        }
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let text = self.isapi().get("/ISAPI/System/deviceInfo").await.map_err(DriverError::from)?;
        let info = device::parse_device_info(&text).map_err(DriverError::Other)?;
        let saved = self.saved();
        let channel = if saved.kind.is_some() {
            list_channels(&self.device, &info)
                .await?
                .into_iter()
                .find(|(_, c)| c.id == saved.channel)
                .map(|(_, c)| c)
        } else {
            None
        };
        let mut reading = read_channel(&self.device, &info, saved.channel, saved.kind.is_some()).await?;
        // What was learnt when the camera was added stays.
        reading.saved.pin = saved.pin.clone().or(reading.saved.pin);
        *self.saved.lock().expect("poisoned") = reading.saved.clone();
        Ok(Some(reading.driver_info(&info, channel.as_ref())))
    }

    async fn video_codec(&self) -> Result<CameraCodec, DriverError> {
        Ok(self.read_codec().await?.0)
    }

    /// Every stream in H.265 that can send H.264 is switched (Smart Codec
    /// and SVC off), then read back until the camera shows it.
    async fn set_video_codec(&self, codec: &str) -> Result<CameraCodec, DriverError> {
        if codec != H264 {
            return Err(DriverError::InvalidSetting("the hub switches cameras to h264 only".into()));
        }
        let _turn = self.writing.lock().await;
        let (_, read) = self.read_codec().await?;
        let mut switched = Vec::new();
        let mut restart = false;
        for (id, _, _) in read.iter().filter(|(_, s, o)| streams::switchable(s, o)) {
            let path = self.stream_path(*id);
            let text = self.isapi().get(&path).await.map_err(DriverError::from)?;
            let body = streams::switch_codec(&text, "H.264").map_err(DriverError::Other)?;
            match self.isapi().put(&path, Some(body)).await {
                Ok(_) => {}
                Err(Error::RebootRequired) => restart = true,
                Err(e) => return Err(e.into()),
            }
            info!(host = %self.host, stream = id.as_str(), "stream switched to H.264");
            switched.push(*id);
        }
        if switched.is_empty() {
            return Err(DriverError::Unsupported("no H.265 stream here takes H.264".into()));
        }
        // The encoder restarts: read until it says H.264.
        for _ in 0..READ_BACKS {
            let (now, _) = self.read_codec().await?;
            let done = now
                .encoders
                .iter()
                .filter(|e| e.stream.is_some_and(|s| switched.contains(&s)))
                .all(|e| e.codec == H264);
            if done {
                return Ok(now);
            }
            tokio::time::sleep(READ_BACK_GAP).await;
        }
        warn!(host = %self.host, ?switched, "stream still H.265 after the switch");
        Err(DriverError::Other(if restart {
            "the camera takes H.264 after a restart".into()
        } else {
            "the camera kept H.265".into()
        }))
    }

    async fn snapshot(&self, stream: StreamId) -> Result<Bytes, DriverError> {
        let saved = self.saved();
        let id = streams::stream_id(saved.channel, stream);
        let mut paths = vec![format!("/ISAPI/Streaming/channels/{id}/picture")];
        if saved.kind.is_some() {
            // NVRs (pyHik).
            paths.push(format!("{STREAMING_PROXY}/{id}/picture"));
        }
        let mut last = DriverError::Unsupported("snapshots".into());
        for path in paths {
            match self.isapi().get_bytes(&path).await {
                Ok(jpeg) if jpeg.starts_with(&[0xff, 0xd8]) => return Ok(jpeg),
                Ok(_) => last = DriverError::Other("the snapshot isn't a JPEG".into()),
                Err(e @ Error::NotSupported(_)) => last = e.into(),
                Err(e) => return Err(e.into()),
            }
        }
        Err(last)
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        let caps = self.ptz_caps()?;
        match req {
            PtzRequest::Move { direction, speed } => {
                let body = ptz::continuous_body(ptz::velocity(*direction, *speed));
                self.isapi().put(&self.ptz_path("continuous"), Some(body)).await
            }
            PtzRequest::Stop => {
                self.isapi()
                    .put(&self.ptz_path("continuous"), Some(ptz::continuous_body((0, 0))))
                    .await
            }
            PtzRequest::Preset { preset } => {
                if ptz::special(*preset) || *preset == 0 || *preset > caps.max_presets {
                    return Err(DriverError::InvalidSetting("no such preset".into()));
                }
                self.isapi().put(&self.ptz_path(&format!("presets/{preset}/goto")), None).await
            }
            PtzRequest::Guard => return Err(DriverError::Unsupported("guard position".into())),
        }
        .map(|_| ())
        .map_err(DriverError::from)
    }

    async fn ptz_position(&self) -> Result<Option<(i64, i64)>, DriverError> {
        if self.saved().ptz.is_none() {
            return Ok(None);
        }
        match self.isapi().get(&self.ptz_path("status")).await {
            Ok(t) => Ok(ptz::parse_position(&t)),
            Err(e) if fatal(&e) => Err(e.into()),
            Err(_) => Ok(None),
        }
    }

    async fn ptz_presets(&self) -> Result<PtzPresets, DriverError> {
        Ok(self.presets_now().await?.0)
    }

    async fn save_ptz_preset(&self, name: &str) -> Result<PtzPreset, DriverError> {
        let _turn = self.writing.lock().await;
        let (presets, caps) = self.presets_now().await?;
        let name = presets.name(name)?;
        let id = ptz::free_id(&presets, &caps).ok_or_else(|| DriverError::InvalidSetting("the camera keeps no more presets".into()))?;
        self.isapi()
            .put(&self.ptz_path(&format!("presets/{id}")), Some(ptz::preset_body(id, &name)))
            .await
            .map_err(DriverError::from)?;
        let after = self.presets_until(|p| p.get(id).is_some_and(|s| s.name == name)).await?;
        after.get(id).cloned().ok_or(DriverError::SettingChanged)
    }

    /// Hikvision saves a preset's position with its name: the camera goes
    /// to the preset first and the name is saved there once it stopped.
    async fn rename_ptz_preset(&self, id: u32, name: &str) -> Result<PtzPreset, DriverError> {
        let _turn = self.writing.lock().await;
        let (presets, _) = self.presets_now().await?;
        if presets.get(id).is_none() {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        let name = presets.name(name)?;
        self.isapi()
            .put(&self.ptz_path(&format!("presets/{id}/goto")), None)
            .await
            .map_err(DriverError::from)?;
        self.settle().await;
        self.isapi()
            .put(&self.ptz_path(&format!("presets/{id}")), Some(ptz::preset_body(id, &name)))
            .await
            .map_err(DriverError::from)?;
        let after = self.presets_until(|p| p.get(id).is_some_and(|s| s.name == name)).await?;
        after.get(id).cloned().ok_or(DriverError::SettingChanged)
    }

    async fn delete_ptz_preset(&self, id: u32) -> Result<(), DriverError> {
        let _turn = self.writing.lock().await;
        let (presets, _) = self.presets_now().await?;
        if presets.get(id).is_none() {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        self.isapi()
            .delete(&self.ptz_path(&format!("presets/{id}")))
            .await
            .map_err(DriverError::from)?;
        self.presets_until(|p| p.get(id).is_none()).await.map(|_| ())
    }

    /// Active Deterrence models sound a siren as an event linkage; there's
    /// no switch the hub can use (and never one it would try).
    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("this camera's siren".into()))
    }

    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        let (channel, codec) = self.saved().talk.ok_or_else(|| DriverError::Unsupported("talk".into()))?;
        Ok(Box::new(Talk::open(Arc::clone(&self.device.isapi), &channel, codec).await?))
    }

    async fn privacy(&self) -> Result<bool, DriverError> {
        privacy::is_on(&self.mask().await?).map_err(DriverError::Other)
    }

    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        let _turn = self.writing.lock().await;
        let text = self.mask().await?;
        if privacy::is_on(&text).map_err(DriverError::Other)? == on {
            return Ok(on);
        }
        let body = privacy::switch(&text, on).map_err(DriverError::InvalidSetting)?;
        let path = format!("/ISAPI/System/Video/inputs/channels/{}/privacyMask", self.channel());
        self.isapi().put(&path, Some(body)).await.map_err(DriverError::from)?;
        privacy::is_on(&self.mask().await?).map_err(DriverError::Other)
    }

    async fn light(&self) -> Result<LightState, DriverError> {
        let modes = self.light_modes()?;
        let text = self.isapi().get(&self.light_path()).await.map_err(DriverError::from)?;
        let (state, mode) = light::state(&text, &modes).map_err(DriverError::Other)?;
        if !state.on {
            *self.light_off.lock().expect("poisoned") = Some(mode);
        }
        Ok(state)
    }

    async fn set_light(&self, req: &LightRequest) -> Result<LightState, DriverError> {
        let _turn = self.writing.lock().await;
        let modes = self.light_modes()?;
        let path = self.light_path();
        let text = self.isapi().get(&path).await.map_err(DriverError::from)?;
        let (_, mode) = light::state(&text, &modes).map_err(DriverError::Other)?;
        let off = {
            let mut kept = self.light_off.lock().expect("poisoned");
            if light::white(&modes) != Some(mode.as_str()) {
                *kept = Some(mode);
            }
            kept.clone().unwrap_or_else(|| light::default_off(&modes).to_string())
        };
        let body = light::rewrite(&text, req, &modes, &off).map_err(DriverError::InvalidSetting)?;
        self.isapi().put(&path, Some(body)).await.map_err(DriverError::from)?;
        let text = self.isapi().get(&path).await.map_err(DriverError::from)?;
        Ok(light::state(&text, &modes).map_err(DriverError::Other)?.0)
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (alerts, mut feed) = self.device.subscribe();
        let up = tokio::time::timeout(SUBSCRIBE_WAIT, feed.wait_for(|f| matches!(f, Feed::Up | Feed::Down(_))))
            .await
            .map_err(|_| DriverError::Offline("the camera's alert stream didn't open".into()))?
            .map_err(|_| DriverError::Offline("the camera's alert stream stopped".into()))?
            .clone();
        if let Feed::Down(e) = up {
            return Err(e);
        }
        let saved = self.saved();
        let channel = saved.channel;
        let recorder = saved.kind.is_some();
        let state = (alerts, feed, Activity::new(), tokio::time::interval(Duration::from_secs(1)));
        let stream = futures::stream::unfold(Some(state), move |state| async move {
            let (mut alerts, mut feed, mut activity, mut tick) = state?;
            loop {
                tokio::select! {
                    biased;
                    changed = feed.changed() => {
                        if changed.is_err() || !matches!(*feed.borrow(), Feed::Up) {
                            return None;
                        }
                    }
                    alert = alerts.recv() => match alert {
                        Ok(alert) => {
                            let ours = match alert.channel {
                                Some(c) => c == channel,
                                // Without a channel: a camera's own.
                                None => !recorder,
                            };
                            if ours && activity.apply(&alert, tokio::time::Instant::now()) {
                                let kinds = activity.kinds();
                                return Some((DriverEvent::Detections(kinds), Some((alerts, feed, activity, tick))));
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return None,
                    },
                    _ = tick.tick() => {
                        if activity.prune(tokio::time::Instant::now()) {
                            let kinds = activity.kinds();
                            return Some((DriverEvent::Detections(kinds), Some((alerts, feed, activity, tick))));
                        }
                    }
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

    fn saved() -> Saved {
        Saved {
            transport: Transport::Https,
            port: 443,
            pin: Some("ab".repeat(32)),
            rtsp_port: 554,
            channel: 1,
            kind: None,
            sub: true,
            stream_path: STREAMING.into(),
            ptz: Some(ptz::Caps {
                pan_tilt: true,
                zoom: false,
                max_presets: 300,
                name_length: 32,
            }),
            talk: Some(("1".into(), G711::MuLaw)),
            light: Some(vec!["irLight".into(), "colorVuWhiteLight".into()]),
            privacy: true,
        }
    }

    #[test]
    fn what_a_camera_keeps_comes_back() {
        let s = saved();
        let json = s.to_json();
        assert_eq!(json["httpsPort"], 443);
        assert_eq!(json["rtspPort"], 554);
        assert_eq!(Saved::from_json(&json), Some(s.clone()));
        let nvr = Saved {
            transport: Transport::Http,
            port: 8080,
            pin: None,
            channel: 3,
            kind: Some(DeviceKind::Nvr),
            stream_path: STREAMING_PROXY.into(),
            ptz: None,
            talk: None,
            light: None,
            privacy: false,
            ..s
        };
        assert_eq!(nvr.to_json()["httpsPort"], Value::Null);
        assert_eq!(Saved::from_json(&nvr.to_json()), Some(nvr));
        assert_eq!(Saved::from_json(&json!({})), None);
    }

    #[test]
    fn streams_are_the_channels_rtsp_paths() {
        let device = Device::new(
            Isapi::new(
                Endpoint::new(Transport::Https, "192.0.2.64", 443),
                "admin",
                "pw",
                None,
                Arc::default(),
            )
            .unwrap(),
        );
        let cam = HikvisionCamera::new("192.0.2.64", Arc::clone(&device), saved());
        assert_eq!(
            cam.stream_source(StreamId::Main).url,
            "rtsp://192.0.2.64:554/Streaming/Channels/101"
        );
        assert_eq!(cam.stream_source(StreamId::Sub).url, "rtsp://192.0.2.64:554/Streaming/Channels/102");
        assert_eq!(cam.stream_source(StreamId::Sub).username, "admin");
        let nvr = HikvisionCamera::new(
            "192.0.2.70",
            device,
            Saved {
                channel: 12,
                sub: false,
                rtsp_port: 8554,
                ..saved()
            },
        );
        assert_eq!(
            nvr.stream_source(StreamId::Sub).url,
            "rtsp://192.0.2.70:8554/Streaming/Channels/1201",
            "one stream serves both"
        );
        assert!(generic_name("IP CAMERA") && !generic_name("Front Door"));
    }
}
