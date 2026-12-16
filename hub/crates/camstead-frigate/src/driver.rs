//! `FrigateFactory` and `FrigateCamera`: the hub's driver for Frigate's
//! cameras (brand `frigate`, ADR 0077).
//!
//! Adding: Frigate's address (8971, its authenticated port with its own
//! certificate, or 5000 on the home network without a login) and, on 8971,
//! a Frigate user and password (a viewer is enough). `/api/version` is
//! checked without the login, then the password is sent once; the cameras
//! of `/api/config` are channels.
//!
//! Live video: go2rtc's restream (`rtsp://<frigate>:<go2rtc.rtsp.listen>/<stream>`,
//! the camera's `live.streams`: main, and its sub stream where there is
//! one), with go2rtc's RTSP login when it has one. That login is read from
//! `/api/config` (as any signed-in user may), kept in memory only, and the
//! stream is read by the driver itself (the camera's frame source), so no
//! stored link carries it. Snapshots from `latest.jpg`; events from
//! Frigate's WebSocket (`events`: tracked objects and sounds;
//! `<camera>/motion`), one per server.
//!
//! What a camera keeps (`extra`): its name in Frigate, the scheme, port and
//! certificate pin. Never the password, a token or go2rtc's login.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use camstead_bridge::endpoint::{Ports, Typed, candidates, pick};
use camstead_bridge::rtsp::RtspStream;
use camstead_bridge::{Endpoint, Guard, Pin, Scheme, Shared, Tracker, Trust};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, UnitSource};
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::StreamExt;
use futures::stream::BoxStream;
use rustls::pki_types::CertificateDer;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tracing::{debug, info};

use crate::api::{Camera, Config, Error, Server, Timing, kind_of, version};
use crate::feed::{Feed, Said};

pub const BRAND: &str = "frigate";

/// Frigate's ports: 8971 (authenticated, HTTPS), 5000 (internal, HTTP).
pub const PORTS: Ports = Ports {
    http: 5000,
    https: 8971,
    untyped: &[(Scheme::Https, 8971), (Scheme::Http, 5000)],
};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub timing: Timing,
    pub roots: Vec<CertificateDer<'static>>,
}

/// A server and its feed, shared by its cameras.
pub struct Frigate {
    pub server: Server,
    pub feed: Feed,
}

pub struct FrigateFactory {
    servers: Shared<Frigate>,
    guard: Arc<Guard>,
    opts: Options,
}

impl Default for FrigateFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    camera: String,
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
            camera: v["camera"].as_str().filter(|s| !s.is_empty())?.to_string(),
            tls: v["tls"].as_bool().unwrap_or(true),
            port: v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(8971),
            pin: v["pin"].as_str().map(str::to_string),
        })
    }
}

impl FrigateFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            servers: Shared::default(),
            guard: Arc::new(Guard::new(opts.timing.hold)),
            opts,
        }
    }

    pub fn held(&self) -> usize {
        self.guard.held()
    }

    fn trust(&self, pin: Pin) -> Trust {
        Trust::with_roots(pin, &self.opts.roots)
    }

    fn frigate(&self, ep: &Endpoint, user: &str, password: &str, pin: Pin) -> Result<Arc<Frigate>, Error> {
        let key = camstead_bridge::login_key(&format!("{}://{}", ep.scheme.as_str(), ep.keep()), user, password);
        if let Some(f) = self.servers.get(&key) {
            return Ok(f);
        }
        let server = Server::new(
            ep.clone(),
            user,
            password,
            self.trust(pin),
            Arc::clone(&self.guard),
            self.opts.timing,
        )?;
        Ok(self.servers.get_or_insert_with(&key, || Frigate {
            server,
            feed: Feed::default(),
        }))
    }
}

fn capabilities(cam: &Camera) -> Capabilities {
    Capabilities {
        snapshot: true,
        // go2rtc passes the camera's sound on when it has some (`audio`
        // in Frigate's config is its sound detection, not the stream's).
        audio: true,
        detections: cam.detections.clone(),
        ..Capabilities::default()
    }
}

fn listing(version: &str, config: &Config) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Nvr,
        name: "Frigate".into(),
        model: Some(if version.is_empty() {
            "Frigate".into()
        } else {
            format!("Frigate {version}")
        }),
        channels: config
            .cameras
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: pretty(&c.name),
                online: c.enabled && c.main.is_some(),
                model: None,
                added: false,
                capabilities: capabilities(c),
            })
            .collect(),
    }
}

/// `front_door` as `Front door`.
pub fn pretty(name: &str) -> String {
    let s = name.replace(['_', '-'], " ");
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn restream(server: &Server, config: &Config, stream: &str) -> url::Url {
    let ep = server.endpoint();
    url::Url::parse(&format!("rtsp://{}:{}/{stream}", ep.url_host(), config.rtsp_port)).expect("an RTSP link")
}

fn driver_info(cam: &Camera, index: usize, streams: Vec<StreamInfo>, saved: &Saved) -> DriverInfo {
    DriverInfo {
        name: pretty(&cam.name),
        model: Some("Frigate".into()),
        firmware: None,
        serial: None,
        capabilities: capabilities(cam),
        streams,
        channel: Some(u8::try_from(index).unwrap_or(u8::MAX)),
        extra: saved.to_json(),
        factory_login: false,
    }
}

/// What a restream plays: one DESCRIBE.
async fn describe(server: &Server, config: &Config, stream: &str, id: StreamId) -> Result<StreamInfo, DriverError> {
    let url = restream(server, config, stream);
    let (user, pass) = config.rtsp_login.clone().unwrap_or_default();
    match camstead_rtsp::describe(url.as_str(), &user, &pass).await {
        Ok(d) => {
            let p = camstead_rtsp::check_codec(&d)?;
            Ok(StreamInfo {
                id,
                codec: p.codec.into(),
                width: p.width,
                height: p.height,
                fps: 0,
                bitrate_kbps: 0,
            })
        }
        Err(camstead_rtsp::DescribeError::Unreachable(_)) => Err(DriverError::Offline(format!(
            "Frigate's restream doesn't answer on port {} (is go2rtc's RTSP open?)",
            config.rtsp_port
        ))),
        Err(e) => Err(DriverError::Offline(format!(
            "Frigate's restream of {stream}: {}",
            DriverError::from(e)
        ))),
    }
}

#[async_trait]
impl DriverFactory for FrigateFactory {
    fn brand(&self) -> &str {
        BRAND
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
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let tries = candidates(&typed, &PORTS).map_err(DriverError::InvalidSetting)?;
        let timeout = self.opts.timing.request;
        let ep = pick(tries, |ep| {
            let trust = self.trust(Pin::Unknown);
            async move { version(&ep, &trust, timeout).await.map(|_| ()) }
        })
        .await
        .map_err(|why| DriverError::Offline(format!("no Frigate answers at {} ({why})", typed.host)))?;
        let user = req.username.trim();
        let frigate = self.frigate(&ep, user, &req.password, Pin::Unknown)?;
        let server = &frigate.server;
        // The password's one try (none without one).
        server.check_login().await?;
        let config = server.config().await?;
        if config.cameras.is_empty() {
            return Err(DriverError::Unsupported("Frigate has no cameras".into()));
        }
        let Some(index) = chosen else {
            let v = version(&ep, server.trust(), timeout).await.unwrap_or_default();
            return Err(DriverError::ChooseChannel(Box::new(listing(&v, &config))));
        };
        let cam = config
            .cameras
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("Frigate has no camera {}", u32::from(index) + 1)))?;
        if !cam.enabled {
            return Err(DriverError::Unsupported(format!("{} is turned off in Frigate", pretty(&cam.name))));
        }
        let Some(main) = cam.main.clone() else {
            return Err(DriverError::Unsupported(format!(
                "Frigate has no restream for {}: add it to go2rtc's streams",
                pretty(&cam.name)
            )));
        };
        let main_info = describe(server, &config, &main, StreamId::Main).await?;
        let sub_info = match cam.sub.as_deref() {
            Some(s) if s != main => describe(server, &config, s, StreamId::Sub).await.unwrap_or_else(|_| StreamInfo {
                id: StreamId::Sub,
                ..main_info.clone()
            }),
            _ => StreamInfo {
                id: StreamId::Sub,
                ..main_info.clone()
            },
        };
        let saved = Saved {
            camera: cam.name.clone(),
            tls: ep.tls(),
            port: ep.port,
            pin: server.trust().pin().to_kept(),
        };
        info!(frigate = %ep.base(), camera = %cam.name, main = %main, sub = ?cam.sub, %config, "Frigate camera connected");
        let info = driver_info(&cam, usize::from(index), vec![main_info, sub_info], &saved);
        Ok((Arc::new(FrigateCamera::new(Arc::clone(&frigate), saved)), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Frigate details missing".into()))?;
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let scheme = if saved.tls { Scheme::Https } else { Scheme::Http };
        let ep = Endpoint::new(scheme, &typed.host, typed.port.unwrap_or(saved.port));
        let frigate = self
            .frigate(&ep, username.trim(), password, Pin::from_kept(saved.pin.as_deref()))
            .map_err(DriverError::from)?;
        Ok(Arc::new(FrigateCamera::new(frigate, saved)))
    }
}

/// A camera's restream, read by the driver with go2rtc's login of now.
struct FrigateFeeds {
    frigate: Arc<Frigate>,
    camera: String,
}

#[async_trait]
impl FeedOpener for FrigateFeeds {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let server = &self.frigate.server;
        let config = server.config().await.map_err(|e| match e {
            e if e.is_auth() => FeedError::Refused,
            e => FeedError::Camera(e.to_string()),
        })?;
        let cam = config
            .cameras
            .iter()
            .find(|c| c.name == self.camera)
            .ok_or_else(|| FeedError::Camera("Frigate no longer has this camera".into()))?;
        let name = match stream {
            StreamId::Main => cam.main.clone(),
            StreamId::Sub => cam.sub.clone().or_else(|| cam.main.clone()),
        }
        .ok_or_else(|| FeedError::Camera("Frigate has no restream for this camera".into()))?;
        let (user, pass) = config.rtsp_login.clone().unwrap_or_default();
        let s = RtspStream::open(&restream(server, &config, &name), &user, &pass)
            .await
            .map_err(|e| FeedError::Camera(format!("Frigate's restream: {e}")))?;
        Ok(Box::new(s))
    }
}

/// One camera of a Frigate.
pub struct FrigateCamera {
    host: String,
    frigate: Arc<Frigate>,
    saved: Saved,
    frames: Arc<FeedFrames>,
}

impl FrigateCamera {
    fn new(frigate: Arc<Frigate>, saved: Saved) -> Self {
        let frames = FeedFrames::new(
            BRAND,
            Arc::new(FrigateFeeds {
                frigate: Arc::clone(&frigate),
                camera: saved.camera.clone(),
            }),
        );
        Self {
            host: frigate.server.endpoint().keep(),
            frigate,
            saved,
            frames,
        }
    }

    async fn camera(&self) -> Result<(usize, Camera), DriverError> {
        let config = self.frigate.server.config().await?;
        config
            .cameras
            .iter()
            .enumerate()
            .find(|(_, c)| c.name == self.saved.camera)
            .map(|(i, c)| (i, c.clone()))
            .ok_or_else(|| DriverError::Offline("Frigate no longer has this camera".into()))
    }
}

#[async_trait]
impl CameraDriver for FrigateCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let (index, cam) = self.camera().await?;
        let config = self.frigate.server.config().await?;
        let Some(main) = cam.main.clone() else {
            return Ok(None);
        };
        let main_info = match describe(&self.frigate.server, &config, &main, StreamId::Main).await {
            Ok(i) => i,
            Err(e) => {
                debug!(camera = %cam.name, "restream not described ({e})");
                return Ok(None);
            }
        };
        let sub_info = match cam.sub.as_deref() {
            Some(s) if s != main => describe(&self.frigate.server, &config, s, StreamId::Sub)
                .await
                .unwrap_or_else(|_| StreamInfo {
                    id: StreamId::Sub,
                    ..main_info.clone()
                }),
            _ => StreamInfo {
                id: StreamId::Sub,
                ..main_info.clone()
            },
        };
        Ok(Some(driver_info(&cam, index, vec![main_info, sub_info], &self.saved)))
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(self.frigate.server.snapshot(&self.saved.camera).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ through Frigate".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a siren through Frigate".into()))
    }

    /// Frigate's WebSocket, filtered to this camera: tracked objects and
    /// sounds by id, and its motion on and off. Ends when the WebSocket
    /// does (the hub subscribes again).
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (_, cam) = self.camera().await?;
        if !cam.enabled {
            return Err(DriverError::Offline(format!("{} is turned off in Frigate", pretty(&cam.name))));
        }
        let rx = self.frigate.feed.subscribe(&self.frigate.server).await?;
        let timing = self.frigate.server.timing();
        struct State {
            rx: tokio::sync::broadcast::Receiver<Arc<Said>>,
            tracker: Tracker,
            shown: BTreeSet<Detection>,
            camera: String,
        }
        let state = State {
            rx,
            tracker: Tracker::new(timing.pulse, timing.event_ttl),
            shown: BTreeSet::new(),
            camera: cam.name.clone(),
        };
        let stream = futures::stream::unfold(state, |mut s| async move {
            loop {
                let wake = s.tracker.next_deadline();
                let got = tokio::select! {
                    r = s.rx.recv() => Some(r),
                    () = async {
                        match wake {
                            Some(w) => tokio::time::sleep_until(w).await,
                            None => std::future::pending().await,
                        }
                    } => None,
                };
                let now = Instant::now();
                match got {
                    Some(Ok(said)) => match &*said {
                        Said::Event { id, camera, label, ended } if *camera == s.camera => {
                            let kinds = kind_of(label);
                            if *ended {
                                s.tracker.end(id, kinds, now);
                            } else {
                                s.tracker.begin(id, kinds, now);
                            }
                        }
                        Said::Motion { camera, on } if *camera == s.camera => {
                            s.tracker.set("motion", [Detection::Motion], *on, now);
                        }
                        _ => continue,
                    },
                    Some(Err(RecvError::Lagged(_))) => continue,
                    Some(Err(RecvError::Closed)) => {
                        s.tracker.clear(now);
                        return None;
                    }
                    None => s.tracker.expire(now),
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
    fn names_and_what_a_camera_keeps() {
        assert_eq!(pretty("front_door"), "Front door");
        assert_eq!(pretty("yard"), "Yard");
        let saved = Saved {
            camera: "front_door".into(),
            tls: true,
            port: 8971,
            pin: None,
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved));
    }
}
