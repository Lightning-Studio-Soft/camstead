//! `CrealityFactory` and `CrealityCamera`: the hub's driver for Creality
//! 3D printers' cameras (brand `creality`, ADR 0093): the K2, K2 Plus and
//! K2 Pro, whose camera service is WebRTC on port 8000.
//!
//! Adding: the printer's address, no login (the service takes none). Its
//! page answers first (the check), then one WebRTC session is opened to
//! look at the first picture. Live video is one session per printer,
//! shared by every viewer and recording and ended a little after the
//! last (`camstead_cloudkeys::session`), as the camera's frame source;
//! main and sub are the same. No sound, pictures or events: the page,
//! read every 15 s, keeps the printer online.
//!
//! What a camera keeps (`extra`): its port.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_bridge::endpoint::Typed;
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing};
use camstead_cloudkeys::{FeedFrames, FeedOpener, Unit};
use camstead_core::api::{Capabilities, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tracing::info;

use crate::api::{self, Error};
use crate::live;

pub const BRAND: &str = "creality";

#[derive(Debug, Clone)]
pub struct Options {
    pub port: u16,
    pub request: Duration,
    pub presence: Duration,
    pub session: Timing,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            port: api::PORT,
            request: Duration::from_secs(8),
            presence: Duration::from_secs(15),
            session: Timing::default(),
        }
    }
}

#[derive(Default)]
pub struct CrealityFactory {
    opts: Options,
}

impl CrealityFactory {
    pub fn new(opts: Options) -> Self {
        Self { opts }
    }
}

fn offline(e: Error) -> DriverError {
    match e {
        Error::NotCreality(m) => DriverError::Unsupported(format!("this isn't a Creality K2's camera ({m})")),
        Error::Failed(m) => DriverError::Offline(m),
    }
}

/// The printer's session, shared by its streams.
fn session(base: &str, label: &str, opts: &Options) -> SharedSession {
    let (base, who, first, request) = (base.to_string(), label.to_string(), opts.session.first_frame, opts.request);
    let s = SharedSession::new(label, "the printer", opts.session, move || {
        let (base, who) = (base.clone(), who.clone());
        Box::pin(async move {
            let s = live::start(&base, &who, first, request).await?;
            Ok(Box::new(s) as Box<dyn MakerStream>)
        })
    });
    // Video on the home network: nothing to agree to.
    s.set_allowed(true);
    s
}

/// The first picture's size, from a session.
async fn look(s: &SharedSession) -> Result<(u32, u32), DriverError> {
    let mut feed = s.open(StreamId::Main).await.map_err(|e| e.into_driver("Creality"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        match tokio::time::timeout_at(deadline, feed.next()).await {
            Err(_) => return Err(DriverError::Offline("the printer's camera sent no picture".into())),
            Ok(Err(e)) => return Err(e.into_driver("Creality")),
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
                return Ok((w, h));
            }
            Ok(Ok(_)) => {}
        }
    }
}

#[async_trait]
impl DriverFactory for CrealityFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let port = typed.port.unwrap_or(self.opts.port);
        let base = api::base(&typed.host, port);
        api::hello(&base, self.opts.request).await.map_err(offline)?;
        let s = session(&base, &typed.host, &self.opts);
        let size = look(&s).await?;
        let saved = json!({ "port": port });
        info!(printer = %typed.host, width = size.0, height = size.1, "Creality printer's camera connected");
        let streams = [StreamId::Main, StreamId::Sub]
            .into_iter()
            .map(|id| StreamInfo {
                id,
                codec: "h264".into(),
                width: size.0,
                height: size.1,
                fps: 0,
                bitrate_kbps: 0,
            })
            .collect();
        let info = DriverInfo {
            name: "Printer".into(),
            model: Some("Creality K2".into()),
            firmware: None,
            serial: None,
            capabilities: Capabilities::default(),
            streams,
            channel: None,
            extra: saved.clone(),
            factory_login: false,
        };
        Ok((Arc::new(CrealityCamera::with_session(&req.host, &base, s, &self.opts)), info))
    }

    fn restore(&self, host: &str, _username: &str, _password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let port = typed
            .port
            .or_else(|| extra["port"].as_u64().and_then(|p| u16::try_from(p).ok()))
            .unwrap_or(self.opts.port);
        let base = api::base(&typed.host, port);
        let s = session(&base, &typed.host, &self.opts);
        Ok(Arc::new(CrealityCamera::with_session(host, &base, s, &self.opts)))
    }
}

pub struct CrealityCamera {
    host: String,
    base: String,
    frames: Arc<FeedFrames>,
    session: SharedSession,
    request: Duration,
    presence: Duration,
}

impl CrealityCamera {
    fn with_session(host: &str, base: &str, session: SharedSession, opts: &Options) -> Self {
        Self {
            host: host.trim().to_string(),
            base: base.to_string(),
            frames: FeedFrames::new(BRAND, Arc::new(session.clone())),
            session,
            request: opts.request,
            presence: opts.presence,
        }
    }

    /// Sessions started with the printer so far.
    pub fn sessions_started(&self) -> u64 {
        self.session.sessions_started()
    }
}

/// No events: the page, read every `every`, keeps the stream open while
/// the printer answers; two misses in a row end it.
fn presence(base: String, request: Duration, every: Duration) -> BoxStream<'static, DriverEvent> {
    use futures::StreamExt as _;
    Box::pin(
        futures::stream::once(async move {
            let mut missed = 0u32;
            while missed < 2 {
                tokio::time::sleep(every).await;
                if api::hello(&base, request).await.is_ok() {
                    missed = 0;
                } else {
                    missed += 1;
                }
            }
        })
        .filter_map(|()| async { None::<DriverEvent> }),
    )
}

#[async_trait]
impl CameraDriver for CrealityCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    fn single_stream(&self, _model: Option<&str>) -> bool {
        true
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Unsupported("a printer's picture comes from its stream".into()))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ on a printer's camera".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a printer's siren".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        api::hello(&self.base, self.request).await.map_err(offline)?;
        Ok(presence(self.base.clone(), self.request, self.presence))
    }

    async fn close(&self) {
        self.session.set_allowed(false);
    }
}
