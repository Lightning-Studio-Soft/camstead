//! `GoproFactory` and `GoproCamera`: the hub's driver for GoPro cameras
//! (brand `gopro`, ADR 0091): HERO9 to HERO13 and their kin, plugged into
//! the hub by USB (the camera at `172.2X.1YZ.51`), or the hub on the
//! camera's own Wi-Fi (`10.5.5.9`).
//!
//! Adding: the camera's address, no login (the camera takes none over USB
//! or its own Wi-Fi). Its webcam status answers first (the check that a
//! GoPro is there), then its webcam is started once to look at the first
//! picture; where the model has no webcam that way (HERO9 to HERO11 over
//! Wi-Fi), its preview stream instead.
//!
//! Live video is a frame source, opened only while someone watches or
//! records (a camera streaming runs warm and drains). One stream: main and
//! sub are the same. No sound (GoPro sends none in these streams), no
//! pictures, no events: the camera's status is checked every 15 s so the
//! hub knows it's there.
//!
//! What a camera keeps (`extra`): its HTTP port and which stream it plays.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_bridge::endpoint::Typed;
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing as SessionTiming};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, Unit, VideoCodec};
use camstead_core::api::{Capabilities, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, Discovered, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tracing::info;

use crate::api::{self, Camera, Error};
use crate::stream::{self, GoproStream, Mode};

pub const BRAND: &str = "gopro";

#[derive(Debug, Clone)]
pub struct Options {
    /// The camera's HTTP port (8080; QA's fakes elsewhere).
    pub http_port: u16,
    /// The UDP port the hub asks the stream on (8554; `CAMSTEAD_GOPRO_UDP_PORT`).
    pub udp_port: u16,
    pub request: Duration,
    /// How often the camera's status is read while nobody watches.
    pub presence: Duration,
    /// How the one stream is shared and how long it outlives its last viewer.
    pub session: SessionTiming,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            http_port: api::PORT,
            udp_port: stream::default_port(),
            request: Duration::from_secs(5),
            presence: Duration::from_secs(15),
            session: SessionTiming::default(),
        }
    }
}

impl Options {
    /// The defaults with `CAMSTEAD_GOPRO_UDP_PORT` (QA hubs, whose fakes'
    /// streams must not meet another's).
    pub fn from_env() -> Self {
        let mut o = Self::default();
        if let Some(p) = std::env::var("CAMSTEAD_GOPRO_UDP_PORT").ok().and_then(|p| p.parse().ok()) {
            o.udp_port = p;
        }
        o
    }
}

pub struct GoproFactory {
    opts: Options,
}

impl Default for GoproFactory {
    fn default() -> Self {
        Self::new(Options::from_env())
    }
}

impl GoproFactory {
    pub fn new(opts: Options) -> Self {
        Self { opts }
    }
}

/// The camera's address, resolved (the stream is taken only from it).
async fn resolve(host: &str, port: u16) -> Result<IpAddr, DriverError> {
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        return Ok(ip);
    }
    tokio::net::lookup_host((host, port))
        .await
        .ok()
        .and_then(|mut a| a.next())
        .map(|a| a.ip())
        .ok_or_else(|| DriverError::Offline(format!("{host} isn't known on the home network")))
}

fn offline(e: Error) -> DriverError {
    match e {
        Error::Unsupported => DriverError::Unsupported("the GoPro doesn't stream this way".into()),
        Error::NotGopro(m) => DriverError::Unsupported(format!("this isn't a GoPro ({m})")),
        Error::Failed(m) => DriverError::Offline(m),
    }
}

/// The first picture's codec and size.
async fn look(s: &mut GoproStream) -> Result<(VideoCodec, (u32, u32)), Error> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        match tokio::time::timeout_at(deadline, s.next_unit()).await {
            Err(_) => return Err(Error::Failed("no picture came".into())),
            Ok(Err(e)) => return Err(e),
            Ok(Ok(Unit::Video {
                codec,
                data,
                keyframe: true,
                ..
            })) => {
                let tracks = camstead_cloudkeys::Tracks {
                    video: codec,
                    parameter_sets: camstead_cloudkeys::feed::parameter_sets(codec, &data),
                    audio: None,
                };
                let (w, h, _) = tracks.picture();
                return Ok((codec, (w, h)));
            }
            Ok(Ok(_)) => {}
        }
    }
}

#[async_trait]
impl DriverFactory for GoproFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    /// A GoPro on USB: the hub's own address on the camera's USB network
    /// names it (`172.2X.1YZ.51`); its webcam status answers.
    async fn discover(&self, lan: &[IpAddr]) -> Vec<Discovered> {
        let mut out = Vec::new();
        for ip in lan.iter().filter_map(|ip| api::usb_camera_of(*ip)) {
            let Ok(cam) = Camera::new(&ip.to_string(), self.opts.http_port, Duration::from_secs(2)) else {
                continue;
            };
            if cam.status().await.is_ok() {
                let info = cam.info().await;
                out.push(Discovered {
                    host: ip.to_string(),
                    name: Some(info.model.clone().unwrap_or_else(|| "GoPro".into())),
                    model: info.model,
                    id: None,
                    paired: None,
                });
            }
        }
        out
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let port = typed.port.unwrap_or(self.opts.http_port);
        let from = resolve(&typed.host, port).await?;
        let cam = Camera::new(&typed.host, port, self.opts.request).map_err(offline)?;
        let status = cam.status().await.map_err(offline)?;
        let about = cam.info().await;
        let version = cam.version().await;
        // The webcam first; the preview where the model has none this way.
        let mut found = None;
        let mut last = None;
        for mode in [Mode::Webcam, Mode::Preview] {
            match stream::open(&cam, from, mode, self.opts.udp_port).await {
                Ok(mut s) => match look(&mut s).await {
                    Ok(seen) => {
                        found = Some((mode, seen));
                        break;
                    }
                    Err(e) => last = Some(e),
                },
                Err(e) => last = Some(e),
            }
        }
        let Some((mode, (codec, size))) = found else {
            return Err(offline(last.unwrap_or(Error::Unsupported)));
        };
        let saved = json!({ "port": port, "mode": mode.as_str() });
        info!(camera = %typed.host, model = ?about.model, mode = mode.as_str(), webcam = status.status, ?version, "GoPro connected");
        let streams = [StreamId::Main, StreamId::Sub]
            .into_iter()
            .map(|id| StreamInfo {
                id,
                codec: codec.as_str().into(),
                width: size.0,
                height: size.1,
                fps: 0,
                bitrate_kbps: 0,
            })
            .collect();
        let info = DriverInfo {
            name: about.model.clone().unwrap_or_else(|| "GoPro".into()),
            model: about.model.clone().or_else(|| Some("GoPro".into())),
            firmware: about.firmware.clone(),
            serial: about.serial.clone(),
            capabilities: Capabilities::default(),
            streams,
            channel: None,
            extra: saved.clone(),
            factory_login: false,
        };
        Ok((Arc::new(GoproCamera::new(&req.host, from, &saved, &self.opts)?), info))
    }

    fn restore(&self, host: &str, _username: &str, _password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        // The address the camera was added at; a name resolves when it streams.
        let from = typed
            .host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .unwrap_or(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
        Ok(Arc::new(GoproCamera::new(host, from, extra, &self.opts)?))
    }
}

/// How a camera's one stream starts.
#[derive(Clone)]
struct Starter {
    host: String,
    port: u16,
    from: IpAddr,
    mode: Mode,
    opts: Options,
}

impl Starter {
    async fn start(&self) -> Result<GoproStream, FeedError> {
        let from = if self.from.is_unspecified() {
            resolve(&self.host, self.port).await.map_err(|e| FeedError::Camera(e.to_string()))?
        } else {
            self.from
        };
        let cam = Camera::new(&self.host, self.port, self.opts.request)?;
        Ok(stream::open(&cam, from, self.mode, self.opts.udp_port).await?)
    }
}

/// The camera's one stream as a shared session: main and sub hold the same
/// webcam (a second start would stop the first, on the one UDP port), which
/// stops a while after the last viewer. Both can be open at once, so the
/// camera isn't `single_stream`.
#[async_trait]
impl MakerStream for GoproStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.next_unit().await.map_err(FeedError::from)
    }

    /// Dropping the stream stops the webcam.
    async fn end(self: Box<Self>) {}
}

/// A stream of no events that lasts while the camera answers its status:
/// it ends after two misses in a row.
fn presence(camera: Camera, every: Duration) -> BoxStream<'static, DriverEvent> {
    use futures::StreamExt as _;
    Box::pin(
        futures::stream::once(async move {
            let mut missed = 0u32;
            while missed < 2 {
                tokio::time::sleep(every).await;
                if camera.status().await.is_ok() {
                    missed = 0;
                } else {
                    missed += 1;
                }
            }
        })
        .filter_map(|()| async { None::<DriverEvent> }),
    )
}

pub struct GoproCamera {
    host: String,
    frames: Arc<FeedFrames>,
    camera: Camera,
    presence: Duration,
}

impl GoproCamera {
    fn new(host: &str, from: IpAddr, extra: &Value, opts: &Options) -> Result<Self, DriverError> {
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let port = typed
            .port
            .or_else(|| extra["port"].as_u64().and_then(|p| u16::try_from(p).ok()))
            .unwrap_or(opts.http_port);
        let starter = Starter {
            host: typed.host.clone(),
            port,
            from,
            mode: Mode::parse(extra["mode"].as_str()),
            opts: opts.clone(),
        };
        let session = SharedSession::new(host.trim(), "the GoPro", opts.session, move || {
            let s = starter.clone();
            Box::pin(async move { Ok(Box::new(s.start().await?) as Box<dyn MakerStream>) })
        });
        // On the hub's own link: nothing to agree to.
        session.set_allowed(true);
        Ok(Self {
            host: host.trim().to_string(),
            frames: FeedFrames::new(BRAND, Arc::new(session) as Arc<dyn FeedOpener>),
            camera: Camera::new(&typed.host, port, opts.request).map_err(offline)?,
            presence: opts.presence,
        })
    }
}

#[async_trait]
impl CameraDriver for GoproCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    /// Streaming keeps the camera warm and drains it: only while someone
    /// watches or records.
    fn on_demand(&self) -> bool {
        true
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Unsupported("a GoPro's picture comes from its stream".into()))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ on a GoPro".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a GoPro's siren".into()))
    }

    /// No events: the camera's status, read every `presence`, keeps the
    /// stream open while the camera answers (the hub shows it online), and
    /// ends it after two misses.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        self.camera.status().await.map_err(offline)?;
        Ok(presence(self.camera.clone(), self.presence))
    }

    async fn close(&self) {}
}
