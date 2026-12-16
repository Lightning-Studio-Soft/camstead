//! `XprotectFactory` and `XprotectCamera`: the hub's driver for a Milestone
//! XProtect system's cameras (brand `xprotect`, ADR 0098), a bridge (ADR
//! 0074).
//!
//! Adding: the API Gateway's address (the management server's IIS: HTTPS
//! on 443 first; plain HTTP on 80 only at home) and an XProtect user: a
//! basic user, or a Windows user as `DOMAIN\name`. The gateway's identity
//! provider is asked for its configuration without a login first (it's
//! XProtect), then for a token once. Its cameras are channels (by name; a
//! disabled one is listed off and refused); the chosen one's streams are
//! read (main the default live stream, sub another one) and each opened
//! once for its codec, size and sound.
//!
//! Live video: the gateway's WebRTC (one session per stream, shared by
//! its viewers, `camstead_cloudkeys::session`), as the camera's frame
//! source. Pictures: `JpegGetLive`. Events: the Events and State
//! WebSocket, the camera's own subscription.
//!
//! What a camera keeps (`extra`): its id, its streams' ids, the scheme,
//! port, certificate pin and session form. The login is the camera's user
//! and password (sealed in Phone only, AGENTS.md rule 3); a token stays in
//! memory.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use camstead_bridge::endpoint::{Ports, Typed, candidates, pick};
use camstead_bridge::{Endpoint, Guard, Pin, Scheme, Shared, Tracker, Trust};
use camstead_cloudkeys::session::{MakerStream, SharedSession, Timing as SessionTiming};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, Unit, UnitSource};
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::stream::BoxStream;
use futures::{SinkExt, StreamExt};
use rustls::pki_types::CertificateDer;
use serde_json::{Value, json};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use tracing::{debug, info};

use crate::api::{Camera, Error, Server, SessionForm, Timing, hello, main_and_sub};
use crate::events::{self, Edge};
use crate::live;

pub const BRAND: &str = "xprotect";
const MAKER: &str = "XProtect";

/// The API Gateway's ports: 443 (HTTPS), 80 (HTTP, at home).
pub const PORTS: Ports = Ports {
    http: 80,
    https: 443,
    untyped: &[(Scheme::Https, 443), (Scheme::Http, 80)],
};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub timing: Timing,
    /// How sessions are shared and how long one outlives its last viewer.
    pub session: SessionTiming,
    pub roots: Vec<CertificateDer<'static>>,
}

pub struct XprotectFactory {
    servers: Shared<Server>,
    guard: Arc<Guard>,
    opts: Options,
}

impl Default for XprotectFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    camera: String,
    main: Option<String>,
    sub: Option<String>,
    tls: bool,
    port: u16,
    pin: Option<String>,
    form: Option<SessionForm>,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({
            "camera": self.camera, "main": self.main, "sub": self.sub, "tls": self.tls, "port": self.port,
            "pin": self.pin, "form": self.form.map(SessionForm::as_str),
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let id = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        Some(Self {
            camera: id("camera")?,
            main: id("main"),
            sub: id("sub"),
            tls: v["tls"].as_bool().unwrap_or(true),
            port: v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(443),
            pin: v["pin"].as_str().map(str::to_string),
            form: SessionForm::parse(v["form"].as_str()),
        })
    }
}

impl XprotectFactory {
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

fn capabilities(audio: bool) -> Capabilities {
    Capabilities {
        snapshot: true,
        audio,
        detections: vec![Detection::Motion, Detection::Person, Detection::Vehicle],
        ..Capabilities::default()
    }
}

fn listing(cameras: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Nvr,
        name: "XProtect".into(),
        model: Some("Milestone XProtect".into()),
        channels: cameras
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.name.clone(),
                online: c.enabled,
                model: None,
                added: false,
                capabilities: capabilities(false),
            })
            .collect(),
    }
}

/// What a stream plays: a session opened once, its first picture, and
/// whether sound came with it.
async fn look(
    server: &Arc<Server>,
    camera: &str,
    stream: Option<&str>,
    id: StreamId,
    wait: Duration,
) -> Result<(StreamInfo, bool), DriverError> {
    let started = live::start(
        Arc::clone(server),
        camera.to_string(),
        stream.map(str::to_string),
        wait,
        format!("xprotect/{}", short(camera)),
    )
    .await
    .map_err(|e| e.into_driver(MAKER))?;
    let offered_sound = started.sound;
    let mut s = started.stream;
    let deadline = Instant::now() + wait;
    let first = loop {
        match tokio::time::timeout_at(deadline, s.next()).await {
            Err(_) => break Err(DriverError::Offline("XProtect sent no picture".into())),
            Ok(Err(e)) => break Err(e.into_driver(MAKER)),
            Ok(Ok(Unit::Video {
                codec,
                data,
                keyframe: true,
                ..
            })) => break Ok((codec, data)),
            Ok(Ok(_)) => {}
        }
    };
    // Sound comes within a second or two of the picture when it's there.
    let mut sound = false;
    if first.is_ok() && offered_sound {
        let until = Instant::now() + Duration::from_secs(3);
        while !sound {
            match tokio::time::timeout_at(until, s.next()).await {
                Ok(Ok(Unit::Audio { .. })) => sound = true,
                Ok(Ok(_)) => {}
                _ => break,
            }
        }
    }
    Box::new(s).end().await;
    let (codec, data) = first?;
    let tracks = camstead_cloudkeys::Tracks {
        video: codec,
        parameter_sets: camstead_cloudkeys::feed::parameter_sets(codec, &data),
        audio: None,
    };
    let (width, height, fps) = tracks.picture();
    Ok((
        StreamInfo {
            id,
            codec: codec.as_str().into(),
            width,
            height,
            fps,
            bitrate_kbps: 0,
        },
        sound,
    ))
}

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

#[async_trait]
impl DriverFactory for XprotectFactory {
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
                "type an XProtect user: a basic user, or a Windows user as DOMAIN\\name".into(),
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
        .map_err(|why| DriverError::Offline(format!("no XProtect API Gateway answers at {} ({why})", typed.host)))?;
        let server = self.server(&ep, user, &req.password, Pin::Unknown)?;
        // The login's one try.
        let cameras = server.cameras().await?;
        if cameras.is_empty() {
            return Err(DriverError::Unsupported("this XProtect user sees no cameras".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&cameras))));
        };
        let cam = cameras
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("XProtect has no camera {}", u32::from(index) + 1)))?;
        if !cam.enabled {
            return Err(DriverError::Unsupported(format!("{} is turned off in XProtect", cam.name)));
        }
        let streams = server.streams(&cam.id).await?;
        let (main_ref, sub_ref) = main_and_sub(&streams);
        let wait = self.opts.session.first_frame;
        let (main, sound) = look(&server, &cam.id, main_ref.as_deref(), StreamId::Main, wait).await?;
        let sub = match &sub_ref {
            Some(r) => look(&server, &cam.id, Some(r), StreamId::Sub, wait).await?.0,
            None => StreamInfo {
                id: StreamId::Sub,
                ..main.clone()
            },
        };
        let model = match &cam.hardware {
            Some(h) => server.model(h).await,
            None => None,
        };
        let saved = Saved {
            camera: cam.id.clone(),
            main: main_ref,
            sub: sub_ref,
            tls: ep.tls(),
            port: ep.port,
            pin: server.trust().pin().to_kept(),
            form: server.form(),
        };
        info!(
            xprotect = %ep.base(),
            camera = short(&cam.id),
            codec = %main.codec,
            sound,
            streams = streams.len(),
            windows = server.user().is_windows(),
            "XProtect camera connected"
        );
        let info = DriverInfo {
            name: cam.name.clone(),
            model: Some(model.unwrap_or_else(|| "XProtect".into())),
            firmware: None,
            serial: None,
            capabilities: capabilities(sound),
            streams: vec![main, sub],
            channel: Some(index),
            extra: saved.to_json(),
            factory_login: false,
        };
        Ok((Arc::new(XprotectCamera::new(server, saved, self.opts.session)), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("XProtect details missing".into()))?;
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let scheme = if saved.tls { Scheme::Https } else { Scheme::Http };
        let ep = Endpoint::new(scheme, &typed.host, typed.port.unwrap_or(saved.port));
        let server = self
            .server(&ep, username.trim(), password, Pin::from_kept(saved.pin.as_deref()))
            .map_err(DriverError::from)?;
        server.set_form(saved.form);
        Ok(Arc::new(XprotectCamera::new(server, saved, self.opts.session)))
    }
}

/// A camera's streams: main's and sub's sessions (one when they're the
/// same stream).
struct Feeds {
    main: SharedSession,
    sub: SharedSession,
}

#[async_trait]
impl FeedOpener for Feeds {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        match stream {
            StreamId::Main => self.main.open(stream).await,
            StreamId::Sub => self.sub.open(stream).await,
        }
    }
}

fn session(server: &Arc<Server>, camera: &str, stream: Option<String>, timing: SessionTiming, label: String) -> SharedSession {
    let server = Arc::clone(server);
    let camera = camera.to_string();
    let s = SharedSession::new(label.clone(), MAKER, timing, move || {
        let (server, camera, stream, label) = (Arc::clone(&server), camera.clone(), stream.clone(), label.clone());
        Box::pin(async move {
            let started = live::start(server, camera, stream, timing.first_frame, label).await?;
            Ok(Box::new(started.stream) as Box<dyn MakerStream>)
        })
    });
    // The owner's own server: nothing to agree to.
    s.set_allowed(true);
    s
}

/// Where an events subscription left off, so the next resumes it.
#[derive(Default)]
struct Resume {
    session: String,
    last_event: String,
}

/// One camera of an XProtect.
pub struct XprotectCamera {
    host: String,
    server: Arc<Server>,
    saved: Saved,
    frames: Arc<FeedFrames>,
    main: SharedSession,
    sub: SharedSession,
    resume: Arc<Mutex<Resume>>,
}

impl XprotectCamera {
    fn new(server: Arc<Server>, saved: Saved, timing: SessionTiming) -> Self {
        let label = format!("xprotect/{}", short(&saved.camera));
        let main = session(&server, &saved.camera, saved.main.clone(), timing, format!("{label}/main"));
        let sub = if saved.sub.is_some() && saved.sub != saved.main {
            session(&server, &saved.camera, saved.sub.clone(), timing, format!("{label}/sub"))
        } else {
            main.clone()
        };
        let frames = FeedFrames::new(
            BRAND,
            Arc::new(Feeds {
                main: main.clone(),
                sub: sub.clone(),
            }),
        );
        Self {
            host: server.endpoint().keep(),
            server,
            saved,
            frames,
            main,
            sub,
            resume: Arc::default(),
        }
    }

    /// Sessions started with XProtect so far, main's and sub's (tests).
    pub fn sessions_started(&self) -> u64 {
        let both = self.main.sessions_started();
        if self.saved.sub.is_some() && self.saved.sub != self.saved.main {
            both + self.sub.sessions_started()
        } else {
            both
        }
    }

    async fn camera(&self) -> Result<Camera, DriverError> {
        let cameras = self.server.cameras().await?;
        cameras
            .into_iter()
            .find(|c| c.id == self.saved.camera)
            .ok_or_else(|| DriverError::Offline("XProtect no longer has this camera".into()))
    }

    async fn open_events(&self) -> Result<WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>, DriverError> {
        let token = self.server.token().await?;
        let url = self.server.events_url();
        let mut req = url
            .as_str()
            .into_client_request()
            .map_err(|_| DriverError::Other("the events' address".into()))?;
        let auth =
            tungstenite::http::HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| DriverError::Other("the token".into()))?;
        req.headers_mut().insert("authorization", auth);
        let connector = url.starts_with("wss://").then(|| Connector::Rustls(self.server.tls()));
        let open = tokio_tungstenite::connect_async_tls_with_config(req, None, false, connector);
        let (mut ws, _) = match tokio::time::timeout(self.server.timing().request, open).await {
            Err(_) => return Err(DriverError::Offline("XProtect's events didn't answer in time".into())),
            Ok(Ok(ws)) => ws,
            Ok(Err(tungstenite::Error::Http(resp))) => {
                return Err(DriverError::Offline(format!(
                    "XProtect's events answered {} (2023 R3 or later has them)",
                    resp.status().as_u16()
                )));
            }
            Ok(Err(e)) => return Err(DriverError::Offline(format!("XProtect's events: {}", ws_error(&e)))),
        };
        let (session, last) = {
            let r = self.resume.lock().expect("poisoned");
            (r.session.clone(), r.last_event.clone())
        };
        let answer = command(&mut ws, 1, events::start_session(1, &session, &last)).await?;
        let resumed = answer["status"] == 200;
        if let Some(id) = answer["sessionId"].as_str() {
            self.resume.lock().expect("poisoned").session = id.to_string();
        }
        if !resumed {
            let sub = command(&mut ws, 2, events::subscribe(2, &self.saved.camera)).await?;
            if sub["status"] != 200 {
                return Err(DriverError::Offline("XProtect refused the events' subscription".into()));
            }
        }
        debug!(camera = short(&self.saved.camera), resumed, "XProtect: events subscribed");
        Ok(ws)
    }
}

fn ws_error(e: &tungstenite::Error) -> String {
    e.to_string().lines().next().unwrap_or_default().to_string()
}

/// Sends a command and waits for its answer (events that come first wait
/// for the stream: none come before the subscription).
async fn command(ws: &mut WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>, id: u64, text: String) -> Result<Value, DriverError> {
    ws.send(Message::Text(text.into()))
        .await
        .map_err(|e| DriverError::Offline(format!("XProtect's events: {}", ws_error(&e))))?;
    let wait = async {
        while let Some(m) = ws.next().await {
            match m {
                Ok(Message::Text(t)) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                    if v["commandId"].as_u64() == Some(id) {
                        return Some(v);
                    }
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
        None
    };
    let v = tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| DriverError::Offline("XProtect's events closed".into()))?;
    let status = v["status"].as_u64().unwrap_or(0);
    if !(200..300).contains(&status) {
        return Err(DriverError::Offline(format!(
            "XProtect's events said {status}: {}",
            v["error"]["errorText"].as_str().unwrap_or("no reason")
        )));
    }
    Ok(v)
}

#[async_trait]
impl CameraDriver for XprotectCamera {
    fn host(&self) -> &str {
        &self.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        self.frames.link(&format!("{}-{}", self.host, short(&self.saved.camera)), stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn camstead_core::frames::FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn camstead_core::frames::FrameSource>)
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(self.server.snapshot(&self.saved.camera).await?)
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ through XProtect".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a siren through XProtect".into()))
    }

    /// The camera's events from the Events and State WebSocket: motion
    /// while it's on, a person, a vehicle or an animal while its event's
    /// state lasts (5 s for a moment). Ends when the socket closes (the
    /// hub asks again, and the session resumes where it left off).
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let cam = self.camera().await?;
        if !cam.enabled {
            return Err(DriverError::Offline(format!("{} is turned off in XProtect", cam.name)));
        }
        let names = self.server.event_types().await;
        let ws = self.open_events().await?;
        let timing = self.server.timing();
        struct State {
            ws: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
            source: String,
            names: std::collections::HashMap<String, String>,
            tracker: Tracker,
            shown: std::collections::BTreeSet<Detection>,
            resume: Arc<Mutex<Resume>>,
        }
        let state = State {
            ws,
            source: format!("cameras/{}", self.saved.camera),
            names,
            tracker: Tracker::new(timing.pulse, timing.event_ttl),
            shown: Default::default(),
            resume: Arc::clone(&self.resume),
        };
        let stream = futures::stream::unfold(state, |mut s| async move {
            loop {
                let deadline = s.tracker.next_deadline();
                let sleep = async {
                    match deadline {
                        Some(d) => tokio::time::sleep_until(d).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    m = s.ws.next() => match m {
                        Some(Ok(Message::Text(t))) => {
                            let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                            let Some(evs) = events::events_of(&v) else { continue };
                            let now = Instant::now();
                            for e in evs {
                                if !e.id.is_empty() {
                                    s.resume.lock().expect("poisoned").last_event = e.id.clone();
                                }
                                if e.source != s.source {
                                    continue;
                                }
                                let Some((kinds, edge)) = events::kind_of(&e.type_id, s.names.get(&e.type_id).map(String::as_str)) else {
                                    continue;
                                };
                                let key = e.state_group.clone().unwrap_or_else(|| {
                                    kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>().join("+")
                                });
                                match edge {
                                    Edge::Begin => s.tracker.begin(&key, kinds, now),
                                    Edge::End => s.tracker.end(&key, kinds, now),
                                    Edge::Pulse => s.tracker.pulse(kinds, now),
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                            debug!("XProtect's events closed");
                            return None;
                        }
                        Some(Ok(_)) => continue,
                    },
                    () = sleep => {}
                }
                let now = Instant::now();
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

    async fn close(&self) {
        self.main.set_allowed(false);
        self.sub.set_allowed(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_camera_keeps() {
        let saved = Saved {
            camera: "638bc8f1-cf28-4329-b8e6-5bba37bdb48f".into(),
            main: Some("28dc44c3-079e-4c94-8ec9-60363451eb40".into()),
            sub: None,
            tls: false,
            port: 80,
            pin: None,
            form: Some(SessionForm::Camera),
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved));
        assert_eq!(Saved::from_json(&json!({})), None);
    }
}
