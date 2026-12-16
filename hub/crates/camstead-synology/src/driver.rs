//! `SynologyFactory` and `SynologyCamera`: the hub's driver for a
//! Synology NAS's Surveillance Station (brand `synology`, ADR 0076).
//!
//! Adding: the NAS's address and a DSM account that may use Surveillance
//! Station (without 2-step verification). The address is checked without
//! the login (`SYNO.API.Info`), then the password is sent once; the
//! cameras are channels (`choose_channel`, by Surveillance Station's id).
//!
//! Live video: Surveillance Station's own RTSP server, at a live view path
//! asked for at each connect (`GetLiveViewPath`: the account and a stream
//! key that expires, an hour by default) and read by the driver itself as
//! the camera's frame source, at the address the owner typed. Main and sub
//! are the same stream (Surveillance Station's live stream): the hub keeps
//! one open. Snapshots from `GetSnapshot`; events from the recordings it
//! makes for motion, alarms and analytics (`Recording` `List`, read every
//! few seconds while the hub watches).
//!
//! What a camera keeps (`extra`): its id, the scheme, port and certificate
//! pin. Never the password or a stream key.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use camstead_bridge::endpoint::{Ports, Typed, candidates, pick};
use camstead_bridge::rtsp::{RtspError, RtspStream};
use camstead_bridge::{Endpoint, Guard, Pin, Scheme, Shared, Tracker, Trust};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, UnitSource};
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::StreamExt;
use futures::stream::BoxStream;
use rustls::pki_types::CertificateDer;
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::api::{Camera, Error, LivePath, Nas, Recording, Timing, info as api_info};

pub const BRAND: &str = "synology";

/// DSM's ports: 5001 (HTTPS), 5000 (HTTP).
pub const PORTS: Ports = Ports {
    http: 5000,
    https: 5001,
    untyped: &[(Scheme::Https, 5001), (Scheme::Http, 5000)],
};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub timing: Timing,
    /// More roots than the web's (a fake's own authority).
    pub roots: Vec<CertificateDer<'static>>,
}

pub struct SynologyFactory {
    nases: Shared<Nas>,
    guard: Arc<Guard>,
    opts: Options,
}

impl Default for SynologyFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    camera: i64,
    tls: bool,
    port: u16,
    pin: Option<String>,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({ "camera": self.camera, "tls": self.tls, "port": self.port, "pin": self.pin })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            camera: v["camera"].as_i64()?,
            tls: v["tls"].as_bool().unwrap_or(true),
            port: v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(5001),
            pin: v["pin"].as_str().map(str::to_string),
        })
    }
}

impl SynologyFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            nases: Shared::default(),
            guard: Arc::new(Guard::new(opts.timing.hold)),
            opts,
        }
    }

    /// Logins held after a refusal (tests).
    pub fn held(&self) -> usize {
        self.guard.held()
    }

    fn trust(&self, pin: Pin) -> Trust {
        Trust::with_roots(pin, &self.opts.roots)
    }

    fn nas(&self, ep: &Endpoint, account: &str, password: &str, pin: Pin) -> Result<Arc<Nas>, Error> {
        let key = camstead_bridge::login_key(&format!("{}://{}", ep.scheme.as_str(), ep.keep()), account, password);
        if let Some(n) = self.nases.get(&key) {
            return Ok(n);
        }
        let nas = Nas::new(
            ep.clone(),
            account,
            password,
            self.trust(pin),
            Arc::clone(&self.guard),
            self.opts.timing,
        )?;
        Ok(self.nases.get_or_insert_with(&key, || nas))
    }
}

fn capabilities(cam: &Camera) -> Capabilities {
    Capabilities {
        snapshot: true,
        audio: cam.audio_codec != 0,
        detections: vec![Detection::Motion],
        ..Capabilities::default()
    }
}

fn streams(codec: &str, (width, height): (u32, u32)) -> Vec<StreamInfo> {
    [StreamId::Main, StreamId::Sub]
        .into_iter()
        .map(|id| StreamInfo {
            id,
            codec: codec.to_string(),
            width,
            height,
            fps: 0,
            bitrate_kbps: 0,
        })
        .collect()
}

fn driver_info(cam: &Camera, index: usize, codec: &str, size: (u32, u32), saved: &Saved) -> DriverInfo {
    DriverInfo {
        name: cam.display_name(),
        model: cam.model(),
        firmware: None,
        serial: None,
        capabilities: capabilities(cam),
        streams: streams(codec, size),
        channel: Some(u8::try_from(index).unwrap_or(u8::MAX)),
        extra: saved.to_json(),
        factory_login: false,
    }
}

fn listing(cams: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Nvr,
        name: "Surveillance Station".into(),
        model: Some("Synology".into()),
        channels: cams
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.display_name(),
                online: c.online(),
                model: c.model(),
                added: false,
                capabilities: capabilities(c),
            })
            .collect(),
    }
}

/// The camera's live link now, at the address the owner typed.
async fn live(nas: &Nas, camera: i64) -> Result<LivePath, Error> {
    let raw = nas.live_path(camera).await?;
    LivePath::parse(&raw, &nas.endpoint().host)
}

#[async_trait]
impl DriverFactory for SynologyFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let account = req.username.trim();
        if account.is_empty() || req.password.is_empty() {
            return Err(DriverError::InvalidSetting("type the DSM account and its password".into()));
        }
        let chosen = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let tries = candidates(&typed, &PORTS).map_err(DriverError::InvalidSetting)?;
        let timeout = self.opts.timing.request;
        let ep = pick(tries, |ep| {
            let trust = self.trust(Pin::Unknown);
            async move {
                let http = camstead_bridge::http_client(&trust, timeout)?;
                api_info(&http, &ep.base()).await.map(|_| ()).map_err(|e| e.to_string())
            }
        })
        .await
        .map_err(|why| DriverError::Offline(format!("no Synology answers at {} ({why})", typed.host)))?;
        let nas = self.nas(&ep, account, &req.password, Pin::Unknown)?;
        // The password's one try.
        nas.login().await?;
        let cams = nas.cameras().await?;
        if cams.is_empty() {
            return Err(DriverError::Unsupported("Surveillance Station has no cameras yet".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&cams))));
        };
        let cam = cams
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("Surveillance Station has no camera {}", u32::from(index) + 1)))?;
        if cam.disabled() {
            return Err(DriverError::Unsupported(format!(
                "{} is disabled in Surveillance Station",
                cam.display_name()
            )));
        }
        if !cam.online() {
            return Err(DriverError::Offline(format!(
                "Surveillance Station can't reach {}",
                cam.display_name()
            )));
        }
        // Its stream answers, and what it is.
        let path = live(&nas, cam.id).await?;
        let (codec, size) = match camstead_rtsp::describe(path.url.as_str(), &path.username, &path.password).await {
            Ok(d) => {
                let p = camstead_rtsp::check_codec(&d)?;
                let size = if p.width > 0 { (p.width, p.height) } else { cam.size() };
                (p.codec, size)
            }
            Err(camstead_rtsp::DescribeError::Unreachable(_)) => {
                return Err(DriverError::Offline(format!(
                    "Surveillance Station's RTSP doesn't answer at {} (is its RTSP port open?)",
                    camstead_bridge::redact::origin(path.url.as_str())
                )));
            }
            Err(e) => {
                return Err(DriverError::Offline(format!(
                    "Surveillance Station's stream: {}",
                    DriverError::from(e)
                )));
            }
        };
        let saved = Saved {
            camera: cam.id,
            tls: ep.tls(),
            port: ep.port,
            pin: nas.trust().pin().to_kept(),
        };
        info!(nas = %ep.base(), camera = %cam.display_name(), id = cam.id, codec, channel = index, "Synology camera connected");
        let info = driver_info(&cam, usize::from(index), codec, size, &saved);
        Ok((Arc::new(SynologyCamera::new(nas, saved)), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Synology details missing".into()))?;
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let scheme = if saved.tls { Scheme::Https } else { Scheme::Http };
        let ep = Endpoint::new(scheme, &typed.host, typed.port.unwrap_or(saved.port));
        let nas = self
            .nas(&ep, username.trim(), password, Pin::from_kept(saved.pin.as_deref()))
            .map_err(DriverError::from)?;
        Ok(Arc::new(SynologyCamera::new(nas, saved)))
    }
}

/// A camera's stream: a fresh live path at each connect, read here.
struct KeyedFeeds {
    nas: Arc<Nas>,
    camera: i64,
}

#[async_trait]
impl FeedOpener for KeyedFeeds {
    async fn open(&self, _stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let path = live(&self.nas, self.camera).await.map_err(|e| match e {
            e if e.is_auth() => FeedError::Refused,
            e => FeedError::Camera(e.to_string()),
        })?;
        let stream = RtspStream::open(&path.url, &path.username, &path.password)
            .await
            .map_err(|e| match e {
                // A key asked for just now: not held as a refused login.
                RtspError::Refused => FeedError::Camera("Surveillance Station refused its own stream key".into()),
                e => FeedError::Camera(e.to_string()),
            })?;
        Ok(Box::new(stream))
    }
}

/// One camera of a Surveillance Station.
pub struct SynologyCamera {
    host: String,
    nas: Arc<Nas>,
    saved: Saved,
    frames: Arc<FeedFrames>,
}

impl SynologyCamera {
    fn new(nas: Arc<Nas>, saved: Saved) -> Self {
        let frames = FeedFrames::new(
            BRAND,
            Arc::new(KeyedFeeds {
                nas: Arc::clone(&nas),
                camera: saved.camera,
            }),
        );
        Self {
            host: nas.endpoint().keep(),
            nas,
            saved,
            frames,
        }
    }
}

/// A recording's events into the tracker; the first read only takes what
/// is open now (what ended before isn't news).
struct Watch {
    known: HashSet<String>,
    open: HashSet<String>,
    first: bool,
    /// The newest recording's start seen (the NAS's clock): reads ask from
    /// an hour before it, whatever order the NAS lists them in.
    newest: i64,
}

impl Watch {
    fn new() -> Self {
        Self {
            known: HashSet::new(),
            open: HashSet::new(),
            first: true,
            newest: 0,
        }
    }

    fn from(&self) -> i64 {
        (self.newest - 3600).max(0)
    }

    fn apply(&mut self, recs: &[Recording], tracker: &mut Tracker, now: Instant) {
        let kinds = [Detection::Motion];
        self.newest = recs.iter().map(|r| r.start_time).fold(self.newest, i64::max);
        let mut listed = HashSet::new();
        for r in recs.iter().filter(|r| r.is_event()) {
            let key = r.key();
            listed.insert(key.clone());
            if r.recording {
                if self.open.insert(key.clone()) {
                    tracker.begin(&key, kinds, now);
                }
            } else if self.open.remove(&key) {
                tracker.end(&key, [], now);
            } else if !self.first && !self.known.contains(&key) {
                // Began and ended between two reads.
                tracker.end(&key, kinds, now);
            }
            self.known.insert(key);
        }
        let gone: Vec<String> = self.open.iter().filter(|k| !listed.contains(*k)).cloned().collect();
        for k in gone {
            self.open.remove(&k);
            tracker.end(&k, [], now);
        }
        self.first = false;
    }
}

#[async_trait]
impl CameraDriver for SynologyCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    /// Main and sub are Surveillance Station's one live stream.
    fn single_stream(&self, _model: Option<&str>) -> bool {
        true
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let cams = self.nas.cameras().await?;
        let (index, cam) = cams
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == self.saved.camera)
            .ok_or_else(|| DriverError::Offline("Surveillance Station no longer has this camera".into()))?;
        Ok(Some(driver_info(cam, index, cam.codec(), cam.size(), &self.saved)))
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(self.nas.snapshot(self.saved.camera).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ through Surveillance Station".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a siren through Surveillance Station".into()))
    }

    /// The camera's event recordings, read every few seconds: one that
    /// records now is a motion; it ends when its recording does. The stream
    /// ends when the camera leaves Surveillance Station or the NAS stops
    /// answering; the hub subscribes again.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let cams = self.nas.cameras().await?;
        let cam = cams
            .iter()
            .find(|c| c.id == self.saved.camera)
            .ok_or_else(|| DriverError::Offline("Surveillance Station no longer has this camera".into()))?;
        if !cam.online() {
            return Err(DriverError::Offline(format!(
                "Surveillance Station can't reach {}",
                cam.display_name()
            )));
        }
        let timing = self.nas.timing();
        struct State {
            nas: Arc<Nas>,
            camera: i64,
            watch: Watch,
            tracker: Tracker,
            shown: BTreeSet<Detection>,
            next_read: Instant,
        }
        let state = State {
            nas: Arc::clone(&self.nas),
            camera: self.saved.camera,
            watch: Watch::new(),
            tracker: Tracker::new(timing.pulse, timing.event_ttl),
            shown: BTreeSet::new(),
            next_read: Instant::now(),
        };
        let stream = futures::stream::unfold(state, move |mut s| async move {
            loop {
                let wake = s.tracker.next_deadline().map_or(s.next_read, |d| d.min(s.next_read));
                tokio::time::sleep_until(wake).await;
                let now = Instant::now();
                if now >= s.next_read {
                    s.next_read = now + timing.poll;
                    match s.nas.recordings(s.camera, s.watch.from()).await {
                        Ok(recs) => s.watch.apply(&recs, &mut s.tracker, Instant::now()),
                        Err(e) => {
                            debug!(camera = s.camera, "Surveillance Station's recordings: {e}");
                            return None;
                        }
                    }
                }
                s.tracker.expire(Instant::now());
                let active = s.tracker.active(Instant::now());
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
    use std::time::Duration;

    fn rec(id: i64, reason: i64, recording: bool) -> Recording {
        serde_json::from_value(json!({ "id": id, "cameraId": 1, "reason": reason, "startTime": id, "recording": recording })).unwrap()
    }

    #[test]
    fn what_a_camera_keeps_comes_back() {
        let saved = Saved {
            camera: 7,
            tls: true,
            port: 5001,
            pin: Some("ab".repeat(32)),
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved));
        assert_eq!(Saved::from_json(&json!({})), None);
    }

    #[tokio::test(start_paused = true)]
    async fn recordings_become_events_and_old_ones_dont() {
        let mut w = Watch::new();
        let mut t = Tracker::new(Duration::from_secs(5), Duration::from_secs(600));
        let now = Instant::now();
        // The first read: an old motion and a continuous recording: nothing.
        w.apply(&[rec(1, 2, false), rec(2, 1, true)], &mut t, now);
        assert!(t.active(now).is_empty());
        // A motion recording starts, then ends.
        w.apply(&[rec(3, 2, true), rec(1, 2, false)], &mut t, now);
        assert_eq!(t.active(now), [Detection::Motion].into());
        w.apply(&[rec(3, 2, false)], &mut t, now + Duration::from_secs(30));
        assert!(t.active(now + Duration::from_secs(30)).is_empty());
        // One that began and ended between two reads: a pulse.
        w.apply(&[rec(4, 7, false), rec(3, 2, false)], &mut t, now + Duration::from_secs(40));
        assert_eq!(t.active(now + Duration::from_secs(41)), [Detection::Motion].into());
    }
}
