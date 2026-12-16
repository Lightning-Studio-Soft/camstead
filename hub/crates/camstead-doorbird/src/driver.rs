//! `DoorbirdFactory` and `DoorbirdCamera`: the hub's driver for DoorBird
//! video door stations (brand `doorbird`, ADR 0080).
//!
//! Adding: the door station's address and a DoorBird user (made in the
//! DoorBird app, with the rights to watch and to use the API). Its API is
//! found without a login (HTTPS first, plain HTTP at home), then
//! `info.cgi` is the login's one try (`401` held 30 minutes; `423` a lock
//! of its own). The RTSP paths are tried best first (1080p, 720p, the
//! basic one) and the basic one is the sub stream; `audio-receive.cgi`
//! says whether there's sound.
//!
//! Live video is a frame source: RTSP's video with the API's sound
//! (`live.rs`). Snapshots from `image.cgi`; presses and motion from
//! `monitor.cgi` (a press is a visitor, which rings); talk through
//! `audio-transmit.cgi`. Nothing else is called: never the door's relays.
//!
//! What a camera keeps (`extra`): the API's scheme, port and certificate
//! pin, the RTSP port and paths, whether it has sound. The DoorBird user
//! and password are the camera's user and password.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_bridge::endpoint::{Typed, pick};
use camstead_bridge::rtsp::{RtspError, RtspStream};
use camstead_bridge::{Endpoint, Guard, Pin, Scheme, Tracker, Trust};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, UnitSource};
use camstead_core::api::{Capabilities, Detection, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource, TalkSink};
use futures::StreamExt;
use futures::stream::BoxStream;
use rustls::pki_types::CertificateDer;
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::api::{Device, Pace, Timing, hello};
use crate::events::{Lines, Said};
use crate::live::Live;
use crate::talk::DoorbirdTalk;

pub const BRAND: &str = "doorbird";

/// The RTSP paths, best first: 1080p (D11x), 720p (D10x and D21x from
/// firmware 129), then the one every DoorBird has, which is also the sub
/// stream.
pub const MAIN_PATHS: [&str; 3] = ["/mpeg/1080p/media.amp", "/mpeg/720p/media.amp", "/mpeg/media.amp"];
pub const SUB_PATH: &str = "/mpeg/media.amp";

/// Where a DoorBird listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    pub http: u16,
    pub https: u16,
    pub rtsp: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            http: 80,
            https: 443,
            rtsp: 554,
        }
    }
}

impl Ports {
    /// `http=…,https=…,rtsp=…` (`CAMSTEAD_DOORBIRD_PORTS`, for QA's fakes).
    pub fn parse(spec: &str) -> Self {
        let mut p = Self::default();
        for part in spec.split(',') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let Ok(v) = v.trim().parse() else { continue };
            match k.trim() {
                "http" => p.http = v,
                "https" => p.https = v,
                "rtsp" => p.rtsp = v,
                _ => {}
            }
        }
        p
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub ports: Ports,
    pub timing: Timing,
    /// More roots than the web's (a fake's own authority, in tests).
    pub roots: Vec<CertificateDer<'static>>,
}

pub struct DoorbirdFactory {
    guard: Arc<Guard>,
    paces: Mutex<HashMap<String, Arc<Pace>>>,
    opts: Options,
}

impl Default for DoorbirdFactory {
    fn default() -> Self {
        let ports = std::env::var("CAMSTEAD_DOORBIRD_PORTS")
            .map(|s| Ports::parse(&s))
            .unwrap_or_default();
        Self::new(Options {
            ports,
            ..Options::default()
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    tls: bool,
    port: u16,
    pin: Option<String>,
    rtsp_port: u16,
    main: String,
    sub: String,
    sound: bool,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({ "tls": self.tls, "port": self.port, "pin": self.pin, "rtspPort": self.rtsp_port,
                "main": self.main, "sub": self.sub, "sound": self.sound })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let port = |k: &str, d: u16| v[k].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(d);
        let path = |k: &str| v[k].as_str().filter(|p| p.starts_with("/mpeg/")).map(str::to_string);
        Some(Self {
            tls: v["tls"].as_bool().unwrap_or(false),
            port: port("port", 80),
            pin: v["pin"].as_str().map(str::to_string),
            rtsp_port: port("rtspPort", 554),
            main: path("main")?,
            sub: path("sub").unwrap_or_else(|| SUB_PATH.into()),
            sound: v["sound"].as_bool().unwrap_or(false),
        })
    }
}

impl DoorbirdFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            guard: Arc::new(Guard::new(opts.timing.hold)),
            paces: Mutex::new(HashMap::new()),
            opts,
        }
    }

    pub fn held(&self) -> usize {
        self.guard.held()
    }

    fn trust(&self, pin: Pin) -> Trust {
        Trust::with_roots(pin, &self.opts.roots)
    }

    /// One pace per door station, whoever calls it.
    fn pace(&self, host: &str) -> Arc<Pace> {
        Arc::clone(self.paces.lock().expect("poisoned").entry(host.to_string()).or_default())
    }

    /// HTTPS first; plain HTTP only on the home network.
    fn candidates(&self, typed: &Typed) -> Result<Vec<Endpoint>, DriverError> {
        let ports = self.opts.ports;
        let all = match (typed.scheme, typed.port) {
            (Some(s), Some(p)) => vec![(s, p)],
            (Some(Scheme::Https), None) => vec![(Scheme::Https, ports.https)],
            (Some(Scheme::Http), None) => vec![(Scheme::Http, ports.http)],
            (None, Some(p)) => vec![(Scheme::Https, p), (Scheme::Http, p)],
            (None, None) => vec![(Scheme::Https, ports.https), (Scheme::Http, ports.http)],
        };
        let home = typed.at_home();
        let out: Vec<Endpoint> = all
            .into_iter()
            .filter(|(s, _)| *s == Scheme::Https || home)
            .map(|(s, p)| Endpoint::new(s, &typed.host, p))
            .collect();
        if out.is_empty() {
            return Err(DriverError::InvalidSetting(
                "use https:// for a DoorBird outside the home network".into(),
            ));
        }
        Ok(out)
    }
}

/// The first path of `paths` that plays: its codec and size.
async fn describe_first(
    device: &Device,
    port: u16,
    paths: &[&'static str],
) -> Result<Option<(&'static str, &'static str, (u32, u32))>, DriverError> {
    for path in paths {
        device.paced().await;
        match camstead_rtsp::describe(&device.rtsp_link(port, path), device.user(), device.password()).await {
            Ok(d) => {
                let p = camstead_rtsp::check_codec(&d)?;
                return Ok(Some((path, p.codec, (p.width, p.height))));
            }
            Err(camstead_rtsp::DescribeError::NotFound(_)) => {}
            Err(camstead_rtsp::DescribeError::AuthFailed) => {
                return Err(DriverError::Unsupported(
                    "the DoorBird's RTSP refused this user: give it the right to watch".into(),
                ));
            }
            Err(e) => return Err(DriverError::Offline(format!("the DoorBird's RTSP: {}", DriverError::from(e)))),
        }
    }
    Ok(None)
}

fn capabilities(sound: bool) -> Capabilities {
    Capabilities {
        snapshot: true,
        audio: sound,
        talk: true,
        detections: vec![Detection::Visitor, Detection::Motion],
        ..Capabilities::default()
    }
}

#[async_trait]
impl DriverFactory for DoorbirdFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let user = req.username.trim();
        if user.is_empty() || req.password.is_empty() {
            return Err(DriverError::InvalidSetting("type the DoorBird user and its password".into()));
        }
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let timing = self.opts.timing;
        let pace = self.pace(&typed.host);
        let ep = pick(self.candidates(&typed)?, |ep| {
            let trust = self.trust(Pin::Unknown);
            let pace = Arc::clone(&pace);
            async move {
                pace.wait(timing.pace).await;
                let http = camstead_bridge::http_client(&trust, timing.request)?;
                hello(&http, &ep.base()).await
            }
        })
        .await
        .map_err(|why| DriverError::Offline(format!("no DoorBird answers at {} ({why})", typed.host)))?;
        let device = Device::new(
            ep.clone(),
            user,
            &req.password,
            self.trust(Pin::Unknown),
            Arc::clone(&self.guard),
            pace,
            timing,
        )?;
        // The login's one try.
        let details = device.info().await?;
        let rtsp_port = self.opts.ports.rtsp;
        let (main, codec, size) = describe_first(&device, rtsp_port, &MAIN_PATHS)
            .await?
            .ok_or_else(|| DriverError::Unsupported("this DoorBird has no RTSP stream".into()))?;
        let (sub, sub_codec, sub_size) = if main == SUB_PATH {
            (main, codec, size)
        } else {
            describe_first(&device, rtsp_port, &[SUB_PATH])
                .await
                .ok()
                .flatten()
                .unwrap_or((main, codec, size))
        };
        let sound = match device.audio().await {
            Ok(r) => {
                let mut body = r.bytes_stream();
                matches!(
                    tokio::time::timeout(std::time::Duration::from_secs(3), body.next()).await,
                    Ok(Some(Ok(b))) if !b.is_empty()
                )
            }
            Err(e) => {
                debug!(door = %ep.base(), "no sound from the DoorBird: {e}");
                false
            }
        };
        let saved = Saved {
            tls: ep.tls(),
            port: ep.port,
            pin: device.trust().pin().to_kept(),
            rtsp_port,
            main: main.into(),
            sub: sub.into(),
            sound,
        };
        info!(door = %ep.base(), model = ?details.device_type, main, sound, "DoorBird connected");
        let stream = |id, codec: &str, (width, height): (u32, u32)| StreamInfo {
            id,
            codec: codec.into(),
            width,
            height,
            fps: 0,
            bitrate_kbps: 0,
        };
        let info = DriverInfo {
            name: details.device_type.clone().unwrap_or_else(|| "DoorBird".into()),
            model: details.device_type.clone().or_else(|| Some("DoorBird".into())),
            firmware: details.firmware.clone(),
            serial: details.mac.clone(),
            capabilities: capabilities(sound),
            streams: vec![stream(StreamId::Main, codec, size), stream(StreamId::Sub, sub_codec, sub_size)],
            channel: None,
            extra: saved.to_json(),
            factory_login: false,
        };
        Ok((Arc::new(DoorbirdCamera::new(&typed.host, Arc::new(device), saved)), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("DoorBird details missing".into()))?;
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let scheme = if saved.tls { Scheme::Https } else { Scheme::Http };
        let ep = Endpoint::new(scheme, &typed.host, typed.port.unwrap_or(saved.port));
        let device = Device::new(
            ep,
            username.trim(),
            password,
            self.trust(Pin::from_kept(saved.pin.as_deref())),
            Arc::clone(&self.guard),
            self.pace(&typed.host),
            self.opts.timing,
        )?;
        Ok(Arc::new(DoorbirdCamera::new(&typed.host, Arc::new(device), saved)))
    }
}

/// A stream opened with the door station's login: RTSP's video, the API's sound.
struct DoorbirdFeeds {
    device: Arc<Device>,
    saved: Saved,
}

#[async_trait]
impl FeedOpener for DoorbirdFeeds {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let path = match stream {
            StreamId::Main => &self.saved.main,
            _ => &self.saved.sub,
        };
        let link = self.device.rtsp_link(self.saved.rtsp_port, path);
        let url = url::Url::parse(&link).map_err(|_| FeedError::Camera("the DoorBird's RTSP link".into()))?;
        self.device.check().map_err(|_| FeedError::Refused)?;
        self.device.paced().await;
        let video = RtspStream::open(&url, self.device.user(), self.device.password())
            .await
            .map_err(|e| match e {
                RtspError::Refused => FeedError::Refused,
                RtspError::NotFound => FeedError::Camera("the DoorBird has no stream at that path".into()),
                RtspError::Failed(m) => FeedError::Camera(m),
            })?;
        let audio = if self.saved.sound {
            match self.device.audio().await {
                Ok(r) => Some(r),
                Err(e) => {
                    debug!(door = %self.device.endpoint().base(), "the DoorBird's sound: {e}; video alone");
                    None
                }
            }
        } else {
            None
        };
        Ok(Box::new(Live::new(video, audio)))
    }
}

/// One door station.
pub struct DoorbirdCamera {
    host: String,
    device: Arc<Device>,
    frames: Arc<FeedFrames>,
}

impl DoorbirdCamera {
    fn new(host: &str, device: Arc<Device>, saved: Saved) -> Self {
        let feeds = DoorbirdFeeds {
            device: Arc::clone(&device),
            saved,
        };
        Self {
            host: host.to_string(),
            device,
            frames: FeedFrames::new(BRAND, Arc::new(feeds)),
        }
    }
}

#[async_trait]
impl CameraDriver for DoorbirdCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(self.device.snapshot().await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ on a DoorBird".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a DoorBird has no siren".into()))
    }

    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        Ok(Box::new(DoorbirdTalk::open(Arc::clone(&self.device)).await?))
    }

    /// Presses and motion from `monitor.cgi`, while it stays open.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let resp = self.device.monitor().await?;
        let timing = self.device.timing();
        struct State {
            body: BoxStream<'static, reqwest::Result<bytes::Bytes>>,
            lines: Lines,
            tracker: Tracker,
            shown: BTreeSet<Detection>,
            door: String,
        }
        let state = State {
            body: resp.bytes_stream().boxed(),
            lines: Lines::default(),
            tracker: Tracker::new(timing.pulse, timing.motion_ttl),
            shown: BTreeSet::new(),
            door: self.device.endpoint().base(),
        };
        let stream = futures::stream::unfold(state, |mut s| async move {
            loop {
                let now = Instant::now();
                s.tracker.expire(now);
                let active = s.tracker.active(now);
                if active != s.shown {
                    s.shown = active.clone();
                    return Some((DriverEvent::Detections(active), s));
                }
                let wake = s.tracker.next_deadline();
                let chunk = tokio::select! {
                    c = s.body.next() => c,
                    () = async {
                        match wake {
                            Some(w) => tokio::time::sleep_until(w).await,
                            None => std::future::pending().await,
                        }
                    } => continue,
                };
                match chunk {
                    Some(Ok(b)) => {
                        let now = Instant::now();
                        for said in s.lines.feed(&b) {
                            match said {
                                Said::Doorbell(true) => s.tracker.pulse([Detection::Visitor], now),
                                Said::Doorbell(false) => {}
                                Said::Motion(on) => s.tracker.set("motion", [Detection::Motion], on, now),
                            }
                        }
                    }
                    _ => {
                        info!(door = %s.door, "the DoorBird's monitor ended");
                        return None;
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

    #[test]
    fn ports_from_the_environment() {
        assert_eq!(
            Ports::parse("http=19810,rtsp=19812"),
            Ports {
                http: 19810,
                https: 443,
                rtsp: 19812
            }
        );
        assert_eq!(Ports::parse("junk"), Ports::default());
    }

    #[test]
    fn what_a_camera_keeps_round_trips() {
        let s = Saved {
            tls: false,
            port: 80,
            pin: None,
            rtsp_port: 554,
            main: "/mpeg/720p/media.amp".into(),
            sub: SUB_PATH.into(),
            sound: true,
        };
        assert_eq!(Saved::from_json(&s.to_json()), Some(s));
        assert_eq!(Saved::from_json(&json!({ "main": "/open-door.cgi" })), None);
    }

    #[test]
    fn plain_http_only_at_home() {
        let f = DoorbirdFactory::new(Options::default());
        let at_home = f.candidates(&Typed::parse("192.168.1.20").unwrap()).unwrap();
        assert_eq!(
            at_home.iter().map(|e| (e.scheme, e.port)).collect::<Vec<_>>(),
            vec![(Scheme::Https, 443), (Scheme::Http, 80)]
        );
        let away = f.candidates(&Typed::parse("door.example.com").unwrap()).unwrap();
        assert_eq!(away.iter().map(|e| e.scheme).collect::<Vec<_>>(), vec![Scheme::Https]);
        assert!(f.candidates(&Typed::parse("http://door.example.com").unwrap()).is_err());
    }
}
