//! `TapoFactory` and `TapoCamera`: the hub's driver for TP-Link Tapo.
//!
//! The login is the owner's TP-Link password (the hub gets it as
//! `cloudPassword`, sealed like a camera password, ADR 0059); the camera
//! checks it on the home network. Adding a camera: the local API's
//! `getDeviceInfo` (the login's one try); a hub answers `choose_channel`
//! with its cameras (`getChildDeviceList`); then what the camera has (one
//! `multipleRequest`: presets, privacy, light, siren, speaker), and the
//! stream's codec and hash from one look at it. What a restart needs is
//! kept in `extra`, never a password.
//!
//! **Wired cameras with a Camera Account** (the camera's own login, the
//! request's user and password) keep RTSP and ONVIF for video and
//! detections, through the ONVIF driver; the local API adds presets,
//! privacy, light, siren, talk and the picture. Without one, and for
//! battery cameras and hubs' cameras, video is Tapo's own stream
//! (`tapo://`, [`crate::stream`]).
//!
//! **Battery cameras** stream only while someone watches or records (the
//! hub keeps no warm stream, `capabilities.battery`); each picture wakes
//! them. They're never asked anything to check they're there: their hub
//! is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::api::{Capabilities, Detection, LightRequest, LightState, PtzCaps, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource, TalkSink, cloud_password,
};
use camstead_core::frames::{FrameError, FrameSource, MediaUnit};
use camstead_core::ptz::{PtzPreset, PtzPresets};
use camstead_onvif::OnvifFactory;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::api::{Known, Login};
use crate::client::{Error, Guard, Ports, Timing, codes, split_host};
use crate::crypto::Hash;
use crate::device::{BasicInfo, Device, Devices};
use crate::events::{Doorbells, Merged, resolve};
use crate::ptz;
use crate::stream::{self, Link, Purpose, Resolution, SCHEME, StreamError};
use crate::ts::{Demuxer, stream_type};

pub const BRAND: &str = "tapo";

/// How long a look at the stream may take when a camera is added (a battery
/// camera behind a hub wakes first).
const PROBE_WAIT: Duration = Duration::from_secs(20);
/// How long the probe waits for the stream port.
const PORT_WAIT: Duration = Duration::from_millis(1500);

/// What a camera keeps (`DriverInfo::extra`). Never a password.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Saved {
    api_port: u16,
    stream_port: u16,
    /// The local API's certificate.
    pin: Option<String>,
    known: Known,
    /// A hub's camera: its device id, and its place in the hub's list.
    child: Option<String>,
    channel: Option<u8>,
    /// The hash the stream takes.
    stream_hash: Option<Hash>,
    battery: bool,
    doorbell: bool,
    ptz: bool,
    privacy: bool,
    light: bool,
    siren: bool,
    talk: bool,
    /// A small stream (`VGA`) of its own.
    sub: bool,
    /// The codecs its streams send, as last seen.
    main_codec: String,
    /// The Camera Account's ONVIF camera: its port and its own details.
    onvif_port: u16,
    onvif: Option<Value>,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({
            "apiPort": self.api_port,
            "streamPort": self.stream_port,
            "pin": self.pin,
            "login": self.known.login.map(Login::as_str),
            "passcode": self.known.passcode,
            "userHash": self.known.user_hash,
            "child": self.child,
            "channel": self.channel,
            "streamHash": self.stream_hash.map(Hash::as_str),
            "battery": self.battery,
            "doorbell": self.doorbell,
            "ptz": self.ptz,
            "privacy": self.privacy,
            "light": self.light,
            "siren": self.siren,
            "talk": self.talk,
            "sub": self.sub,
            "mainCodec": self.main_codec,
            "onvifPort": self.onvif_port,
            "onvif": self.onvif,
        })
    }

    fn from_json(v: &Value, ports: Ports) -> Option<Self> {
        let b = |k: &str| v[k].as_bool().unwrap_or(false);
        let port = |k: &str, d: u16| v[k].as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(d);
        v["apiPort"].as_u64()?;
        Some(Self {
            api_port: port("apiPort", ports.api),
            stream_port: port("streamPort", ports.stream),
            pin: v["pin"].as_str().map(str::to_string),
            known: Known {
                login: v["login"].as_str().and_then(Login::parse),
                passcode: v["passcode"].as_u64().map(|n| n as usize),
                user_hash: v["userHash"].as_i64(),
            },
            child: v["child"].as_str().map(str::to_string),
            channel: v["channel"].as_u64().and_then(|n| u8::try_from(n).ok()),
            stream_hash: v["streamHash"].as_str().and_then(Hash::parse),
            battery: b("battery"),
            doorbell: b("doorbell"),
            ptz: b("ptz"),
            privacy: b("privacy"),
            light: b("light"),
            siren: b("siren"),
            talk: b("talk"),
            sub: v["sub"].as_bool().unwrap_or(true),
            main_codec: v["mainCodec"].as_str().unwrap_or("h264").to_string(),
            onvif_port: port("onvifPort", ports.onvif),
            onvif: v.get("onvif").filter(|o| o.is_object()).cloned(),
        })
    }

    fn link(&self, host: &str, resolution: Resolution) -> Link {
        Link {
            host: host.to_string(),
            port: self.stream_port,
            channel: 0,
            resolution,
            child: self.child.clone(),
            hash: self.stream_hash,
        }
    }
}

/// The stream's protocol for the media engine (`tapo://` links).
pub struct TapoStreams {
    guard: Arc<Guard>,
    timing: Timing,
    player: String,
}

#[async_trait]
impl FrameSource for TapoStreams {
    fn scheme(&self) -> &str {
        SCHEME
    }

    /// The link says which stream (its `resolution`), and which camera of a
    /// hub (`child`).
    async fn open(
        &self,
        _stream: StreamId,
        source: &StreamSource,
    ) -> Result<BoxStream<'static, Result<MediaUnit, FrameError>>, FrameError> {
        let link = Link::parse(&source.url).ok_or_else(|| FrameError::Failed("not a Tapo stream link".into()))?;
        let mut session = stream::connect(&link, &source.password, &self.player, Purpose::Video, &self.timing, &self.guard).await?;
        session.preview(&link).await?;
        Ok(session.units())
    }
}

pub struct TapoFactory {
    devices: Devices,
    guard: Arc<Guard>,
    timing: Timing,
    ports: Ports,
    doorbells: Arc<Doorbells>,
    onvif: Arc<OnvifFactory>,
    player: String,
}

impl Default for TapoFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl TapoFactory {
    pub fn new() -> Self {
        Self::with(Ports::default(), Timing::default())
    }

    /// Other ports (fake cameras; the hub's `CAMSTEAD_TAPO_PORTS`) and timings (tests).
    pub fn with(ports: Ports, timing: Timing) -> Self {
        Self {
            devices: Devices::default(),
            guard: Arc::new(Guard::default()),
            timing,
            ports,
            doorbells: Arc::new(Doorbells::new(ports.doorbell)),
            onvif: Arc::new(OnvifFactory::new()),
            player: uuid::Uuid::new_v4().to_string(),
        }
    }

    /// Logins sent so far, all devices (tests: a refused password costs one).
    pub fn logins_sent(&self) -> u64 {
        self.guard.tries()
    }

    /// Devices some camera still holds (tests).
    pub fn live_devices(&self) -> usize {
        self.devices.live()
    }

    fn device(&self, host: &str, ports: Ports, password: &str, pin: Option<String>, known: Known) -> Result<Arc<Device>, DriverError> {
        let key = Devices::key(host, ports.api, password);
        let (guard, timing) = (Arc::clone(&self.guard), self.timing);
        Ok(self
            .devices
            .get_or_insert(key, || Device::new(host, ports, password, pin, known, guard, timing))?)
    }

    /// One look at the stream: its codec, the hash it takes, whether it has
    /// sound.
    async fn look(&self, device: &Device, link: &Link) -> Result<Look, DriverError> {
        let mut session = stream::connect(link, device.password(), &device.player, Purpose::Video, &self.timing, &self.guard).await?;
        let hash = session.hash;
        let got = tokio::time::timeout(PROBE_WAIT, async {
            session.preview(link).await?;
            let mut demux = Demuxer::new();
            loop {
                let part = session.next_part().await?;
                if part.content_type != "video/mp2t" {
                    continue;
                }
                let finished = demux.push(&part.data);
                let streams = demux.streams();
                let video = streams.iter().find_map(|(_, t)| match *t {
                    stream_type::H264 => Some("h264"),
                    stream_type::H265 => Some("h265"),
                    _ => None,
                });
                if let Some(codec) = video
                    && !finished.is_empty()
                {
                    let sound = streams
                        .iter()
                        .any(|(_, t)| [stream_type::PCMA_TAPO, stream_type::PCMU_TAPO, stream_type::AAC].contains(t));
                    return Ok::<_, StreamError>((codec, sound));
                }
            }
        })
        .await;
        match got {
            Ok(Ok((codec, sound))) => Ok(Look { codec, sound, hash }),
            Ok(Err(e)) => Err(e.into()),
            Err(_) => Err(DriverError::Offline("the camera's stream sent nothing".into())),
        }
    }
}

struct Look {
    codec: &'static str,
    sound: bool,
    hash: Hash,
}

/// What one `multipleRequest` says the camera (or the hub's camera) has.
#[derive(Debug, Default)]
struct Has {
    presets: bool,
    privacy: bool,
    light: bool,
    siren: bool,
    speaker: bool,
    microphone: bool,
}

async fn what_it_has(device: &Device, child: Option<&str>) -> Result<Has, Error> {
    let answers = device
        .api
        .multi(
            child,
            &[
                ("getPresetConfig", json!({ "preset": { "name": ["preset"] } })),
                ("getLensMaskConfig", json!({ "lens_mask": { "name": ["lens_mask_info"] } })),
                ("getLdc", json!({ "image": { "name": ["switch"] } })),
                ("getLastAlarmInfo", json!({ "msg_alarm": { "name": ["chn1_msg_alarm_info"] } })),
                ("getAudioConfig", json!({ "audio_config": { "name": ["speaker", "microphone"] } })),
            ],
        )
        .await?;
    let ok = |i: usize| answers.get(i).and_then(|a| a.as_ref().ok());
    Ok(Has {
        presets: ok(0).and_then(ptz::presets).is_some(),
        privacy: ok(1).is_some_and(|v| v["lens_mask"]["lens_mask_info"]["enabled"].is_string()),
        light: ok(2).is_some_and(|v| v["image"]["switch"]["force_wtl_state"].is_string()),
        siren: ok(3).is_some_and(|v| {
            v["msg_alarm"]["chn1_msg_alarm_info"]["alarm_mode"]
                .as_array()
                .is_some_and(|m| m.iter().any(|x| matches!(x.as_str(), Some("sound" | "siren"))))
        }),
        speaker: ok(4).is_some_and(|v| v["audio_config"]["speaker"].is_object()),
        microphone: ok(4).is_some_and(|v| v["audio_config"]["microphone"].is_object()),
    })
}

fn info_of(basic: &BasicInfo, saved: &Saved, onvif: Option<&DriverInfo>, sound: bool) -> DriverInfo {
    let mut detections: Vec<Detection> = onvif.map(|o| o.capabilities.detections.clone()).unwrap_or_default();
    if saved.doorbell && !detections.contains(&Detection::Visitor) {
        detections.push(Detection::Visitor);
    }
    let streams = match onvif {
        Some(o) => o.streams.clone(),
        None => {
            let mut s = vec![StreamInfo {
                id: StreamId::Main,
                codec: saved.main_codec.clone(),
                width: 0,
                height: 0,
                fps: 0,
                bitrate_kbps: 0,
            }];
            if saved.sub {
                s.push(StreamInfo {
                    id: StreamId::Sub,
                    codec: "h264".into(),
                    width: 0,
                    height: 0,
                    fps: 0,
                    bitrate_kbps: 0,
                });
            }
            s
        }
    };
    let capabilities = Capabilities {
        ptz: saved.ptz.then_some(PtzCaps {
            pan: true,
            tilt: true,
            presets: true,
            calibrate: true,
            ..Default::default()
        }),
        siren: saved.siren,
        light: saved.light,
        talk: saved.talk,
        audio: sound || onvif.is_some_and(|o| o.capabilities.audio),
        // A picture through the stream (a battery camera wakes for it).
        snapshot: true,
        detections,
        privacy: saved.privacy,
        battery: saved.battery,
        ..Default::default()
    };
    DriverInfo {
        name: basic
            .name
            .clone()
            .or_else(|| basic.model.clone().map(|m| format!("Tapo {m}")))
            .unwrap_or_else(|| "Tapo camera".into()),
        model: basic.model.clone(),
        firmware: basic.firmware.clone(),
        serial: basic.id.clone(),
        capabilities,
        streams,
        channel: saved.channel,
        extra: saved.to_json(),
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for TapoFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    /// Tapo's stream port: only Tapo cameras and hubs open it.
    fn discovery_port(&self) -> Option<u16> {
        Some(self.ports.stream)
    }

    /// The Camera Account's ONVIF port (2020): a Tapo added with no
    /// TP-Link password goes there (then RTSP), as `docs/cameras.md` says.
    fn camera_account_onvif(&self, host: &str) -> Option<String> {
        let (h, _) = split_host(host, self.ports.api);
        Some(format!("{h}:{}", self.ports.onvif))
    }

    /// Port 8800 takes a connection. Nothing is sent: Tapo counts
    /// login-phase requests towards its lockout.
    async fn probe(&self, host: &str) -> bool {
        let (h, _) = split_host(host, self.ports.api);
        matches!(
            tokio::time::timeout(PORT_WAIT, tokio::net::TcpStream::connect((h.as_str(), self.ports.stream))).await,
            Ok(Ok(_))
        )
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let cloud = cloud_password(&req.options)
            .ok_or_else(|| DriverError::InvalidSetting("Tapo's own protocol needs the TP-Link password".into()))?
            .to_string();
        let chosen = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let (host, api_port) = split_host(&req.host, self.ports.api);
        let ports = Ports {
            api: api_port,
            ..self.ports
        };
        let device = self.device(&host, ports, &cloud, None, Known::default())?;
        // The login's one try.
        let basic = device.info(None).await?;
        let mut saved = Saved {
            api_port,
            stream_port: ports.stream,
            onvif_port: ports.onvif,
            sub: true,
            main_codec: "h264".into(),
            ..Default::default()
        };
        if basic.is_hub() {
            let children = device.children().await?;
            let Some(ch) = chosen else {
                return Err(DriverError::ChooseChannel(Box::new(device.listing(&basic, &children))));
            };
            let child = children
                .get(usize::from(ch))
                .ok_or_else(|| DriverError::Unsupported(format!("this hub has no camera {}", u32::from(ch) + 1)))?;
            // The camera behind it, as it says (it wakes for this, once).
            let mut cbasic = device.info(Some(&child.id)).await.unwrap_or_default();
            cbasic.name = cbasic.name.or_else(|| child.name.clone());
            cbasic.model = cbasic.model.or_else(|| child.model.clone());
            cbasic.id = cbasic.id.or_else(|| Some(child.id.clone()));
            let has = what_it_has(&device, Some(&child.id)).await.unwrap_or_default();
            saved.child = Some(child.id.clone());
            saved.channel = Some(ch);
            saved.battery = true;
            saved.doorbell = child.doorbell || cbasic.is_doorbell();
            saved.ptz = has.presets;
            saved.privacy = has.privacy;
            saved.light = has.light;
            saved.siren = has.siren;
            saved.talk = has.speaker;
            let look = self.look(&device, &saved.link(&host, Resolution::Hd)).await?;
            saved.stream_hash = Some(look.hash);
            saved.main_codec = look.codec.into();
            saved.known = device.api.known().await;
            saved.pin = device.api.certificate();
            let info = info_of(&cbasic, &saved, None, look.sound || has.microphone);
            info!(camera = %host, child = %child.id, model = ?info.model, "Tapo hub camera connected");
            let camera = TapoCamera::new(host, device, saved, None, Arc::clone(&self.doorbells), self.timing);
            return Ok((Arc::new(camera), info));
        }
        if chosen.is_some_and(|c| c > 0) {
            return Err(DriverError::Unsupported("this Tapo camera has one channel".into()));
        }
        saved.battery = basic.battery;
        saved.doorbell = basic.is_doorbell();
        let has = what_it_has(&device, None).await?;
        saved.ptz = has.presets;
        saved.privacy = has.privacy;
        saved.light = has.light;
        saved.siren = has.siren;
        saved.talk = has.speaker;
        // The Camera Account: RTSP and ONVIF, as the camera serves them.
        let mut onvif = None;
        if !req.username.trim().is_empty() && !req.password.is_empty() && !saved.battery {
            let target = format!("{host}:{}", ports.onvif);
            let connect = ConnectRequest {
                host: target,
                username: req.username.clone(),
                password: req.password.clone(),
                options: json!({}),
            };
            match self.onvif.connect(&connect).await {
                Ok((driver, oinfo)) => {
                    saved.onvif = Some(oinfo.extra.clone());
                    onvif = Some((driver, oinfo));
                }
                // The Camera Account was refused: say so (one try).
                Err(e @ (DriverError::AuthFailed | DriverError::LockedOut(_))) => {
                    warn!(camera = %host, "the camera refused its Camera Account");
                    return Err(e);
                }
                Err(e) => warn!(camera = %host, "no ONVIF with the Camera Account ({e}); Tapo's own stream instead"),
            }
        }
        let mut sound = has.microphone;
        if onvif.is_none() {
            let look = self.look(&device, &saved.link(&host, Resolution::Hd)).await?;
            saved.stream_hash = Some(look.hash);
            saved.main_codec = look.codec.into();
            sound |= look.sound;
        }
        saved.known = device.api.known().await;
        saved.pin = device.api.certificate();
        let info = info_of(&basic, &saved, onvif.as_ref().map(|(_, i)| i), sound);
        info!(
            camera = %host,
            model = ?info.model,
            via = if onvif.is_some() { "RTSP and ONVIF (Camera Account)" } else { "Tapo's stream" },
            battery = saved.battery,
            "Tapo camera connected"
        );
        let camera = TapoCamera::new(host, device, saved, onvif.map(|(d, _)| d), Arc::clone(&self.doorbells), self.timing);
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra, self.ports).ok_or_else(|| DriverError::InvalidSetting("Tapo details missing".into()))?;
        let cloud = cloud_password(extra).unwrap_or("").to_string();
        let (host, _) = split_host(host, saved.api_port);
        let ports = Ports {
            api: saved.api_port,
            stream: saved.stream_port,
            onvif: saved.onvif_port,
            ..self.ports
        };
        let device = self.device(&host, ports, &cloud, saved.pin.clone(), saved.known)?;
        let onvif = match &saved.onvif {
            Some(o) if !password.is_empty() => Some(self.onvif.restore(&format!("{host}:{}", saved.onvif_port), username, password, o)?),
            _ => None,
        };
        Ok(Arc::new(TapoCamera::new(
            host,
            device,
            saved,
            onvif,
            Arc::clone(&self.doorbells),
            self.timing,
        )))
    }

    fn frame_sources(&self) -> Vec<Arc<dyn FrameSource>> {
        vec![Arc::new(TapoStreams {
            guard: Arc::clone(&self.guard),
            timing: self.timing,
            player: self.player.clone(),
        })]
    }
}

/// One Tapo camera: on its own, or behind a hub.
pub struct TapoCamera {
    host: String,
    device: Arc<Device>,
    saved: Mutex<Saved>,
    /// The Camera Account's camera (RTSP and ONVIF).
    onvif: Option<Arc<dyn CameraDriver>>,
    doorbells: Arc<Doorbells>,
    timing: Timing,
    /// A held move's steps.
    moving: Mutex<Option<JoinHandle<()>>>,
    user_id: tokio::sync::Mutex<Option<String>>,
    closed: AtomicBool,
}

impl TapoCamera {
    fn new(
        host: String,
        device: Arc<Device>,
        saved: Saved,
        onvif: Option<Arc<dyn CameraDriver>>,
        doorbells: Arc<Doorbells>,
        timing: Timing,
    ) -> Self {
        device.hold();
        Self {
            host,
            device,
            saved: Mutex::new(saved),
            onvif,
            doorbells,
            timing,
            moving: Mutex::new(None),
            user_id: tokio::sync::Mutex::new(None),
            closed: AtomicBool::new(false),
        }
    }

    fn saved(&self) -> Saved {
        self.saved.lock().expect("poisoned").clone()
    }

    fn child(&self) -> Option<String> {
        self.saved().child
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, DriverError> {
        Ok(self.device.api.call(self.child().as_deref(), method, params).await?)
    }

    /// A request that isn't a `multipleRequest` (`"method": "do"`), on the
    /// camera or through its hub.
    async fn raw(&self, body: Value) -> Result<Value, DriverError> {
        let body = match self.child() {
            Some(id) => json!({
                "method": "multipleRequest",
                "params": { "requests": [{ "method": "controlChild", "params": { "childControl": { "device_id": id, "request_data": body } } }] },
            }),
            None => body,
        };
        let v = self.device.api.request(body).await?;
        let v = if self.child().is_some() {
            v["result"]["responses"][0]["result"]["response_data"].clone()
        } else {
            v
        };
        match v["error_code"].as_i64().unwrap_or(0) {
            0 => Ok(v),
            c => Err(Error::Declined(c).into()),
        }
    }

    fn needs(&self, has: bool, what: &str) -> Result<(), DriverError> {
        if has {
            Ok(())
        } else {
            Err(DriverError::Unsupported(format!("this camera has no {what}")))
        }
    }

    async fn presets_now(&self) -> Result<Vec<(u32, String)>, DriverError> {
        let v = self.call("getPresetConfig", json!({ "preset": { "name": ["preset"] } })).await?;
        ptz::presets(&v).ok_or_else(|| DriverError::Unsupported("this camera doesn't list presets".into()))
    }

    /// Reads up to `tries` times, half a second apart, until `ok`.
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

    fn stop_moving(&self) {
        if let Some(t) = self.moving.lock().expect("poisoned").take() {
            t.abort();
        }
    }

    /// Is it there: its hub's list has it (a battery camera is never
    /// woken for this), or it answers.
    async fn check(&self) -> Result<(), DriverError> {
        match self.child() {
            Some(id) => {
                let children = self.device.children().await?;
                if children.iter().any(|c| c.id == id) {
                    Ok(())
                } else {
                    Err(DriverError::Offline("the hub no longer lists this camera".into()))
                }
            }
            None => self.device.info(None).await.map(|_| ()).map_err(Into::into),
        }
    }
}

#[async_trait]
impl CameraDriver for TapoCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        if let Some(o) = &self.onvif {
            return o.stream_source(stream);
        }
        let s = self.saved();
        let resolution = match stream {
            StreamId::Sub if s.sub => Resolution::Vga,
            _ => Resolution::Hd,
        };
        StreamSource {
            url: s.link(&self.host, resolution).url(),
            username: "admin".into(),
            password: self.device.password().to_string(),
        }
    }

    fn network_changed(&self) {
        if let Some(o) = &self.onvif {
            o.network_changed();
        }
    }

    async fn snapshot(&self, stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        let s = self.saved();
        let child = s.child.clone();
        let user = {
            let mut cached = self.user_id.lock().await;
            match cached.clone() {
                Some(u) => u,
                None => {
                    let u = self.device.user_id(child.as_deref()).await?;
                    *cached = Some(u.clone());
                    u
                }
            }
        };
        let link = s.link(&self.host, Resolution::Hd);
        let picture = async {
            let mut session = stream::connect(
                &link,
                self.device.password(),
                &self.device.player,
                Purpose::Download,
                &self.timing,
                &self.device.guard,
            )
            .await?;
            let now = chrono_now();
            session.picture(0, &user, &self.device.player, now).await
        }
        .await;
        match (picture, &self.onvif) {
            (Ok(jpeg), _) => Ok(bytes::Bytes::from(jpeg)),
            (Err(e), Some(o)) => {
                debug!(camera = %self.host, "no picture through the stream ({e}); asking ONVIF");
                o.snapshot(stream).await
            }
            (Err(e), None) => Err(e.into()),
        }
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        self.needs(self.saved().ptz, "motor")?;
        match req {
            PtzRequest::Move { direction, speed } => {
                self.stop_moving();
                let body = ptz::move_body(*direction, ptz::step(*speed));
                // The first step answers (a camera in privacy mode says
                // so); one at its limit or still turning doesn't matter.
                match self.device.api.call(self.child().as_deref(), "motorMove", body.clone()).await {
                    Ok(_) | Err(Error::Declined(codes::MOTOR_LIMIT | -64303)) => {}
                    Err(e) => return Err(e.into()),
                }
                let api_device = Arc::clone(&self.device);
                let child = self.child();
                let task = tokio::spawn(async move {
                    loop {
                        tokio::time::sleep(ptz::STEP_EVERY).await;
                        if let Err(e) = api_device.api.call(child.as_deref(), "motorMove", body.clone()).await {
                            // At its limit, or busy with the last step.
                            debug!("Tapo step: {e}");
                        }
                    }
                });
                *self.moving.lock().expect("poisoned") = Some(task);
                Ok(())
            }
            PtzRequest::Stop => {
                self.stop_moving();
                Ok(())
            }
            PtzRequest::Preset { preset } => {
                self.stop_moving();
                self.call(
                    "motorMoveToPreset",
                    json!({ "preset": { "goto_preset": { "id": preset.to_string() } } }),
                )
                .await
                .map(|_| ())
            }
            PtzRequest::Guard => Err(DriverError::Unsupported("Tapo has no guard position".into())),
        }
    }

    async fn ptz_presets(&self) -> Result<PtzPresets, DriverError> {
        self.needs(self.saved().ptz, "motor")?;
        Ok(PtzPresets {
            presets: self
                .presets_now()
                .await?
                .into_iter()
                .map(|(id, name)| PtzPreset { id, name })
                .collect(),
            max_presets: ptz::MAX_PRESETS,
            max_name_length: ptz::MAX_NAME,
        })
    }

    /// `addMotorPostion` where it points now; the new id is the one that
    /// wasn't there before.
    async fn save_ptz_preset(&self, name: &str) -> Result<PtzPreset, DriverError> {
        let current = self.ptz_presets().await?;
        let name = current.name(name)?;
        if current.presets.len() >= usize::from(ptz::MAX_PRESETS) {
            return Err(DriverError::InvalidSetting("every preset slot is taken".into()));
        }
        let before: Vec<u32> = current.presets.iter().map(|p| p.id).collect();
        self.call(
            "addMotorPostion",
            json!({ "preset": { "set_preset": { "name": name, "save_ptz": "1" } } }),
        )
        .await?;
        let added = |list: &Vec<(u32, String)>| list.iter().any(|(id, n)| !before.contains(id) && *n == name);
        let after = self.read_back(4, || self.presets_now(), added).await?;
        after
            .into_iter()
            .find(|(id, n)| !before.contains(id) && *n == name)
            .map(|(id, name)| PtzPreset { id, name })
            .ok_or(DriverError::SettingChanged)
    }

    async fn delete_ptz_preset(&self, id: u32) -> Result<(), DriverError> {
        let current = self.ptz_presets().await?;
        if current.get(id).is_none() {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        self.call("deletePreset", json!({ "preset": { "remove_preset": { "id": [id.to_string()] } } }))
            .await?;
        let gone = |list: &Vec<(u32, String)>| !list.iter().any(|(p, _)| *p == id);
        let after = self.read_back(4, || self.presets_now(), gone).await?;
        if gone(&after) { Ok(()) } else { Err(DriverError::SettingChanged) }
    }

    async fn ptz_calibrate(&self) -> Result<(), DriverError> {
        self.needs(self.saved().ptz, "motor")?;
        self.call("manualCalibrate", json!({ "motor": { "manual_cali": "" } }))
            .await
            .map(|_| ())
    }

    /// The camera's alarm (`manual_msg_alarm`, as Tapo Control sounds it),
    /// stopped after `duration_seconds` when given. Never in tests against
    /// a real camera.
    async fn siren(&self, on: bool, duration_seconds: Option<u32>) -> Result<(), DriverError> {
        self.needs(self.saved().siren, "siren")?;
        let action = if on { "start" } else { "stop" };
        let done = self
            .raw(json!({ "method": "do", "msg_alarm": { "manual_msg_alarm": { "action": action } } }))
            .await;
        if let Err(e) = done {
            debug!(camera = %self.host, "manual alarm: {e}; the siren switch instead");
            self.call(
                "setSirenStatus",
                json!({ "msg_alarm": { "status": if on { "on" } else { "off" } } }),
            )
            .await?;
        }
        if on && let Some(secs) = duration_seconds {
            let device = Arc::clone(&self.device);
            let child = self.child();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(u64::from(secs))).await;
                let body = json!({ "method": "do", "msg_alarm": { "manual_msg_alarm": { "action": "stop" } } });
                let body = match child {
                    Some(id) => json!({
                        "method": "multipleRequest",
                        "params": { "requests": [{ "method": "controlChild", "params": { "childControl": { "device_id": id, "request_data": body } } }] },
                    }),
                    None => body,
                };
                let _ = device.api.request(body).await;
            });
        }
        Ok(())
    }

    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        self.needs(self.saved().talk, "speaker")?;
        let link = self.saved().link(&self.host, Resolution::Hd);
        let mut session = stream::connect(
            &link,
            self.device.password(),
            &self.device.player,
            Purpose::Video,
            &self.timing,
            &self.device.guard,
        )
        .await?;
        let id = session.talk().await.map_err(|e| match e {
            StreamError::Declined(codes::TALK_IN_USE) => DriverError::Other("someone else is talking through this camera".into()),
            e => e.into(),
        })?;
        Ok(Box::new(TapoTalk {
            talk: session.into_talk(id),
            pending: Vec::new(),
        }))
    }

    async fn privacy(&self) -> Result<bool, DriverError> {
        self.needs(self.saved().privacy, "privacy mode")?;
        let v = self
            .call("getLensMaskConfig", json!({ "lens_mask": { "name": ["lens_mask_info"] } }))
            .await?;
        Ok(v["lens_mask"]["lens_mask_info"]["enabled"] == "on")
    }

    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        self.needs(self.saved().privacy, "privacy mode")?;
        self.call(
            "setLensMaskConfig",
            json!({ "lens_mask": { "lens_mask_info": { "enabled": if on { "on" } else { "off" } } } }),
        )
        .await?;
        self.read_back(4, || self.privacy(), |now| *now == on).await
    }

    async fn light(&self) -> Result<LightState, DriverError> {
        self.needs(self.saved().light, "light")?;
        let v = self.call("getLdc", json!({ "image": { "name": ["switch"] } })).await?;
        Ok(LightState {
            on: v["image"]["switch"]["force_wtl_state"] == "on",
            brightness: None,
        })
    }

    async fn set_light(&self, req: &LightRequest) -> Result<LightState, DriverError> {
        self.needs(self.saved().light, "light")?;
        self.call(
            "setLdc",
            json!({ "image": { "switch": { "force_wtl_state": if req.on { "on" } else { "off" } } } }),
        )
        .await?;
        self.read_back(4, || self.light(), |now| now.on == req.on).await
    }

    /// ONVIF's detections with the Camera Account, a doorbell's presses,
    /// and, with neither feed, a regular check that it's still there.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let s = self.saved();
        let presses = if s.doorbell { Some(self.doorbells.subscribe()) } else { None };
        let from = resolve(&self.host).await;
        let inner = match &self.onvif {
            Some(o) => Some(o.events().await?),
            None => {
                self.check().await?;
                None
            }
        };
        let watch = inner.is_none();
        let ring = self.timing.ring;
        let every = self.timing.watch;
        let me = Arc::new(Watcher {
            device: Arc::clone(&self.device),
            child: s.child.clone(),
            privacy: s.privacy && !s.battery,
        });
        struct State {
            inner: Option<BoxStream<'static, DriverEvent>>,
            presses: Option<tokio::sync::broadcast::Receiver<std::net::IpAddr>>,
            from: Option<std::net::IpAddr>,
            merged: Merged,
            next_check: tokio::time::Instant,
            privacy: Option<bool>,
            me: Arc<Watcher>,
            done: bool,
        }
        let state = State {
            inner,
            presses,
            from,
            merged: Merged::default(),
            next_check: tokio::time::Instant::now() + every,
            privacy: None,
            me,
            done: false,
        };
        let stream = futures::stream::unfold(state, move |mut st| async move {
            if st.done {
                return None;
            }
            loop {
                let now = tokio::time::Instant::now();
                if let Some(set) = st.merged.changed(now) {
                    return Some((DriverEvent::Detections(set), st));
                }
                let ring_end = st.merged.ring_ends();
                tokio::select! {
                    ev = async {
                        match st.inner.as_mut() {
                            Some(i) => i.next().await,
                            None => std::future::pending().await,
                        }
                    } => match ev {
                        Some(DriverEvent::Detections(set)) => st.merged.onvif(set),
                        Some(other) => return Some((other, st)),
                        None => return None,
                    },
                    press = async {
                        match st.presses.as_mut() {
                            Some(p) => p.recv().await,
                            None => std::future::pending().await,
                        }
                    } => match press {
                        Ok(ip) if st.from.is_none_or(|me| me == ip) => st.merged.ring(tokio::time::Instant::now(), ring),
                        Ok(_) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(_) => st.presses = None,
                    },
                    () = async {
                        match ring_end {
                            Some(t) => tokio::time::sleep_until(t).await,
                            None => std::future::pending().await,
                        }
                    } => {}
                    () = tokio::time::sleep_until(st.next_check), if watch => {
                        st.next_check = tokio::time::Instant::now() + every;
                        match st.me.check().await {
                            Ok(Some(p)) if st.privacy != Some(p) => {
                                let first = st.privacy.is_none();
                                st.privacy = Some(p);
                                if !first {
                                    return Some((DriverEvent::Privacy(p), st));
                                }
                            }
                            Ok(_) => {}
                            Err(e) => {
                                debug!("Tapo camera check: {e}");
                                return None;
                            }
                        }
                    }
                }
            }
        });
        Ok(stream.boxed())
    }

    async fn close(&self) {
        if !self.closed.swap(true, Ordering::SeqCst) {
            self.stop_moving();
            if let Some(o) = &self.onvif {
                o.close().await;
            }
            self.device.release().await;
        }
    }
}

/// The regular check of a camera with no event feed.
struct Watcher {
    device: Arc<Device>,
    child: Option<String>,
    /// Read its privacy mode too (a wired camera's).
    privacy: bool,
}

impl Watcher {
    /// It's there; its privacy mode when read.
    async fn check(&self) -> Result<Option<bool>, Error> {
        match &self.child {
            Some(id) => {
                let list = self.device.children().await?;
                if list.iter().any(|c| &c.id == id) {
                    Ok(None)
                } else {
                    Err(Error::Offline("the hub no longer lists this camera".into()))
                }
            }
            None if self.privacy => {
                let v = self
                    .device
                    .api
                    .call(None, "getLensMaskConfig", json!({ "lens_mask": { "name": ["lens_mask_info"] } }))
                    .await?;
                Ok(Some(v["lens_mask"]["lens_mask_info"]["enabled"] == "on"))
            }
            None => self.device.info(None).await.map(|_| None),
        }
    }
}

/// The camera's speaker: A-law in 20 ms pieces over the stream.
struct TapoTalk {
    talk: stream::Talk,
    pending: Vec<u8>,
}

/// 20 ms at 8 kHz.
const TALK_PIECE: usize = 160;

#[async_trait]
impl TalkSink for TapoTalk {
    fn sample_rate(&self) -> u32 {
        8000
    }

    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError> {
        self.pending.extend(samples.iter().map(|s| alaw(*s)));
        while self.pending.len() >= TALK_PIECE {
            let piece: Vec<u8> = self.pending.drain(..TALK_PIECE).collect();
            self.talk.send(&piece).await?;
        }
        Ok(())
    }

    async fn close(&mut self) {
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            let _ = self.talk.send(&rest).await;
        }
        self.talk.close().await;
    }
}

/// ITU-T G.711 A-law, from 16-bit linear PCM (the classic segment encoder).
pub fn alaw(pcm: i16) -> u8 {
    const SEG_END: [i32; 8] = [0x1f, 0x3f, 0x7f, 0xff, 0x1ff, 0x3ff, 0x7ff, 0xfff];
    let mut v = i32::from(pcm) >> 3;
    let mask: i32 = if v >= 0 {
        0xd5
    } else {
        v = -v - 1;
        0x55
    };
    let Some(seg) = SEG_END.iter().position(|&end| v <= end) else {
        return (0x7f ^ mask) as u8;
    };
    let seg = seg as i32;
    let mantissa = if seg < 2 { (v >> 1) & 0x0f } else { (v >> seg) & 0x0f };
    (((seg << 4) | mantissa) ^ mask) as u8
}

/// Seconds since 1970 (the picture request's `start_time`; the camera
/// ignores it for a picture now).
fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_camera_keeps_comes_back_without_a_password() {
        let saved = Saved {
            api_port: 443,
            stream_port: 8800,
            pin: Some("ab".repeat(32)),
            known: Known {
                login: Some(Login::Secure),
                passcode: None,
                user_hash: None,
            },
            child: Some("FAKE-CHILD-A".into()),
            channel: Some(1),
            stream_hash: Some(Hash::Sha256),
            battery: true,
            doorbell: true,
            ptz: false,
            privacy: true,
            light: false,
            siren: true,
            talk: true,
            sub: true,
            main_codec: "h265".into(),
            onvif_port: 2020,
            onvif: None,
        };
        let json = saved.to_json();
        assert_eq!(Saved::from_json(&json, Ports::default()), Some(saved.clone()));
        assert!(json.get("cloudPassword").is_none());
        let link = saved.link("192.168.1.40", Resolution::Vga);
        assert_eq!(
            link.url(),
            "tapo://192.168.1.40:8800/stream?channel=0&resolution=VGA&child=FAKE%2DCHILD%2DA&hash=sha256"
        );
        assert_eq!(Saved::from_json(&json!({}), Ports::default()), None);
    }

    #[test]
    fn a_law_of_silence_and_the_ends() {
        assert_eq!(alaw(0), 0xd5);
        assert_eq!(alaw(i16::MAX), 0xaa);
        assert_eq!(alaw(i16::MIN), 0x2a);
    }
}
