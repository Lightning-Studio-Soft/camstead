//! `BlueIrisFactory` and `BlueIrisCamera`: the hub's driver for Blue Iris's
//! cameras (brand `blueiris`, ADR 0078).
//!
//! Adding: Blue Iris's web server address (port 81 by default) and a Blue
//! Iris user. The login's first step (no secret) is the check, then the
//! password's answer is sent once; the cameras of `camlist` are channels.
//!
//! Live video: Blue Iris's own RTSP server on the web server's port,
//! `rtsp://<server>:<port>/<camera>`, with the same user (Blue Iris
//! answers Digest); main and sub are that one stream, so the hub keeps one
//! open. Snapshots from `/image/<camera>`; events from `camlist`'s motion
//! and trigger states and from `alertlist`'s alerts (their AI memo: person,
//! vehicle, animal), read every 2 s while the hub watches.
//!
//! What a camera keeps (`extra`): its short name, the scheme, port, RTSP
//! port and certificate pin. Never the password or a session.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use camstead_bridge::endpoint::{Ports, Typed, candidates, pick};
use camstead_bridge::{Endpoint, Guard, Pin, Scheme, Shared, Tracker, Trust};
use camstead_core::api::{Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use futures::StreamExt;
use futures::stream::BoxStream;
use rustls::pki_types::CertificateDer;
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::api::{Camera, Error, Server, Timing, hello};

pub const BRAND: &str = "blueiris";

/// Blue Iris's web server: 81 (HTTP, or HTTPS when its owner set it up).
pub const PORTS: Ports = Ports {
    http: 81,
    https: 443,
    untyped: &[(Scheme::Https, 81), (Scheme::Http, 81), (Scheme::Https, 443)],
};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub timing: Timing,
    pub roots: Vec<CertificateDer<'static>>,
    /// Blue Iris's RTSP port, when it isn't the web server's (QA: the fake
    /// serves HTTP, mediamtx RTSP); `CAMSTEAD_BLUEIRIS_RTSP_PORT`.
    pub rtsp_port: Option<u16>,
}

pub struct BlueIrisFactory {
    servers: Shared<Server>,
    guard: Arc<Guard>,
    opts: Options,
}

impl Default for BlueIrisFactory {
    fn default() -> Self {
        let rtsp_port = std::env::var("CAMSTEAD_BLUEIRIS_RTSP_PORT")
            .ok()
            .and_then(|p| p.trim().parse().ok());
        Self::new(Options {
            rtsp_port,
            ..Options::default()
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    camera: String,
    tls: bool,
    port: u16,
    rtsp_port: u16,
    pin: Option<String>,
    ptz: bool,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({ "camera": self.camera, "tls": self.tls, "port": self.port, "rtspPort": self.rtsp_port, "pin": self.pin, "ptz": self.ptz })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let port = |k: &str, d: u16| v[k].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(d);
        Some(Self {
            camera: v["camera"].as_str().filter(|s| !s.is_empty())?.to_string(),
            tls: v["tls"].as_bool().unwrap_or(false),
            port: port("port", 81),
            rtsp_port: port("rtspPort", port("port", 81)),
            pin: v["pin"].as_str().map(str::to_string),
            ptz: v["ptz"].as_bool().unwrap_or(false),
        })
    }
}

impl BlueIrisFactory {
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

fn capabilities(cam: &Camera) -> Capabilities {
    Capabilities {
        // Its PTZ presets, by number (Blue Iris's ptz buttons 101 to 120).
        ptz: cam.ptz.then(|| camstead_core::api::PtzCaps {
            presets: true,
            ..camstead_core::api::PtzCaps::default()
        }),
        snapshot: true,
        audio: cam.audio,
        detections: vec![Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Pet],
        ..Capabilities::default()
    }
}

fn listing(cams: &[Camera]) -> DeviceChannels {
    DeviceChannels {
        kind: DeviceKind::Nvr,
        name: "Blue Iris".into(),
        model: Some("Blue Iris".into()),
        channels: cams
            .iter()
            .take(usize::from(u8::MAX) + 1)
            .enumerate()
            .map(|(i, c)| DeviceChannel {
                channel: u8::try_from(i).unwrap_or(u8::MAX),
                name: c.name.clone(),
                online: c.enabled && c.online,
                model: None,
                added: false,
                capabilities: capabilities(c),
            })
            .collect(),
    }
}

fn rtsp_link(ep: &Endpoint, port: u16, camera: &str) -> String {
    format!("rtsp://{}:{port}/{camera}", ep.url_host())
}

fn driver_info(cam: &Camera, index: usize, codec: &str, size: (u32, u32), saved: &Saved) -> DriverInfo {
    let streams = [StreamId::Main, StreamId::Sub]
        .into_iter()
        .map(|id| StreamInfo {
            id,
            codec: codec.into(),
            width: size.0,
            height: size.1,
            fps: 0,
            bitrate_kbps: 0,
        })
        .collect();
    DriverInfo {
        name: cam.name.clone(),
        model: Some("Blue Iris".into()),
        firmware: None,
        serial: None,
        capabilities: capabilities(cam),
        streams,
        channel: Some(u8::try_from(index).unwrap_or(u8::MAX)),
        extra: saved.to_json(),
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for BlueIrisFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let user = req.username.trim();
        if user.is_empty() {
            return Err(DriverError::InvalidSetting("type a Blue Iris user and its password".into()));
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
                hello(&http, &ep.base()).await.map(|_| ()).map_err(|e| e.to_string())
            }
        })
        .await
        .map_err(|why| {
            if why.contains("auto-ban") {
                DriverError::LockedOut(None)
            } else {
                DriverError::Offline(format!("no Blue Iris answers at {} ({why})", typed.host))
            }
        })?;
        let server = self.server(&ep, user, &req.password, Pin::Unknown)?;
        server.login().await?;
        let cams = server.cameras().await?;
        if cams.is_empty() {
            return Err(DriverError::Unsupported("Blue Iris has no cameras".into()));
        }
        let Some(index) = chosen else {
            return Err(DriverError::ChooseChannel(Box::new(listing(&cams))));
        };
        let cam = cams
            .get(usize::from(index))
            .cloned()
            .ok_or_else(|| DriverError::Unsupported(format!("Blue Iris has no camera {}", u32::from(index) + 1)))?;
        if !cam.enabled {
            return Err(DriverError::Unsupported(format!("{} is disabled in Blue Iris", cam.name)));
        }
        let rtsp_port = self.opts.rtsp_port.unwrap_or(ep.port);
        let link = rtsp_link(&ep, rtsp_port, &cam.short);
        let (codec, size) = match camstead_rtsp::describe(&link, user, &req.password).await {
            Ok(d) => {
                let p = camstead_rtsp::check_codec(&d)?;
                let size = if p.width > 0 {
                    (p.width, p.height)
                } else {
                    (cam.width, cam.height)
                };
                (p.codec, size)
            }
            Err(camstead_rtsp::DescribeError::AuthFailed) => {
                return Err(DriverError::Unsupported(
                    "Blue Iris's RTSP refused this user: give it the right to view streams".into(),
                ));
            }
            Err(e) => return Err(DriverError::Offline(format!("Blue Iris's RTSP: {}", DriverError::from(e)))),
        };
        let saved = Saved {
            camera: cam.short.clone(),
            tls: ep.tls(),
            port: ep.port,
            rtsp_port,
            pin: server.trust().pin().to_kept(),
            ptz: cam.ptz,
        };
        info!(blueiris = %ep.base(), camera = %cam.short, codec, channel = index, "Blue Iris camera connected");
        let info = driver_info(&cam, usize::from(index), codec, size, &saved);
        Ok((Arc::new(BlueIrisCamera::new(server, saved)), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Blue Iris details missing".into()))?;
        let typed = Typed::parse(host).map_err(DriverError::InvalidSetting)?;
        let scheme = if saved.tls { Scheme::Https } else { Scheme::Http };
        let ep = Endpoint::new(scheme, &typed.host, typed.port.unwrap_or(saved.port));
        let server = self
            .server(&ep, username.trim(), password, Pin::from_kept(saved.pin.as_deref()))
            .map_err(DriverError::from)?;
        Ok(Arc::new(BlueIrisCamera::new(server, saved)))
    }
}

/// One camera of a Blue Iris.
pub struct BlueIrisCamera {
    host: String,
    server: Arc<Server>,
    saved: Saved,
}

impl BlueIrisCamera {
    fn new(server: Arc<Server>, saved: Saved) -> Self {
        Self {
            host: server.endpoint().keep(),
            server,
            saved,
        }
    }

    async fn camera(&self) -> Result<(usize, Camera), DriverError> {
        let cams = self.server.cameras().await?;
        cams.iter()
            .enumerate()
            .find(|(_, c)| c.short == self.saved.camera)
            .map(|(i, c)| (i, c.clone()))
            .ok_or_else(|| DriverError::Offline("Blue Iris no longer has this camera".into()))
    }
}

#[async_trait]
impl CameraDriver for BlueIrisCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// Blue Iris's RTSP with the camera's own login (Blue Iris's user).
    fn stream_source(&self, _stream: StreamId) -> StreamSource {
        StreamSource {
            url: rtsp_link(self.server.endpoint(), self.saved.rtsp_port, &self.saved.camera),
            username: self.server.user().to_string(),
            password: self.server.password().to_string(),
        }
    }

    fn single_stream(&self, _model: Option<&str>) -> bool {
        true
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let (index, cam) = self.camera().await?;
        Ok(Some(driver_info(&cam, index, "h264", (cam.width, cam.height), &self.saved)))
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(self.server.snapshot(&self.saved.camera).await?)
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        if !self.saved.ptz {
            return Err(DriverError::Unsupported("this camera has no PTZ in Blue Iris".into()));
        }
        // Blue Iris's PTZ buttons: 101–120 go to presets 1–20.
        match req {
            PtzRequest::Preset { preset } if (1..=20).contains(preset) => {
                self.server
                    .cmd("ptz", json!({ "camera": self.saved.camera, "button": 100 + preset }))
                    .await?;
                Ok(())
            }
            _ => Err(DriverError::Unsupported("Blue Iris's PTZ goes to its presets 1 to 20".into())),
        }
    }

    /// Blue Iris's presets 1 to 20, by number (their names are Blue Iris's).
    async fn ptz_presets(&self) -> Result<camstead_core::ptz::PtzPresets, DriverError> {
        if !self.saved.ptz {
            return Err(DriverError::Unsupported("PTZ presets".into()));
        }
        Ok(camstead_core::ptz::PtzPresets {
            presets: (1..=20)
                .map(|n| camstead_core::ptz::PtzPreset {
                    id: n,
                    name: format!("Preset {n}"),
                })
                .collect(),
            max_presets: 20,
            max_name_length: 0,
        })
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("a siren through Blue Iris".into()))
    }

    /// `camlist`'s motion and trigger for this camera, and its new alerts,
    /// every 2 s. The stream ends when Blue Iris stops answering or loses
    /// the camera; the hub subscribes again.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let (_, cam) = self.camera().await?;
        if !cam.enabled || !cam.online {
            return Err(DriverError::Offline(format!("Blue Iris says {} is offline", cam.name)));
        }
        // Alerts from now on: the newest already listed isn't news.
        let old = self.server.alerts(&cam.short, 0).await.unwrap_or_default();
        let newest = old.iter().map(|x| x.date).max().unwrap_or(0);
        let seen: BTreeSet<String> = old.iter().map(|a| format!("{}|{}", a.path, a.date)).collect();
        let timing = self.server.timing();
        struct State {
            server: Arc<Server>,
            camera: String,
            tracker: Tracker,
            shown: BTreeSet<Detection>,
            seen: BTreeSet<String>,
            newest: i64,
            next_read: Instant,
        }
        let state = State {
            server: Arc::clone(&self.server),
            camera: cam.short.clone(),
            tracker: Tracker::new(timing.pulse, timing.event_ttl),
            shown: BTreeSet::new(),
            seen,
            newest,
            next_read: Instant::now(),
        };
        let stream = futures::stream::unfold(state, move |mut s| async move {
            loop {
                let wake = s.tracker.next_deadline().map_or(s.next_read, |d| d.min(s.next_read));
                tokio::time::sleep_until(wake).await;
                let now = Instant::now();
                if now >= s.next_read {
                    s.next_read = now + timing.poll;
                    let cams = match s.server.cameras().await {
                        Ok(c) => c,
                        Err(e) => {
                            debug!(camera = %s.camera, "Blue Iris's camera list: {e}");
                            return None;
                        }
                    };
                    let cam = cams.iter().find(|c| c.short == s.camera)?;
                    if !cam.online {
                        info!(camera = %s.camera, "Blue Iris: the camera went offline");
                        return None;
                    }
                    s.tracker.set("motion", [Detection::Motion], cam.motion || cam.triggered, now);
                    match s.server.alerts(&s.camera, s.newest).await {
                        Ok(alerts) => {
                            for a in alerts {
                                if a.date < s.newest || !s.seen.insert(format!("{}|{}", a.path, a.date)) {
                                    continue;
                                }
                                if a.date > s.newest {
                                    s.newest = a.date;
                                }
                                s.tracker.pulse(a.kinds, now);
                            }
                        }
                        Err(e) => debug!(camera = %s.camera, "Blue Iris's alerts: {e}"),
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

    #[test]
    fn what_a_camera_keeps_comes_back() {
        let saved = Saved {
            camera: "door".into(),
            tls: false,
            port: 81,
            rtsp_port: 81,
            pin: None,
            ptz: true,
        };
        assert_eq!(Saved::from_json(&saved.to_json()), Some(saved));
        let old = Saved::from_json(&json!({ "camera": "x", "port": 8081 })).unwrap();
        assert_eq!(old.rtsp_port, 8081);
    }
}
