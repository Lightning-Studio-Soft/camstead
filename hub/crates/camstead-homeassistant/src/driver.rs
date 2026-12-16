//! `HaFactory` and `HaCamera`: the hub's driver for Home Assistant's
//! cameras (brand `homeassistant`, ADR 0075).
//!
//! Adding: Home Assistant's address (local, or the owner's Nabu Casa or
//! other remote address) and a long-lived access token (the camera's
//! "password"; the user name isn't used). The address is checked without
//! the token first (its WebSocket's `auth_required`), then the token is
//! sent once, as the WebSocket's login; Home Assistant's cameras are its
//! channels (`choose_channel`, sorted by entity id). A camera plays over
//! Home Assistant's WebRTC, so it needs Home Assistant's go2rtc (in
//! `default_config` since 2024.11) or a WebRTC camera of its own.
//!
//! What a camera keeps (`extra`): its entity id, the scheme and port, and
//! the certificate pin. Never the token (it's the camera's password,
//! sealed in Phone only) and never a camera's `access_token` attribute.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use camstead_bridge::endpoint::{Ports, Typed, candidates, pick};
use camstead_bridge::{Endpoint, Guard, Pin, Scheme, Shared, Tracker, Trust};
use camstead_cloudkeys::FeedFrames;
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::StreamExt;
use futures::stream::BoxStream;
use rustls::pki_types::CertificateDer;
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::client::{Config, Error, Server, Timing, hello};
use crate::entities::{self, Camera, Listing};
use crate::events::Reader;
use crate::live::{HaFeeds, LiveVideo};
use crate::webrtc::{self, CallConfig};

pub const BRAND: &str = "homeassistant";

/// Home Assistant's port (8123, HTTP or HTTPS), and 443 for a remote
/// address (Nabu Casa, a reverse proxy).
pub const PORTS: Ports = Ports {
    http: 8123,
    https: 8123,
    untyped: &[(Scheme::Https, 8123), (Scheme::Http, 8123), (Scheme::Https, 443)],
};

/// How the factory works; tests change it.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub timing: Timing,
    pub call: CallConfig,
    /// More roots than the web's (a fake's own authority).
    pub roots: Vec<CertificateDer<'static>>,
}

pub struct HaFactory {
    servers: Shared<Server>,
    guard: Arc<Guard>,
    opts: Options,
}

impl Default for HaFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    entity: String,
    tls: bool,
    port: u16,
    pin: Option<String>,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({ "entity": self.entity, "tls": self.tls, "port": self.port, "pin": self.pin })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            entity: v["entity"].as_str().filter(|s| s.starts_with("camera."))?.to_string(),
            tls: v["tls"].as_bool().unwrap_or(false),
            port: v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(8123),
            pin: v["pin"].as_str().map(str::to_string),
        })
    }
}

impl HaFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            servers: Shared::default(),
            guard: Arc::new(Guard::new(opts.timing.hold)),
            opts,
        }
    }

    /// Servers some camera still holds (tests).
    pub fn live_servers(&self) -> usize {
        self.servers.live()
    }

    /// Tokens held after a refusal (tests).
    pub fn held(&self) -> usize {
        self.guard.held()
    }

    fn trust(&self, pin: Pin) -> Trust {
        Trust::with_roots(pin, &self.opts.roots)
    }

    fn server(&self, ep: &Endpoint, token: &str, pin: Pin) -> Result<Arc<Server>, Error> {
        let key = camstead_bridge::login_key(&format!("{}://{}", ep.scheme.as_str(), ep.keep()), "", token);
        if let Some(s) = self.servers.get(&key) {
            return Ok(s);
        }
        let server = Server::new(ep.clone(), token, self.trust(pin), Arc::clone(&self.guard), self.opts.timing)?;
        Ok(self.servers.get_or_insert_with(&key, || server))
    }
}

fn channel_of(v: &Value) -> Result<Option<u8>, DriverError> {
    match v {
        Value::Null => Ok(None),
        v => v
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into())),
    }
}

fn capabilities(listing: &Listing, cam: &Camera) -> Capabilities {
    Capabilities {
        snapshot: true,
        audio: cam.webrtc,
        detections: listing.detections(&cam.entity_id),
        ..Capabilities::default()
    }
}

fn listing_channels(config: &Config, listing: &Listing) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Hub,
        name: config
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Home Assistant".into()),
        model: Some(match &config.version {
            Some(v) if !v.is_empty() => format!("Home Assistant {v}"),
            _ => "Home Assistant".into(),
        }),
        channels: listing
            .cameras
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.name.clone(),
                online: c.available && c.webrtc,
                model: c.model.clone(),
                added: false,
                capabilities: capabilities(listing, c),
            })
            .collect(),
    }
}

/// Main and sub are the same stream (Home Assistant sends one); its size
/// comes with its first picture.
fn streams() -> Vec<StreamInfo> {
    [StreamId::Main, StreamId::Sub]
        .into_iter()
        .map(|id| StreamInfo {
            id,
            codec: "h264".into(),
            width: 0,
            height: 0,
            fps: 0,
            bitrate_kbps: 0,
        })
        .collect()
}

fn driver_info(listing: &Listing, index: usize, cam: &Camera, saved: &Saved) -> DriverInfo {
    DriverInfo {
        name: cam.name.clone(),
        model: cam.model.clone(),
        firmware: None,
        serial: None,
        capabilities: capabilities(listing, cam),
        streams: streams(),
        channel: Some(u8::try_from(index).unwrap_or(u8::MAX)),
        extra: saved.to_json(),
        factory_login: false,
    }
}

fn not_playable(cam: &Camera) -> Option<DriverError> {
    if !cam.available {
        return Some(DriverError::Offline(format!("Home Assistant says {} is unavailable", cam.name)));
    }
    if !cam.stream {
        return Some(DriverError::Unsupported(format!(
            "{} has no video stream in Home Assistant",
            cam.name
        )));
    }
    if !cam.webrtc {
        return Some(DriverError::Unsupported(format!(
            "Home Assistant has no WebRTC for {}: turn on its go2rtc integration",
            cam.name
        )));
    }
    None
}

#[async_trait]
impl DriverFactory for HaFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let token = req.password.trim();
        if token.is_empty() {
            return Err(DriverError::InvalidSetting("paste a long-lived access token".into()));
        }
        let chosen = channel_of(&req.options["channel"])?;
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let tries = candidates(&typed, &PORTS).map_err(DriverError::InvalidSetting)?;
        // Where Home Assistant answers, without the token.
        let ep = pick(tries, |ep| {
            let trust = self.trust(Pin::Unknown);
            async move { hello(&ep, &trust).await.map(|_| ()).map_err(|e| e.to_string()) }
        })
        .await
        .map_err(|why| DriverError::Offline(format!("no Home Assistant answers at {} ({why})", typed.host)))?;
        let server = self.server(&ep, token, Pin::Unknown)?;
        // The token's one try (the WebSocket's login).
        let config = server.config().await?;
        let conn = server.conn().await?;
        let listing = entities::read(&conn).await?;
        if listing.cameras.is_empty() {
            return Err(DriverError::Unsupported("this Home Assistant has no cameras".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing_channels(&config, &listing))));
        };
        let cam = listing
            .cameras
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("this Home Assistant has no camera {}", u32::from(index) + 1)))?;
        if let Some(e) = not_playable(&cam) {
            return Err(e);
        }
        let saved = Saved {
            entity: cam.entity_id.clone(),
            tls: ep.tls(),
            port: ep.port,
            pin: server.trust().pin().to_kept(),
        };
        info!(
            server = %ep.base(),
            version = ?config.version,
            camera = %cam.entity_id,
            sensors = listing.sensors_of(&cam.entity_id).len(),
            channel = index,
            "Home Assistant camera connected"
        );
        let info = driver_info(&listing, usize::from(index), &cam, &saved);
        Ok((Arc::new(HaCamera::new(server, saved, &self.opts)), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Home Assistant details missing".into()))?;
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let scheme = if saved.tls { Scheme::Https } else { Scheme::Http };
        let ep = Endpoint::new(scheme, &typed.host, typed.port.unwrap_or(saved.port));
        let server = self
            .server(&ep, password.trim(), Pin::from_kept(saved.pin.as_deref()))
            .map_err(DriverError::from)?;
        Ok(Arc::new(HaCamera::new(server, saved, &self.opts)))
    }
}

/// One camera of a Home Assistant.
pub struct HaCamera {
    host: String,
    server: Arc<Server>,
    saved: Saved,
    live: LiveVideo,
    frames: Arc<FeedFrames>,
}

impl HaCamera {
    fn new(server: Arc<Server>, saved: Saved, opts: &Options) -> Self {
        let timing = server.timing();
        let call = opts.call.clone();
        let (s, entity) = (Arc::clone(&server), saved.entity.clone());
        let live = LiveVideo::new(saved.entity.clone(), timing.linger, timing.first_frame, move || {
            let (s, entity, call) = (Arc::clone(&s), entity.clone(), call.clone());
            Box::pin(async move { webrtc::start(s, entity, &call).await })
        });
        let frames = FeedFrames::new(BRAND, Arc::new(HaFeeds(live.clone())));
        Self {
            host: server.endpoint().keep(),
            server,
            saved,
            live,
            frames,
        }
    }

    /// The camera's live stream (tests).
    pub fn live(&self) -> &LiveVideo {
        &self.live
    }

    async fn listing(&self) -> Result<(Listing, usize, Camera), DriverError> {
        let conn = self.server.conn().await?;
        let listing = entities::read(&conn).await?;
        let (index, cam) = listing
            .camera(&self.saved.entity)
            .map(|(i, c)| (i, c.clone()))
            .ok_or_else(|| DriverError::Offline("Home Assistant no longer has this camera".into()))?;
        Ok((listing, index, cam))
    }
}

#[async_trait]
impl CameraDriver for HaCamera {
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
        let (listing, index, cam) = self.listing().await?;
        Ok(Some(driver_info(&listing, index, &cam, &self.saved)))
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        let (jpeg, content_type) = self
            .server
            .get(&format!("/api/camera_proxy/{}", self.saved.entity))
            .await
            .map_err(|e| match e {
                Error::NotFound(_) => DriverError::Offline("Home Assistant no longer has this camera".into()),
                Error::Status(503) => DriverError::Offline("the camera is off in Home Assistant".into()),
                e => e.into(),
            })?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(DriverError::Other(format!(
                "Home Assistant's picture isn't a JPEG ({content_type})"
            )));
        }
        Ok(jpeg)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ through Home Assistant".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a siren through Home Assistant".into()))
    }

    /// The camera's sensors, watched over the WebSocket (read again on every
    /// subscription). The stream ends when the camera goes unavailable or
    /// leaves Home Assistant, or the WebSocket closes: the hub subscribes
    /// again.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (listing, _, cam) = self.listing().await?;
        if !cam.available {
            return Err(DriverError::Offline(format!("Home Assistant says {} is unavailable", cam.name)));
        }
        let reader = Reader::new(&cam.entity_id, listing.sensors_of(&cam.entity_id));
        let conn = self.server.conn().await?;
        let sub = conn.subscribe(reader.command()).await?;
        let timing = self.server.timing();
        debug!(camera = %cam.entity_id, sensors = listing.sensors_of(&cam.entity_id).len(), "Home Assistant: watching its sensors");
        struct State {
            sub: crate::ws::Subscription,
            reader: Reader,
            tracker: Tracker,
            shown: BTreeSet<Detection>,
            entity: String,
        }
        let state = State {
            sub,
            reader,
            tracker: Tracker::new(timing.pulse, timing.event_ttl),
            shown: BTreeSet::new(),
            entity: cam.entity_id.clone(),
        };
        let stream = futures::stream::unfold(state, |mut s| async move {
            loop {
                let wake = s.tracker.next_deadline();
                let got = tokio::select! {
                    ev = s.sub.next() => Some(ev),
                    () = async {
                        match wake {
                            Some(w) => tokio::time::sleep_until(w).await,
                            None => std::future::pending().await,
                        }
                    } => None,
                };
                let now = Instant::now();
                match got {
                    Some(Some(ev)) => {
                        for change in s.reader.read(&ev) {
                            if !s.reader.track(&change, &mut s.tracker, now) {
                                info!(camera = %s.entity, "Home Assistant: the camera went unavailable");
                                return None;
                            }
                        }
                    }
                    Some(None) => {
                        debug!(camera = %s.entity, "Home Assistant: the WebSocket closed");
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
    fn what_a_camera_keeps_comes_back_and_never_the_token() {
        let saved = Saved {
            entity: "camera.front_door".into(),
            tls: true,
            port: 443,
            pin: Some("web".into()),
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved.clone()));
        assert_eq!(Saved::from_json(&json!({ "entity": "light.x" })), None);
        let old = Saved::from_json(&json!({ "entity": "camera.x" })).unwrap();
        assert_eq!((old.tls, old.port, old.pin), (false, 8123, None));
        assert!(!saved.to_json().to_string().contains("token"));
    }
}
