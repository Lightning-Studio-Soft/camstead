//! `UnifiFactory` and `UnifiCamera`: the hub's driver for UniFi Protect.
//!
//! Adding: the console's address and an API key (the camera's "password";
//! the user name isn't used). The key is sent once (`GET /v1/meta/info`),
//! then the console's cameras are read and offered as channels
//! (`choose_channel`, as an NVR's; ordered by Protect's ids, so a camera
//! adopted later comes last and the others keep their numbers). The chosen
//! camera's high and medium RTSP links are turned on if they weren't, and
//! each is DESCRIBEd once on the console's plain RTSP port (7447) for its
//! codec and size.
//!
//! What a camera keeps (`extra`): its Protect id, the console's port and
//! certificate pin, and what it has (speaker, PTZ). Never the RTSP aliases
//! (each is a credential): they are read again on every subscription, so a
//! restored camera's streams play once its first subscription read them.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::api::{Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource, TalkSink};
use camstead_core::ptz::{PtzPreset, PtzPresets};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::client::{Client, Endpoint, Error, Guard, Timing, login_key};
use crate::console::{Console, Consoles};
use crate::events::{Action, Frame, Tracker};
use crate::protect::{self, Camera, MetaInfo, Nvr, Streams, Talkback};
use crate::talk::OpusTalk;

pub const BRAND: &str = "unifi";

/// Protect's plain RTSP port: the same streams as RTSPS on 7441, without TLS.
pub const RTSP_PORT: u16 = 7447;

/// The preset slots offered on a PTZ camera besides its home position: the
/// integration API goes to a slot by number and doesn't list them.
pub const PRESET_SLOTS: u32 = 8;

/// How long a camera read answers for (the subscription's read, then
/// `refresh_info` right after it).
const FRESH: Duration = Duration::from_secs(10);

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    /// Its Protect id.
    camera: String,
    port: u16,
    pin: Option<String>,
    rtsp_port: u16,
    talk: bool,
    ptz: bool,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({
            "camera": self.camera, "port": self.port, "pin": self.pin, "rtspPort": self.rtsp_port,
            "talk": self.talk, "ptz": self.ptz,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let port = |k: &str, d: u16| v[k].as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(d);
        Some(Self {
            camera: v["camera"].as_str().filter(|s| !s.is_empty())?.to_string(),
            port: port("port", 443),
            pin: v["pin"].as_str().map(str::to_string),
            rtsp_port: port("rtspPort", RTSP_PORT),
            talk: v["talk"].as_bool().unwrap_or(false),
            ptz: v["ptz"].as_bool().unwrap_or(false),
        })
    }
}

/// The aliases the hub plays: high as main, medium (else low) as sub.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Links {
    main: Option<String>,
    sub: Option<String>,
}

impl Links {
    fn of(s: &Streams) -> Self {
        let alias = |l: &Option<String>| l.as_deref().and_then(protect::alias_of);
        Self {
            main: alias(&s.high),
            sub: alias(&s.medium).or_else(|| alias(&s.low)),
        }
    }
}

pub struct UnifiFactory {
    consoles: Consoles,
    guard: Arc<Guard>,
    timing: Timing,
    rtsp_port: u16,
}

impl Default for UnifiFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl UnifiFactory {
    pub fn new() -> Self {
        Self::with_timing(Timing::default())
    }

    pub fn with_timing(timing: Timing) -> Self {
        Self {
            consoles: Consoles::default(),
            guard: Arc::new(Guard::default()),
            timing,
            rtsp_port: RTSP_PORT,
        }
    }

    /// Plays the consoles' plain RTSP on another port than 7447 (tests).
    pub fn with_rtsp_port(mut self, port: u16) -> Self {
        self.rtsp_port = port;
        self
    }

    /// Consoles some camera still holds (tests).
    pub fn live_consoles(&self) -> usize {
        self.consoles.live()
    }

    /// API keys held after a refusal (tests).
    pub fn held_keys(&self) -> usize {
        self.guard.held()
    }

    fn console(&self, ep: &Endpoint, api_key: &str, pin: Option<String>) -> Result<Arc<Console>, Error> {
        let key = login_key(ep, api_key);
        if let Some(c) = self.consoles.get(&key) {
            return Ok(c);
        }
        let client = Client::new(ep.clone(), api_key, pin, Arc::clone(&self.guard), self.timing)?;
        Ok(self.consoles.insert(key, Console::new(client)))
    }
}

/// The console's address as the hub keeps it: `host`, or `host:port` off 443.
fn host_of(ep: &Endpoint) -> String {
    if ep.port == 443 {
        ep.host.clone()
    } else {
        format!("{}:{}", crate::client::url_host(&ep.host), ep.port)
    }
}

/// The console's cameras in a fixed order: by id (Protect's ids grow with
/// time).
async fn cameras(client: &Client) -> Result<Vec<Camera>, Error> {
    let mut all: Vec<Camera> = client.get("/v1/cameras").await?;
    all.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(all)
}

fn listing(nvr: &Nvr, cams: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Nvr,
        name: nvr
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .or_else(|| nvr.model.clone())
            .unwrap_or_else(|| "UniFi Protect".into()),
        model: nvr.model.clone(),
        channels: cams
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.display_name(),
                online: c.connected(),
                model: c.model.clone(),
                added: false,
                capabilities: c.capabilities(),
            })
            .collect(),
    }
}

fn disconnected(c: &Camera) -> DriverError {
    let state = if c.state.is_empty() { "unknown" } else { c.state.as_str() };
    DriverError::Offline(format!("Protect says {} is {}", c.display_name(), state.to_ascii_lowercase()))
}

fn gone() -> DriverError {
    DriverError::Offline("the console no longer has this camera".into())
}

/// A camera read, with a `404` as the camera gone from Protect.
fn camera_error(e: Error) -> DriverError {
    match e {
        Error::NotFound(_) => gone(),
        e => e.into(),
    }
}

/// What a camera's links played when they were last described.
#[derive(Debug, Clone, PartialEq)]
struct Described {
    /// The links as read from the console.
    links: Links,
    streams: Vec<StreamInfo>,
    /// The sub link played; if not, sub is main's link.
    sub_plays: bool,
}

/// What the links play: one DESCRIBE each, without a login (the alias is
/// the credential). Main must play; a sub that doesn't is main again.
async fn describe(host: &str, rtsp_port: u16, links: &Links) -> Result<Described, DriverError> {
    let main = links
        .main
        .clone()
        .ok_or_else(|| DriverError::Unsupported("the console gave no high-quality stream for this camera".into()))?;
    let probe = |alias: String| async move {
        let link = protect::plain_link(host, rtsp_port, &alias);
        match camstead_rtsp::describe(&link, "", "").await {
            Ok(d) => camstead_rtsp::check_codec(&d),
            Err(camstead_rtsp::DescribeError::NotFound(s)) => Err(DriverError::Offline(format!(
                "Protect's RTSP on {rtsp_port} has no stream there ({s})"
            ))),
            Err(camstead_rtsp::DescribeError::Unreachable(_)) => Err(DriverError::Offline(format!(
                "nothing answers on the console's RTSP port {rtsp_port}"
            ))),
            Err(e) => Err(DriverError::from(e)),
        }
    };
    let info = |id: StreamId, p: &camstead_rtsp::Probed| StreamInfo {
        id,
        codec: p.codec.into(),
        width: p.width,
        height: p.height,
        fps: 0,
        bitrate_kbps: 0,
    };
    let m = probe(main).await?;
    let sub = match links.sub.clone() {
        Some(alias) => match probe(alias).await {
            Ok(s) => Some(s),
            Err(e) => {
                warn!(console = %host, "the camera's medium stream doesn't play ({e}); sub is the high one");
                None
            }
        },
        None => None,
    };
    Ok(Described {
        links: links.clone(),
        streams: vec![info(StreamId::Main, &m), info(StreamId::Sub, sub.as_ref().unwrap_or(&m))],
        sub_plays: sub.is_some(),
    })
}

#[async_trait]
impl DriverFactory for UnifiFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let api_key = req.password.trim();
        if api_key.is_empty() {
            return Err(DriverError::InvalidSetting("paste the console's API key".into()));
        }
        let chosen = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let ep = Endpoint::parse(&req.host);
        let console = self.console(&ep, api_key, None)?;
        // The key's one try.
        let meta: MetaInfo = console.client.get("/v1/meta/info").await?;
        let all = cameras(&console.client).await?;
        if all.is_empty() {
            return Err(DriverError::Unsupported("this console has no cameras in Protect yet".into()));
        }
        let Some(index) = chosen else {
            let nvr = match console.client.get::<Nvr>("/v1/nvrs").await {
                Ok(n) => n,
                Err(e) if e.is_auth() => return Err(e.into()),
                Err(_) => Nvr::default(),
            };
            return Err(DriverError::ChooseChannel(Box::new(listing(&nvr, &all))));
        };
        let cam = all
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this console has no camera {}", u32::from(index) + 1)))?;
        if !cam.connected() {
            return Err(disconnected(&cam));
        }
        let streams = console.streams(&cam.id).await.map_err(camera_error)?;
        let links = Links::of(&streams);
        let described = describe(&ep.host, self.rtsp_port, &links).await?;
        let saved = Saved {
            camera: cam.id.clone(),
            port: ep.port,
            pin: console.client.pin(),
            rtsp_port: self.rtsp_port,
            talk: cam.feature_flags.has_speaker,
            ptz: cam.ptz(),
        };
        info!(
            console = %ep.host,
            protect = ?meta.application_version,
            camera = %cam.display_name(),
            model = ?cam.model,
            channel = index,
            streams = ?described.streams.iter().map(|s| (s.id.as_str(), s.codec.clone(), s.width, s.height)).collect::<Vec<_>>(),
            "UniFi camera connected"
        );
        let info = driver_info(&cam, index, described.streams.clone(), &saved);
        let camera = UnifiCamera::new(host_of(&ep), console, saved, links);
        *camera.last.lock().expect("poisoned") = Some((Instant::now(), cam));
        *camera.described.lock().expect("poisoned") = Some(described);
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("UniFi details missing".into()))?;
        let mut ep = Endpoint::parse(host);
        ep.port = saved.port;
        let console = self.console(&ep, password.trim(), saved.pin.clone()).map_err(DriverError::from)?;
        Ok(Arc::new(UnifiCamera::new(host_of(&ep), console, saved, Links::default())))
    }
}

fn driver_info(cam: &Camera, index: u8, streams: Vec<StreamInfo>, saved: &Saved) -> DriverInfo {
    DriverInfo {
        name: cam.display_name(),
        model: cam.model.clone(),
        // Not in the integration API.
        firmware: None,
        // The console holds the camera (as an NVR's channel): no serial.
        serial: None,
        capabilities: cam.capabilities(),
        streams,
        channel: Some(index),
        extra: saved.to_json(),
        factory_login: false,
    }
}

/// One camera of a UniFi Protect console.
pub struct UnifiCamera {
    host: String,
    console: Arc<Console>,
    saved: Saved,
    /// The links as last read from the console (in memory only).
    links: Arc<Mutex<Links>>,
    /// The camera as last read, and when.
    last: Mutex<Option<(Instant, Camera)>>,
    /// What the links played when last described.
    described: Mutex<Option<Described>>,
}

impl UnifiCamera {
    fn new(host: String, console: Arc<Console>, saved: Saved, links: Links) -> Self {
        Self {
            host,
            console,
            saved,
            links: Arc::new(Mutex::new(links)),
            last: Mutex::new(None),
            described: Mutex::new(None),
        }
    }

    fn client(&self) -> &Client {
        &self.console.client
    }

    fn id(&self) -> &str {
        &self.saved.camera
    }

    fn links(&self) -> Links {
        self.links.lock().expect("poisoned").clone()
    }

    /// Reads the camera and its links now.
    async fn sync(&self) -> Result<Camera, DriverError> {
        let cam: Camera = self
            .client()
            .get(&format!("/v1/cameras/{}", self.id()))
            .await
            .map_err(camera_error)?;
        *self.last.lock().expect("poisoned") = Some((Instant::now(), cam.clone()));
        if cam.connected() {
            let streams = self.console.streams(self.id()).await.map_err(camera_error)?;
            let next = Links::of(&streams);
            let mut links = self.links.lock().expect("poisoned");
            if *links != next {
                debug!(console = %self.client().endpoint().host, camera = %self.id(), "RTSP links read");
                *links = next;
            }
        }
        Ok(cam)
    }

    /// Whether the sub link played when these links were described (one
    /// that didn't is main's link).
    fn sub_plays(&self, links: &Links) -> bool {
        self.described
            .lock()
            .expect("poisoned")
            .as_ref()
            .filter(|d| d.links == *links)
            .is_none_or(|d| d.sub_plays)
    }

    /// The camera read in the last few seconds, else now.
    async fn camera_now(&self) -> Result<Camera, DriverError> {
        if let Some((at, cam)) = self.last.lock().expect("poisoned").clone()
            && at.elapsed() < FRESH
        {
            return Ok(cam);
        }
        self.sync().await
    }

    fn ptz_slot(&self, preset: u32) -> Result<i64, DriverError> {
        if !self.saved.ptz {
            return Err(DriverError::Unsupported("this camera has no PTZ".into()));
        }
        if preset > PRESET_SLOTS {
            return Err(DriverError::InvalidSetting("no such preset".into()));
        }
        // 0 is the home position (Protect's slot -1), n its slot n - 1.
        Ok(i64::from(preset) - 1)
    }

    async fn goto(&self, slot: i64) -> Result<(), DriverError> {
        match self
            .client()
            .post_empty(&format!("/v1/cameras/{}/ptz/goto/{slot}", self.id()))
            .await
        {
            Ok(()) => Ok(()),
            // A slot nobody saved in Protect.
            Err(Error::NotFound(_) | Error::Status { status: 400, .. }) => {
                Err(DriverError::InvalidSetting("Protect has no preset saved in that slot".into()))
            }
            Err(e) => Err(e.into()),
        }
    }
}

#[async_trait]
impl CameraDriver for UnifiCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// The console's plain RTSP link; with no alias read yet (just
    /// restored), one that plays nothing until the first subscription.
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        let links = self.links();
        let sub_plays = self.sub_plays(&links);
        let alias = match stream {
            StreamId::Main => links.main.or(links.sub),
            StreamId::Sub if sub_plays => links.sub.or(links.main),
            StreamId::Sub => links.main,
        };
        StreamSource {
            url: protect::plain_link(&self.client().endpoint().host, self.saved.rtsp_port, alias.as_deref().unwrap_or("")),
            username: String::new(),
            password: String::new(),
        }
    }

    /// The camera again: its name, what it has, its place in the console's
    /// list, and its streams (described again only when its links changed).
    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let cam = self.camera_now().await?;
        let all = cameras(self.client()).await?;
        let index = all.iter().position(|c| c.id == self.saved.camera).ok_or_else(gone)?;
        let index = u8::try_from(index).unwrap_or(u8::MAX);
        let links = self.links();
        let cached = self
            .described
            .lock()
            .expect("poisoned")
            .clone()
            .filter(|d| d.links == links)
            .map(|d| d.streams);
        let streams = match cached {
            Some(s) => s,
            None => match describe(&self.client().endpoint().host, self.saved.rtsp_port, &links).await {
                Ok(d) => {
                    let s = d.streams.clone();
                    *self.described.lock().expect("poisoned") = Some(d);
                    s
                }
                Err(e) => {
                    debug!(camera = %self.id(), "streams not described ({e})");
                    return Ok(None);
                }
            },
        };
        Ok(Some(driver_info(&cam, index, streams, &self.saved)))
    }

    async fn snapshot(&self, stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        let high = stream == StreamId::Main;
        let (jpeg, _) = self
            .client()
            .send(
                reqwest::Method::GET,
                &format!("/v1/cameras/{}/snapshot?highQuality={high}", self.id()),
                None,
            )
            .await
            .map_err(camera_error)?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(DriverError::Other("the snapshot isn't a JPEG".into()));
        }
        Ok(jpeg)
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        match req {
            PtzRequest::Preset { preset } => {
                let slot = self.ptz_slot(*preset)?;
                self.goto(slot).await
            }
            PtzRequest::Guard if self.saved.ptz => self.goto(-1).await,
            _ => Err(DriverError::Unsupported(
                "Protect's API turns a UniFi PTZ only to its presets".into(),
            )),
        }
    }

    /// The home position and the numbered slots. Their names and positions
    /// are saved in Protect; the integration API doesn't list them.
    async fn ptz_presets(&self) -> Result<PtzPresets, DriverError> {
        if !self.saved.ptz {
            return Err(DriverError::Unsupported("PTZ presets".into()));
        }
        let mut presets = vec![PtzPreset {
            id: 0,
            name: "Home".into(),
        }];
        presets.extend((1..=PRESET_SLOTS).map(|n| PtzPreset {
            id: n,
            name: format!("Preset {n}"),
        }));
        Ok(PtzPresets {
            presets,
            max_presets: u16::try_from(PRESET_SLOTS + 1).unwrap_or(u16::MAX),
            max_name_length: 0,
        })
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a UniFi camera's siren isn't in Protect's API".into()))
    }

    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        if !self.saved.talk {
            return Err(DriverError::Unsupported("this camera has no speaker".into()));
        }
        let session: Talkback = self
            .client()
            .post(&format!("/v1/cameras/{}/talkback-session", self.id()), &json!({}))
            .await
            .map_err(camera_error)?;
        Ok(Box::new(OpusTalk::open(&session).await?))
    }

    /// The console's event feed, filtered to this camera. Subscribed before
    /// the camera is read, so nothing is missed in between; a camera Protect
    /// says isn't connected fails (the hub tries again), and its stream ends
    /// when Protect says it went, or when its RTSP links changed (the hub
    /// then subscribes again and plays the new ones).
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.console.subscribe().await?;
        let cam = self.sync().await?;
        if !cam.connected() {
            return Err(disconnected(&cam));
        }
        let timing = self.client().timing();
        struct State {
            rx: tokio::sync::broadcast::Receiver<Arc<Frame>>,
            tracker: Tracker,
            shown: BTreeSet<Detection>,
            id: String,
            console: Arc<Console>,
            links: Arc<Mutex<Links>>,
            check_at: Instant,
            every: Duration,
        }
        let state = State {
            rx,
            tracker: Tracker::new(self.id(), timing.pulse, timing.event_ttl),
            shown: BTreeSet::new(),
            id: self.id().to_string(),
            console: Arc::clone(&self.console),
            links: Arc::clone(&self.links),
            check_at: Instant::now() + timing.streams_check,
            every: timing.streams_check,
        };
        let stream = futures::stream::unfold(state, |mut s| async move {
            loop {
                let wake = s.tracker.next_deadline().map_or(s.check_at, |d| d.min(s.check_at));
                let got = tokio::select! {
                    r = s.rx.recv() => Some(r),
                    () = tokio::time::sleep_until(wake) => None,
                };
                let now = Instant::now();
                match got {
                    Some(Ok(frame)) => match &*frame {
                        Frame::Event(e) => s.tracker.apply(e, now),
                        Frame::Device(d) if d.model == "camera" && d.ids.contains(&s.id) => {
                            let gone = d.action == Action::Remove;
                            let left = d.state.as_deref().is_some_and(|st| !st.eq_ignore_ascii_case("CONNECTED"));
                            if gone || left {
                                info!(camera = %s.id, state = ?d.state, removed = gone, "Protect: the camera left");
                                return None;
                            }
                            continue;
                        }
                        Frame::Device(_) => continue,
                    },
                    Some(Err(RecvError::Lagged(n))) => {
                        debug!(camera = %s.id, "Protect frames: {n} missed");
                        continue;
                    }
                    Some(Err(RecvError::Closed)) => return None,
                    None => {
                        s.tracker.expire(now);
                        if now >= s.check_at {
                            s.check_at = now + s.every;
                            if let Ok(streams) = s.console.streams(&s.id).await {
                                let next = Links::of(&streams);
                                let changed = {
                                    let cur = s.links.lock().expect("poisoned");
                                    next.main.is_some() && next != *cur
                                };
                                if changed {
                                    info!(camera = %s.id, "Protect: the camera's RTSP links changed");
                                    *s.links.lock().expect("poisoned") = next;
                                    return None;
                                }
                            }
                        }
                    }
                }
                let active = s.tracker.active(now);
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
            camera: "66f1a2b3c4d5e6f708091a2b".into(),
            port: 8443,
            pin: Some("ab".repeat(32)),
            rtsp_port: 7447,
            talk: true,
            ptz: false,
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved));
        assert_eq!(Saved::from_json(&json!({})), None);
        let old = Saved::from_json(&json!({ "camera": "x" })).unwrap();
        assert_eq!((old.port, old.rtsp_port, old.pin), (443, 7447, None));
        assert!(!saved_has_alias(&Saved::from_json(&json!({ "camera": "x" })).unwrap().to_json()));
    }

    fn saved_has_alias(v: &Value) -> bool {
        v.to_string().contains("rtsp://") || v.to_string().contains("rtsps://")
    }

    #[test]
    fn links_prefer_medium_for_sub() {
        let s = Streams {
            high: Some("rtsps://10.0.0.1:7441/HiGh01?enableSrtp".into()),
            medium: None,
            low: Some("rtsps://10.0.0.1:7441/LoW01?enableSrtp".into()),
        };
        assert_eq!(
            Links::of(&s),
            Links {
                main: Some("HiGh01".into()),
                sub: Some("LoW01".into())
            }
        );
        let s = Streams {
            medium: Some("rtsps://10.0.0.1:7441/MeD01?enableSrtp".into()),
            ..s
        };
        assert_eq!(Links::of(&s).sub.as_deref(), Some("MeD01"));
        assert_eq!(host_of(&Endpoint::parse("10.0.0.1")), "10.0.0.1");
        assert_eq!(host_of(&Endpoint::parse("10.0.0.1:18700")), "10.0.0.1:18700");
    }
}
