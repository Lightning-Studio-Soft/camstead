//! `KasaFactory` and `KasaCamera`: the hub's driver for TP-Link Kasa
//! cameras (brand `kasa`, ADR 0079): KC100 to KC420WS, EC60 and EC70, the
//! KD110 doorbell.
//!
//! Adding: the camera's address and the TP-Link account's email and
//! password (the camera checks them itself on the home network, as
//! Tapo's do: ADR 0059). `get_sysinfo` on 9999 names the model (best
//! effort), then the stream on 19443 is opened once: the login's one try
//! (`401` holds it 30 minutes), its first keyframe for the picture's size
//! and its sound. The camera keeps one stream at a time, so the hub keeps
//! one (main and sub are the same).
//!
//! What a camera keeps (`extra`): the stream's port and its certificate's
//! pin. The email and password are the camera's user and password.
//! Kasa cameras have no local events or pictures.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_bridge::endpoint::Typed;
use camstead_bridge::{Guard, Pin, Trust, login_key};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, Unit, UnitSource};
use camstead_core::api::{Capabilities, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tracing::info;

use crate::stream::{self, StreamError};
use crate::xor;

pub const BRAND: &str = "kasa";

/// Where a Kasa camera listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    pub stream: u16,
    pub info: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Self { stream: 19443, info: 9999 }
    }
}

impl Ports {
    /// `stream=…,info=…` (`CAMSTEAD_KASA_PORTS`, for QA's fake cameras).
    pub fn parse(spec: &str) -> Self {
        let mut p = Self::default();
        for part in spec.split(',') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let Ok(v) = v.trim().parse() else { continue };
            match k.trim() {
                "stream" => p.stream = v,
                "info" => p.info = v,
                _ => {}
            }
        }
        p
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub ports: Ports,
    pub request: Duration,
    pub hold: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ports: Ports::default(),
            request: Duration::from_secs(10),
            hold: camstead_bridge::guard::HOLD,
        }
    }
}

pub struct KasaFactory {
    guard: Arc<Guard>,
    opts: Options,
}

impl Default for KasaFactory {
    fn default() -> Self {
        let ports = std::env::var("CAMSTEAD_KASA_PORTS").map(|s| Ports::parse(&s)).unwrap_or_default();
        Self::new(Options {
            ports,
            ..Options::default()
        })
    }
}

impl KasaFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            guard: Arc::new(Guard::new(opts.hold)),
            opts,
        }
    }

    pub fn held(&self) -> usize {
        self.guard.held()
    }
}

/// The stream's first keyframe (its size) and whether sound came with it.
async fn look(s: &mut stream::KasaStream) -> Result<((u32, u32), bool), StreamError> {
    let mut size = None;
    let mut sound = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, s.next_unit()).await {
            Err(_) => break,
            Ok(Err(e)) => return Err(e),
            Ok(Ok(Unit::Video { data, keyframe: true, .. })) if size.is_none() => {
                let sets = camstead_cloudkeys::feed::parameter_sets(camstead_cloudkeys::VideoCodec::H264, &data);
                size = Some(sets.first().and_then(|sps| camstead_media::sps::dimensions(sps)).unwrap_or((0, 0)));
            }
            Ok(Ok(Unit::Audio { .. })) => sound = true,
            Ok(Ok(_)) => {}
        }
        if size.is_some() && sound {
            break;
        }
    }
    let size = size.ok_or_else(|| StreamError::Failed("no picture came".into()))?;
    Ok((size, sound))
}

#[async_trait]
impl DriverFactory for KasaFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let user = req.username.trim();
        if user.is_empty() || req.password.is_empty() {
            return Err(DriverError::InvalidSetting("type the TP-Link account's email and password".into()));
        }
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let host = typed.host.clone();
        let port = typed.port.unwrap_or(self.opts.ports.stream);
        let key = login_key(&format!("{host}:{port}"), user, &req.password);
        self.guard.check(&key).map_err(|_| DriverError::AuthFailed)?;
        let sys = xor::sysinfo(&host, self.opts.ports.info, Duration::from_secs(2))
            .await
            .unwrap_or_default();
        let trust = Trust::first_use();
        // The login's one try.
        let mut s = match stream::open(&host, port, user, &req.password, &trust, self.opts.request).await {
            Ok(s) => s,
            Err(StreamError::Refused) => {
                info!(camera = %host, "the Kasa camera refused the TP-Link login; not sending it again for 30 minutes");
                self.guard.refuse(&key);
                return Err(DriverError::AuthFailed);
            }
            Err(StreamError::Tls(m)) => {
                return Err(DriverError::Unsupported(format!(
                    "this Kasa camera's TLS isn't one Camstead speaks ({m}): older models offer only RSA key exchange"
                )));
            }
            Err(StreamError::Busy) => {
                return Err(DriverError::Offline(
                    "the camera is busy: close its live view in the Kasa app".into(),
                ));
            }
            Err(StreamError::Failed(m)) => return Err(DriverError::Offline(m)),
        };
        self.guard.accepted(&key);
        let (size, sound) = look(&mut s).await.map_err(|e| DriverError::Offline(e.to_string()))?;
        drop(s);
        let saved = json!({ "port": port, "pin": trust.pin().to_kept() });
        info!(camera = %host, model = ?sys.model, width = size.0, height = size.1, sound, "Kasa camera connected");
        let info = DriverInfo {
            name: sys.alias.clone().unwrap_or_else(|| "Kasa camera".into()),
            model: sys.model.clone().or_else(|| Some("Kasa camera".into())),
            firmware: sys.firmware.clone(),
            serial: sys.mac.clone(),
            capabilities: Capabilities {
                audio: sound,
                ..Capabilities::default()
            },
            streams: [StreamId::Main, StreamId::Sub]
                .into_iter()
                .map(|id| StreamInfo {
                    id,
                    codec: "h264".into(),
                    width: size.0,
                    height: size.1,
                    fps: 0,
                    bitrate_kbps: 0,
                })
                .collect(),
            channel: None,
            extra: saved.clone(),
            factory_login: false,
        };
        Ok((
            Arc::new(KasaCamera::new(&host, user, &req.password, &saved, self.opts.request)),
            info,
        ))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let host = Typed::parse(host).map_err(DriverError::InvalidSetting)?.host;
        Ok(Arc::new(KasaCamera::new(
            &host,
            username.trim(),
            password,
            extra,
            self.opts.request,
        )))
    }
}

/// A camera's stream, opened with the login it was added with.
struct KasaFeeds {
    host: String,
    port: u16,
    user: String,
    password: String,
    trust: Trust,
    wait: Duration,
}

#[async_trait]
impl FeedOpener for KasaFeeds {
    /// The camera keeps its one stream a moment after the last one closed
    /// (until its next write fails): a busy answer is asked again twice.
    async fn open(&self, _stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let mut tries = 0;
        loop {
            match stream::open(&self.host, self.port, &self.user, &self.password, &self.trust, self.wait).await {
                Ok(s) => return Ok(Box::new(s)),
                Err(StreamError::Busy) if tries < 2 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(700)).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

pub struct KasaCamera {
    host: String,
    frames: Arc<FeedFrames>,
}

impl KasaCamera {
    fn new(host: &str, user: &str, password: &str, extra: &Value, wait: Duration) -> Self {
        let port = extra["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(19443);
        let feeds = KasaFeeds {
            host: host.to_string(),
            port,
            user: user.to_string(),
            password: password.to_string(),
            trust: Trust::kept(Pin::from_kept(extra["pin"].as_str())),
            wait,
        };
        Self {
            host: host.to_string(),
            frames: FeedFrames::new(BRAND, Arc::new(feeds)),
        }
    }
}

#[async_trait]
impl CameraDriver for KasaCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    /// One stream at a time: main and sub are the same.
    fn single_stream(&self, _model: Option<&str>) -> bool {
        true
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Unsupported("a Kasa camera has no local picture".into()))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ on a Kasa camera".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a Kasa camera's siren".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        Err(DriverError::Unsupported("a Kasa camera's events go to TP-Link's cloud only".into()))
    }

    async fn close(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_from_the_environment() {
        assert_eq!(
            Ports::parse("stream=19790,info=19791"),
            Ports {
                stream: 19790,
                info: 19791
            }
        );
        assert_eq!(Ports::parse("junk"), Ports::default());
    }
}
