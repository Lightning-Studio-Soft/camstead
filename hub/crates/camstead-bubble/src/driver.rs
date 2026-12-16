//! `BubbleFactory` and `BubbleCamera`: the hub's driver for ESeeCloud and
//! dvr163 devices (brand `bubble`, ADR 0081), recorders and cameras whose
//! own apps (ESeeCloud, dvr163, JUAN's) watch through the "bubble" stream.
//!
//! Adding: the device's address (port 80, else 34567, or the one typed)
//! and its login (admin by default). One session is opened on the first
//! input: its XML lists the inputs and their streams, and the login's one
//! try is there (a refusal held 30 minutes). A recorder's inputs are
//! channels to choose; the chosen one's first keyframe and sound are
//! looked at.
//!
//! Live video is a frame source: one bubble session per stream. The
//! protocol carries no events and no pictures here.
//!
//! What a camera keeps (`extra`): the port, the input, how many streams
//! it has. The login is the camera's user and password.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_bridge::endpoint::Typed;
use camstead_bridge::{Guard, login_key};
use camstead_cloudkeys::{FeedError, FeedFrames, FeedOpener, Unit, UnitSource};
use camstead_core::api::{Capabilities, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tracing::info;

use crate::client::{self, Error, Session};
use crate::livestream;
use crate::proto::{FIELD, Layout};

pub const BRAND: &str = "bubble";

/// Where the stream answers when no port was typed, in order.
pub const PORTS: [u16; 2] = [80, 34567];

#[derive(Debug, Clone)]
pub struct Options {
    /// Tried in order when no port was typed.
    pub ports: Vec<u16>,
    /// Where ESeeCloud's newer stream answers when no port was typed
    /// (ADR 0090).
    pub web_port: u16,
    pub hold: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ports: PORTS.to_vec(),
            web_port: PORTS[0],
            hold: camstead_bridge::guard::HOLD,
        }
    }
}

/// Which of the devices' streams a camera plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Proto {
    Bubble,
    /// ESeeCloud's `/livestream/<n>` (ADR 0090).
    Livestream,
}

impl Proto {
    fn of(extra: &Value) -> Self {
        if extra["proto"].as_str() == Some("livestream") {
            Self::Livestream
        } else {
            Self::Bubble
        }
    }
}

/// The picture's size from a keyframe's parameter sets.
fn size_of(codec: camstead_cloudkeys::VideoCodec, keyframe: &[u8]) -> (u32, u32) {
    let tracks = camstead_cloudkeys::Tracks {
        video: codec,
        parameter_sets: camstead_cloudkeys::feed::parameter_sets(codec, keyframe),
        audio: None,
    };
    let (w, h, _) = tracks.picture();
    (w, h)
}

/// A newer stream's first keyframe (its codec and size) and whether sound
/// comes, within a few seconds.
async fn look_live(s: &mut livestream::Live) -> Result<(camstead_cloudkeys::VideoCodec, (u32, u32), bool), Error> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    let (mut picture, mut sound) = (None, false);
    while tokio::time::Instant::now() < deadline && !(picture.is_some() && (sound || s.tracks().audio.is_none())) {
        match tokio::time::timeout_at(deadline, s.next_unit()).await {
            Err(_) => break,
            Ok(Err(e)) => return Err(e),
            Ok(Ok(Unit::Video {
                codec,
                data,
                keyframe: true,
                ..
            })) if picture.is_none() => picture = Some((codec, size_of(codec, &data))),
            Ok(Ok(Unit::Audio { .. })) => sound = true,
            Ok(Ok(_)) => {}
        }
    }
    let (codec, size) = picture.ok_or_else(|| Error::Failed("no picture came".into()))?;
    Ok((codec, size, sound))
}

pub struct BubbleFactory {
    guard: Arc<Guard>,
    opts: Options,
}

impl Default for BubbleFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl BubbleFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            guard: Arc::new(Guard::new(opts.hold)),
            opts,
        }
    }

    pub fn held(&self) -> usize {
        self.guard.held()
    }

    /// ESeeCloud's newer stream (ADR 0090): the main stream opened once
    /// (the login's one try), its first keyframe and sound; the sub stream
    /// looked at with the login that worked.
    async fn connect_livestream(
        &self,
        req: &ConnectRequest,
        host: &str,
        port: u16,
        user: &str,
        key: &str,
    ) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let mut main = match livestream::open(host, port, user, &req.password, livestream::MAIN).await {
            Ok(s) => s,
            Err(Error::Refused) => {
                info!(device = %host, "the ESeeCloud device refused the login; not sending it again for 30 minutes");
                self.guard.refuse(key);
                return Err(DriverError::AuthFailed);
            }
            Err(Error::NotBubble(m)) => {
                return Err(DriverError::Unsupported(format!(
                    "this device speaks neither bubble nor ESeeCloud's stream ({m})"
                )));
            }
            Err(e) => return Err(refused(e)),
        };
        self.guard.accepted(key);
        let (codec, size, sound) = look_live(&mut main).await.map_err(refused)?;
        drop(main);
        let sub = match livestream::open(host, port, user, &req.password, livestream::SUB).await {
            Ok(mut s) => look_live(&mut s).await.ok(),
            Err(_) => None,
        };
        let stream = |id: StreamId, (codec, (width, height)): (camstead_cloudkeys::VideoCodec, (u32, u32))| StreamInfo {
            id,
            codec: codec.as_str().into(),
            width,
            height,
            fps: 0,
            bitrate_kbps: 0,
        };
        let main_info = (codec, size);
        let sub_info = sub.map_or(main_info, |(c, s, _)| (c, s));
        let streams = if sub.is_some() { 2 } else { 1 };
        let saved = json!({ "proto": "livestream", "port": port, "channel": 0, "streams": streams });
        info!(device = %host, port, codec = codec.as_str(), sound, streams, "ESeeCloud device connected");
        let info = DriverInfo {
            name: "Camera".into(),
            model: Some("ESeeCloud camera".into()),
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                audio: sound,
                snapshot: true,
                ..Capabilities::default()
            },
            streams: vec![stream(StreamId::Main, main_info), stream(StreamId::Sub, sub_info)],
            channel: None,
            extra: saved.clone(),
            factory_login: false,
        };
        Ok((Arc::new(BubbleCamera::new(&req.host, user, &req.password, &saved)?), info))
    }
}

fn user_of(req_user: &str) -> &str {
    let u = req_user.trim();
    if u.is_empty() { "admin" } else { u }
}

/// The first keyframe's arrival and whether sound comes, within a few seconds.
async fn look(s: &mut Session) -> Result<bool, Error> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    let (mut picture, mut sound) = (false, false);
    while tokio::time::Instant::now() < deadline && !(picture && sound) {
        match tokio::time::timeout_at(deadline, s.next_unit()).await {
            Err(_) => break,
            Ok(Err(e)) => return Err(e),
            Ok(Ok(Unit::Video { keyframe: true, .. })) => picture = true,
            Ok(Ok(Unit::Audio { .. })) => sound = true,
            Ok(Ok(_)) => {}
        }
    }
    if picture {
        Ok(sound)
    } else {
        Err(Error::Failed("no picture came".into()))
    }
}

fn listing(layout: &Layout) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Nvr,
        name: "Recorder".into(),
        model: None,
        channels: (0..layout.inputs.len().min(256))
            .map(|i| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: format!("Channel {}", i + 1),
                online: true,
                model: None,
                added: false,
                capabilities: Capabilities::default(),
            })
            .collect(),
    }
}

fn refused(e: Error) -> DriverError {
    match e {
        Error::Refused => DriverError::AuthFailed,
        Error::Busy => DriverError::Offline("the device has all the viewers it takes: close one in its app".into()),
        Error::NotBubble(m) => DriverError::Unsupported(format!("this device doesn't speak bubble ({m})")),
        Error::Failed(m) => DriverError::Offline(m),
    }
}

#[async_trait]
impl DriverFactory for BubbleFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let user = user_of(&req.username);
        let chosen = match &req.options["channel"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n < 256)
                    .ok_or_else(|| DriverError::InvalidSetting("channel must be 0-255".into()))?,
            ),
        };
        let typed = Typed::parse(&req.host).map_err(DriverError::InvalidSetting)?;
        let key = login_key(&typed.host, user, &req.password);
        self.guard.check(&key).map_err(|_| DriverError::AuthFailed)?;
        let ports = typed.port.map_or_else(|| self.opts.ports.clone(), |p| vec![p]);
        // Bubble's login fields hold 20 characters; a longer login can
        // only be the newer stream's.
        let fits = user.len() <= FIELD && req.password.len() <= FIELD;
        let mut first_error = None;
        let mut found = None;
        for port in ports.iter().copied().filter(|_| fits) {
            // The login's one try is the first session that answers.
            match client::open(&typed.host, port, user, &req.password, chosen.unwrap_or(0), 0).await {
                Ok(s) => {
                    found = Some((port, s));
                    break;
                }
                Err(Error::Refused) => {
                    info!(device = %typed.host, "the bubble device refused the login; not sending it again for 30 minutes");
                    self.guard.refuse(&key);
                    return Err(DriverError::AuthFailed);
                }
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
        let Some((port, mut session)) = found else {
            // No bubble there: ESeeCloud's newer stream (ADR 0090), on the
            // port typed or the web port, with the same one try.
            let port = typed.port.unwrap_or(self.opts.web_port);
            match self.connect_livestream(req, &typed.host, port, user, &key).await {
                Err(DriverError::Unsupported(_)) if !matches!(first_error, None | Some(Error::NotBubble(_))) => {
                    return Err(refused(
                        first_error.unwrap_or_else(|| Error::Failed("nothing answers there".into())),
                    ));
                }
                Err(DriverError::Unsupported(m)) if !fits => {
                    return Err(DriverError::InvalidSetting(format!(
                        "the login takes 20 characters at most on a bubble device ({m})"
                    )));
                }
                other => return other,
            }
        };
        self.guard.accepted(&key);
        let layout = session.layout().clone();
        let inputs = layout.inputs.len();
        let channel = match chosen {
            None if inputs > 1 => return Err(DriverError::ChooseChannel(Box::new(listing(&layout)))),
            None => 0,
            Some(c) if c as usize >= inputs => {
                return Err(DriverError::Unsupported(format!("the device has {inputs} channels, not {}", c + 1)));
            }
            Some(c) => c,
        };
        let sound = look(&mut session).await.map_err(refused)?;
        drop(session);
        let streams = &layout.inputs[channel as usize];
        let desc = |i: usize| streams.get(i).or_else(|| streams.first());
        let info = |id: StreamId, i: usize| StreamInfo {
            id,
            codec: desc(i).map_or("h264", |d| d.codec.as_str()).into(),
            width: desc(i).map_or(0, |d| d.size.0),
            height: desc(i).map_or(0, |d| d.size.1),
            fps: 0,
            bitrate_kbps: 0,
        };
        let count = streams.len().clamp(1, 2);
        let saved = json!({ "port": port, "channel": channel, "streams": count });
        info!(device = %typed.host, port, channel, inputs, sound, "bubble device connected");
        let name = if inputs > 1 {
            format!("Channel {}", channel + 1)
        } else {
            "Camera".into()
        };
        let info = DriverInfo {
            name,
            model: Some(if inputs > 1 { "Bubble recorder" } else { "Bubble camera" }.into()),
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                audio: sound,
                ..Capabilities::default()
            },
            streams: vec![info(StreamId::Main, 0), info(StreamId::Sub, 1)],
            channel: (inputs > 1).then(|| u8::try_from(channel).unwrap_or(u8::MAX)),
            extra: saved.clone(),
            factory_login: false,
        };
        Ok((Arc::new(BubbleCamera::new(&req.host, user, &req.password, &saved)?), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(BubbleCamera::new(host, user_of(username), password, extra)?))
    }
}

/// A stream opened with the device's login.
struct BubbleFeeds {
    host: String,
    port: u16,
    user: String,
    password: String,
    channel: u32,
    streams: u32,
    proto: Proto,
}

#[async_trait]
impl FeedOpener for BubbleFeeds {
    /// A device counts a closed viewer until its next write fails: "too
    /// many viewers" right after one closed is asked again twice.
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let index = match stream {
            StreamId::Main => 0,
            _ => self.streams.saturating_sub(1).min(1),
        };
        let mut tries = 0;
        loop {
            let opened: Result<Box<dyn UnitSource>, Error> = match self.proto {
                Proto::Bubble => client::open(&self.host, self.port, &self.user, &self.password, self.channel, index)
                    .await
                    .map(|s| Box::new(s) as Box<dyn UnitSource>),
                Proto::Livestream => {
                    let n = if index == 0 { livestream::MAIN } else { livestream::SUB };
                    livestream::open(&self.host, self.port, &self.user, &self.password, n)
                        .await
                        .map(|s| Box::new(s) as Box<dyn UnitSource>)
                }
            };
            match opened {
                Ok(s) => return Ok(s),
                Err(Error::Busy) if tries < 2 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(700)).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

pub struct BubbleCamera {
    host: String,
    frames: Arc<FeedFrames>,
    single: bool,
    proto: Proto,
    /// Where the newer stream's picture is, and its login (ADR 0090).
    picture: (String, u16, String, String),
}

impl BubbleCamera {
    fn new(host: &str, user: &str, password: &str, extra: &Value) -> Result<Self, DriverError> {
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let port = typed
            .port
            .or_else(|| extra["port"].as_u64().and_then(|p| u16::try_from(p).ok()))
            .unwrap_or(PORTS[0]);
        let channel = extra["channel"].as_u64().and_then(|c| u32::try_from(c).ok()).unwrap_or(0);
        let streams = extra["streams"]
            .as_u64()
            .and_then(|c| u32::try_from(c).ok())
            .unwrap_or(1)
            .clamp(1, 2);
        let proto = Proto::of(extra);
        let feeds = BubbleFeeds {
            host: typed.host.clone(),
            port,
            user: user.to_string(),
            password: password.to_string(),
            channel,
            streams,
            proto,
        };
        Ok(Self {
            host: host.trim().to_string(),
            frames: FeedFrames::new(BRAND, Arc::new(feeds)),
            single: streams == 1,
            proto,
            picture: (typed.host, port, user.to_string(), password.to_string()),
        })
    }
}

#[async_trait]
impl CameraDriver for BubbleCamera {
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
        self.single
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        if self.proto == Proto::Livestream {
            let (host, port, user, password) = &self.picture;
            return livestream::snapshot(host, *port, user, password, Duration::from_secs(8))
                .await
                .map_err(refused);
        }
        Err(DriverError::Unsupported("a bubble device has no picture of its own".into()))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ over bubble".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a bubble device's siren".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        Err(DriverError::Unsupported("the bubble stream carries no events".into()))
    }

    async fn close(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_user_is_admin() {
        assert_eq!(user_of(""), "admin");
        assert_eq!(user_of(" viewer "), "viewer");
    }

    #[test]
    fn what_a_camera_keeps() {
        let cam = BubbleCamera::new("192.168.1.30", "admin", "pw", &json!({ "port": 34567, "channel": 2, "streams": 1 })).unwrap();
        assert!(cam.single);
        assert_eq!(cam.host(), "192.168.1.30");
    }
}
