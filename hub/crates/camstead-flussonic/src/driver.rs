//! `FlussonicFactory` and `FlussonicCamera`: the hub's driver for a
//! Flussonic Media Server's streams (brand `flussonic`, ADR 0092), a bridge
//! (ADR 0074).
//!
//! Adding: Flussonic's address (HTTPS on 443 first; plain HTTP on 80 or
//! 8080 only at home) and the API login its config names (`view_auth` is
//! enough). The stream list is asked without the login first (Flussonic
//! answers `401`: it's there), then with it once. Its streams are channels
//! (by name; a disabled one is listed offline and refused); the chosen
//! one's MSE-LD is opened once for its codec, size and sound.
//!
//! Live video: MSE-LD (fMP4 over a WebSocket) as the camera's frame
//! source; main and sub are one stream. Pictures: the stream's preview
//! (Flussonic's thumbnails must be on). Events: the stream's episodes
//! (motion, faces as people, vehicles), long-polled.
//!
//! What a camera keeps (`extra`): its stream's name, the scheme, port and
//! certificate pin. The login is the camera's user and password.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use camstead_bridge::endpoint::{Ports, Typed, candidates, pick};
use camstead_bridge::{Endpoint, Guard, Pin, Scheme, Shared, Tracker, Trust};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, Unit, UnitSource};
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::StreamExt;
use futures::stream::BoxStream;
use rustls::pki_types::CertificateDer;
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::api::{Error, Server, Stream, Timing, hello};
use crate::live;

pub const BRAND: &str = "flussonic";

/// Flussonic's ports: 443 (HTTPS), 80 and 8080 (HTTP, at home).
pub const PORTS: Ports = Ports {
    http: 80,
    https: 443,
    untyped: &[(Scheme::Https, 443), (Scheme::Http, 80), (Scheme::Http, 8080)],
};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub timing: Timing,
    pub roots: Vec<CertificateDer<'static>>,
}

pub struct FlussonicFactory {
    servers: Shared<Server>,
    guard: Arc<Guard>,
    opts: Options,
}

impl Default for FlussonicFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    stream: String,
    tls: bool,
    port: u16,
    pin: Option<String>,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({ "stream": self.stream, "tls": self.tls, "port": self.port, "pin": self.pin })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            stream: v["stream"].as_str().filter(|s| !s.is_empty())?.to_string(),
            tls: v["tls"].as_bool().unwrap_or(true),
            port: v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(443),
            pin: v["pin"].as_str().map(str::to_string),
        })
    }
}

impl FlussonicFactory {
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

    fn server(&self, ep: &Endpoint, user: &str, password: &str, pin: Pin) -> Result<Arc<Server>, Error> {
        let key = camstead_bridge::login_key(&format!("{}://{}", ep.scheme.as_str(), ep.keep()), user, password);
        if let Some(s) = self.servers.get(&key) {
            return Ok(s);
        }
        let server = Server::new(
            ep.clone(),
            user,
            password,
            self.trust(pin),
            Arc::clone(&self.guard),
            self.opts.timing,
        )?;
        Ok(self.servers.get_or_insert_with(&key, || server))
    }
}

fn capabilities(s: &Stream) -> Capabilities {
    Capabilities {
        snapshot: true,
        audio: s.audio.as_deref().is_some_and(|a| a == "aac"),
        detections: vec![Detection::Motion, Detection::Person, Detection::Vehicle],
        ..Capabilities::default()
    }
}

fn listing(streams: &[Stream]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Nvr,
        name: "Flussonic".into(),
        model: Some("Flussonic Media Server".into()),
        channels: streams
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, s)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: s.label(),
                online: s.alive && !s.disabled,
                model: None,
                added: false,
                capabilities: capabilities(s),
            })
            .collect(),
    }
}

/// What the stream plays: its MSE-LD opened once, its first picture.
async fn look(server: &Server, name: &str) -> Result<(StreamInfo, bool), DriverError> {
    let mut l = live::open(server, name).await.map_err(|e| e.into_driver("Flussonic"))?;
    let sound = l.init().audio().is_some();
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match tokio::time::timeout_at(deadline, l.next_unit()).await {
            Err(_) => return Err(DriverError::Offline(format!("Flussonic's {name} sent no picture"))),
            Ok(Err(e)) => return Err(e.into_driver("Flussonic")),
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
                let (width, height, fps) = tracks.picture();
                return Ok((
                    StreamInfo {
                        id: StreamId::Main,
                        codec: codec.as_str().into(),
                        width,
                        height,
                        fps,
                        bitrate_kbps: 0,
                    },
                    sound,
                ));
            }
            Ok(Ok(_)) => {}
        }
    }
}

fn driver_info(s: &Stream, index: usize, main: StreamInfo, sound: bool, saved: &Saved) -> DriverInfo {
    DriverInfo {
        name: s.label(),
        model: Some("Flussonic".into()),
        firmware: None,
        serial: None,
        capabilities: Capabilities {
            audio: sound,
            ..capabilities(s)
        },
        streams: vec![main.clone(), StreamInfo { id: StreamId::Sub, ..main }],
        channel: Some(u8::try_from(index).unwrap_or(u8::MAX)),
        extra: saved.to_json(),
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for FlussonicFactory {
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
        let user = req.username.trim();
        if user.is_empty() || req.password.is_empty() {
            return Err(DriverError::InvalidSetting(
                "type the login Flussonic's config names (view_auth or edit_auth)".into(),
            ));
        }
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let tries = candidates(&typed, &PORTS).map_err(DriverError::InvalidSetting)?;
        let timeout = self.opts.timing.request;
        let ep = pick(tries, |ep| {
            let trust = self.trust(Pin::Unknown);
            async move { hello(&ep, &trust, timeout).await }
        })
        .await
        .map_err(|why| DriverError::Offline(format!("no Flussonic answers at {} ({why})", typed.host)))?;
        let server = self.server(&ep, user, &req.password, Pin::Unknown)?;
        // The login's one try.
        let streams = server.streams().await?;
        if streams.is_empty() {
            return Err(DriverError::Unsupported("Flussonic has no streams".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&streams))));
        };
        let s = streams
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("Flussonic has no stream {}", u32::from(index) + 1)))?;
        if s.disabled {
            return Err(DriverError::Unsupported(format!("{} is turned off in Flussonic", s.label())));
        }
        let (main, sound) = look(&server, &s.name).await?;
        let saved = Saved {
            stream: s.name.clone(),
            tls: ep.tls(),
            port: ep.port,
            pin: server.trust().pin().to_kept(),
        };
        info!(flussonic = %ep.base(), stream = %s.name, codec = %main.codec, sound, "Flussonic stream connected");
        let info = driver_info(&s, usize::from(index), main, sound, &saved);
        Ok((Arc::new(FlussonicCamera::new(server, saved)), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Flussonic details missing".into()))?;
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let scheme = if saved.tls { Scheme::Https } else { Scheme::Http };
        let ep = Endpoint::new(scheme, &typed.host, typed.port.unwrap_or(saved.port));
        let server = self
            .server(&ep, username.trim(), password, Pin::from_kept(saved.pin.as_deref()))
            .map_err(DriverError::from)?;
        Ok(Arc::new(FlussonicCamera::new(server, saved)))
    }
}

struct FlussonicFeeds {
    server: Arc<Server>,
    stream: String,
}

#[async_trait]
impl FeedOpener for FlussonicFeeds {
    async fn open(&self, _stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        Ok(Box::new(live::open(&self.server, &self.stream).await?))
    }
}

/// One stream of a Flussonic.
pub struct FlussonicCamera {
    host: String,
    server: Arc<Server>,
    saved: Saved,
    frames: Arc<FeedFrames>,
}

impl FlussonicCamera {
    fn new(server: Arc<Server>, saved: Saved) -> Self {
        let frames = FeedFrames::new(
            BRAND,
            Arc::new(FlussonicFeeds {
                server: Arc::clone(&server),
                stream: saved.stream.clone(),
            }),
        );
        Self {
            host: server.endpoint().keep(),
            server,
            saved,
            frames,
        }
    }

    async fn stream(&self) -> Result<(usize, Stream), DriverError> {
        let streams = self.server.streams().await?;
        streams
            .iter()
            .enumerate()
            .find(|(_, s)| s.name == self.saved.stream)
            .map(|(i, s)| (i, s.clone()))
            .ok_or_else(|| DriverError::Offline("Flussonic no longer has this stream".into()))
    }
}

#[async_trait]
impl CameraDriver for FlussonicCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    /// One stream: main and sub are the same.
    fn single_stream(&self, _model: Option<&str>) -> bool {
        true
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(self.server.preview(&self.saved.stream).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ through Flussonic".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a siren through Flussonic".into()))
    }

    /// The stream's episodes, long-polled: an open one is its detections,
    /// a closed one ends them. Episodes before the first poll aren't news.
    /// Ends when the server stops answering (the hub asks again).
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (_, s) = self.stream().await?;
        if s.disabled {
            return Err(DriverError::Offline(format!("{} is turned off in Flussonic", s.label())));
        }
        // What's there now isn't news: start after the newest.
        let since = self
            .server
            .episodes(&self.saved.stream, 0)
            .await
            .map(|eps| eps.iter().map(|e| e.updated_at).max().unwrap_or(0))
            .unwrap_or(0);
        let timing = self.server.timing();
        struct State {
            server: Arc<Server>,
            stream: String,
            since: i64,
            tracker: Tracker,
            shown: BTreeSet<Detection>,
            misses: u32,
        }
        let state = State {
            server: Arc::clone(&self.server),
            stream: self.saved.stream.clone(),
            since,
            tracker: Tracker::new(timing.pulse, timing.event_ttl),
            shown: BTreeSet::new(),
            misses: 0,
        };
        let stream = futures::stream::unfold(state, |mut s| async move {
            loop {
                let got = s.server.episodes(&s.stream, s.since).await;
                let now = Instant::now();
                match got {
                    Ok(eps) => {
                        s.misses = 0;
                        for e in eps {
                            s.since = s.since.max(e.updated_at);
                            if e.open {
                                s.tracker.begin(&e.id, e.kinds.clone(), now);
                            } else {
                                s.tracker.end(&e.id, e.kinds.clone(), now);
                            }
                        }
                    }
                    Err(e) => {
                        debug!(stream = %s.stream, "Flussonic's episodes: {e}");
                        s.misses += 1;
                        if s.misses >= 3 || e.is_auth() {
                            s.tracker.clear(now);
                            return None;
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    }
                }
                s.tracker.expire(now);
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
    fn what_a_camera_keeps() {
        let saved = Saved {
            stream: "cam/front".into(),
            tls: false,
            port: 8080,
            pin: None,
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved));
        assert_eq!(Saved::from_json(&json!({})), None);
    }
}
