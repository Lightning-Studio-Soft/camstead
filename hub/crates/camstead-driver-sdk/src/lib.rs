//! Write a Camstead camera driver in Rust.
//!
//! The hub runs an external driver as a child process and talks the driver
//! protocol (`contracts/driver-protocol.md`) over its stdin and stdout. This
//! crate serves that protocol: implement [`Driver`] (the brand) and
//! [`Camera`] (one connected camera), then call [`run`] from `main`.
//!
//! ```no_run
//! # use std::sync::Arc;
//! # use camstead_driver_sdk::*;
//! struct Acme;
//! # struct AcmeCamera;
//! # #[async_trait::async_trait]
//! # impl Camera for AcmeCamera {
//! #     async fn stream_source(&self, _: StreamId) -> Result<StreamSource, DriverError> { unimplemented!() }
//! # }
//! #[async_trait::async_trait]
//! impl Driver for Acme {
//!     fn about(&self) -> About {
//!         About::new("acme", "Acme cameras")
//!     }
//!     async fn connect(&self, req: Connect) -> Result<(Arc<dyn Camera>, CameraInfo), DriverError> {
//!         // Log in, read the camera's details…
//! #       unimplemented!()
//!     }
//!     async fn restore(&self, req: Restore) -> Result<Arc<dyn Camera>, DriverError> {
//!         // Rebuild the camera from what `connect` put in `extra`, without contacting it.
//! #       unimplemented!()
//!     }
//! }
//!
//! #[tokio::main]
//! async fn main() -> std::io::Result<()> {
//!     camstead_driver_sdk::run(Acme).await
//! }
//! ```
//!
//! Stdout belongs to the protocol: log with `eprintln!` (the hub forwards
//! stderr to its own log), and never print a password.
//! `examples/sample.rs` is a complete driver.
//!
//! The camera types ([`Capabilities`], [`StreamId`], [`DriverError`]…) come
//! from `camstead-driver-types`, which the hub uses too. Like this crate it
//! is Apache-2.0, and everything they link is permissive, so a driver can
//! use any licence.

#[cfg(feature = "client")]
pub mod client;
pub mod protocol;

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
pub use camstead_driver_types::{
    Capabilities, Detection, Discovered, DriverError, LightRequest, LightState, PtzCaps, PtzDirection, PtzRequest, StreamId, StreamInfo,
    StreamSource,
};
pub use protocol::CameraInfo;
use protocol::{Line, Message, RpcError, codes, methods};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};

/// Who the driver is (`initialize`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// Stored with each camera, e.g. `acme`: lowercase letters, digits, `-`
    /// and `_`, 2–32 long, and not a built-in brand (`reolink`, `rtsp`).
    pub brand: String,
    /// Shown to people, e.g. "Acme cameras".
    pub name: String,
    /// A TCP port only this brand's cameras open: the hub scans the home
    /// network for it.
    pub discovery_port: Option<u16>,
    /// The driver's version, for logs.
    pub version: Option<String>,
}

impl About {
    pub fn new(brand: &str, name: &str) -> Self {
        Self {
            brand: brand.into(),
            name: name.into(),
            discovery_port: None,
            version: None,
        }
    }
}

/// The camera the user is adding.
#[derive(Clone)]
pub struct Connect {
    pub host: String,
    pub username: String,
    pub password: String,
    /// What the user typed beyond the address (`mainUrl`, `subUrl`).
    pub options: Value,
}

impl fmt::Debug for Connect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connect")
            .field("host", &self.host)
            .field("username", &self.username)
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

/// A camera added earlier: rebuild it from `extra` without contacting it.
#[derive(Clone)]
pub struct Restore {
    pub host: String,
    pub username: String,
    pub password: String,
    /// What [`Driver::connect`] returned in [`CameraInfo::extra`].
    pub extra: Value,
}

impl fmt::Debug for Restore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Restore")
            .field("host", &self.host)
            .field("username", &self.username)
            .field("extra", &self.extra)
            .finish_non_exhaustive()
    }
}

/// A camera brand.
#[async_trait]
pub trait Driver: Send + Sync + 'static {
    fn about(&self) -> About;

    /// Cameras the brand finds on the home network by itself.
    async fn discover(&self) -> Result<Vec<Discovered>, DriverError> {
        Err(DriverError::Unsupported("discovery".into()))
    }

    /// Whether `host` is this brand's camera (quick, no credentials).
    async fn probe(&self, _host: &str) -> bool {
        false
    }

    /// First connection to a camera the user is adding: check the
    /// credentials (`DriverError::AuthFailed`), read its details.
    async fn connect(&self, req: Connect) -> Result<(Arc<dyn Camera>, CameraInfo), DriverError>;

    /// A camera added earlier, after the hub or the driver started. Don't
    /// contact the camera: later calls report it offline if it is.
    async fn restore(&self, req: Restore) -> Result<Arc<dyn Camera>, DriverError>;
}

/// One connected camera. Everything but [`Camera::stream_source`] is
/// optional: the defaults say "unsupported".
#[async_trait]
pub trait Camera: Send + Sync + 'static {
    /// Where the hub pulls the stream (RTSP, H.264). No credentials in the
    /// URL; empty `username`/`password` mean the camera's own.
    async fn stream_source(&self, stream: StreamId) -> Result<StreamSource, DriverError>;

    /// A JPEG of the current frame; `Sub` asks for a small one.
    async fn snapshot(&self, _stream: StreamId) -> Result<Vec<u8>, DriverError> {
        Err(DriverError::Unsupported("snapshots".into()))
    }

    /// Pan, tilt, a preset, or stop. The hub stops a move nobody renews.
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("siren".into()))
    }

    async fn privacy(&self) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("privacy mode".into()))
    }

    /// Returns the state the camera reports afterwards.
    async fn set_privacy(&self, _on: bool) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("privacy mode".into()))
    }

    async fn light(&self) -> Result<LightState, DriverError> {
        Err(DriverError::Unsupported("light".into()))
    }

    async fn set_light(&self, _req: &LightRequest) -> Result<LightState, DriverError> {
        Err(DriverError::Unsupported("light".into()))
    }

    /// Start reporting detections through `events` and return. Keep going
    /// while [`Events::is_active`]; call [`Events::end`] if the camera's
    /// event channel drops (the hub subscribes again).
    async fn subscribe(&self, _events: Events) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("events".into()))
    }

    /// The camera was removed (or the driver is shutting down).
    async fn close(&self) {}
}

/// Where a camera reports what it sees, for one subscription.
#[derive(Clone)]
pub struct Events {
    camera: String,
    out: mpsc::UnboundedSender<String>,
    active: Arc<watch::Sender<bool>>,
}

impl Events {
    pub fn camera(&self) -> &str {
        &self.camera
    }

    /// False once the hub subscribed again, closed the camera, or shut the
    /// driver down: stop reporting.
    pub fn is_active(&self) -> bool {
        *self.active.borrow()
    }

    /// Resolves when the subscription is no longer active.
    pub async fn ended(&self) {
        let mut rx = self.active.subscribe();
        let _ = rx.wait_for(|on| !*on).await;
    }

    /// Every detection active now (none = all clear). False when the
    /// subscription has ended.
    pub fn detections(&self, active: impl IntoIterator<Item = Detection>) -> bool {
        let active: BTreeSet<Detection> = active.into_iter().collect();
        let params = protocol::EventParams::new(&self.camera, &active);
        self.notify(methods::EVENT, serde_json::to_value(params).expect("serializable"))
    }

    /// Privacy mode switched (also from another app).
    pub fn privacy(&self, on: bool) -> bool {
        let params = protocol::PrivacyParams {
            camera: self.camera.clone(),
            on,
        };
        self.notify(methods::PRIVACY_CHANGED, serde_json::to_value(params).expect("serializable"))
    }

    /// The camera's event channel dropped: the hub will subscribe again.
    pub fn end(&self, reason: &str) {
        let params = protocol::EventsEndedParams {
            camera: self.camera.clone(),
            reason: Some(reason.into()),
        };
        self.notify(methods::EVENTS_ENDED, serde_json::to_value(params).expect("serializable"));
        self.active.send_replace(false);
    }

    fn notify(&self, method: &str, params: Value) -> bool {
        self.is_active() && self.out.send(Message::notification(method, params).to_line()).is_ok()
    }
}

/// Serve the protocol over stdin and stdout until the hub shuts the driver
/// down or closes stdin.
pub async fn run<D: Driver>(driver: D) -> std::io::Result<()> {
    serve(driver, tokio::io::stdin(), tokio::io::stdout()).await
}

/// [`run`] over any pair of streams (tests).
pub async fn serve<D, R, W>(driver: D, input: R, output: W) -> std::io::Result<()>
where
    D: Driver,
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (out, mut lines) = mpsc::unbounded_channel::<String>();
    let (stop_writer, mut stopped) = oneshot::channel::<()>();
    let writer = tokio::spawn(async move {
        let mut w = output;
        loop {
            let line = tokio::select! {
                biased;
                line = lines.recv() => match line {
                    Some(l) => l,
                    None => break,
                },
                _ = &mut stopped => {
                    // Whatever was answered before the end still goes out.
                    while let Ok(l) = lines.try_recv() {
                        w.write_all(l.as_bytes()).await?;
                        w.write_all(b"\n").await?;
                    }
                    break;
                }
            };
            w.write_all(line.as_bytes()).await?;
            w.write_all(b"\n").await?;
            w.flush().await?;
        }
        w.flush().await
    });

    let server = Arc::new(Server {
        driver: Arc::new(driver),
        cameras: Mutex::new(HashMap::new()),
        out: out.clone(),
    });
    let mut input = BufReader::new(input);
    let mut tasks = tokio::task::JoinSet::new();
    let result = loop {
        while tasks.try_join_next().is_some() {}
        let text = match protocol::read_line(&mut input, protocol::MAX_LINE).await {
            Err(e) => break Err(e),
            Ok(Line::Eof) => break Ok(()),
            Ok(Line::TooLong) => {
                server.respond(Value::Null, Err(RpcError::new(codes::INVALID_REQUEST, "message too long")));
                continue;
            }
            Ok(Line::Text(t)) if t.trim().is_empty() => continue,
            Ok(Line::Text(t)) => t,
        };
        match Message::parse(&text) {
            Err(e) => server.respond(Value::Null, Err(RpcError::new(codes::PARSE_ERROR, e))),
            Ok((Message::Request { id, method, .. }, _)) if method == methods::SHUTDOWN => {
                let _ = tokio::time::timeout(Duration::from_secs(2), async { while tasks.join_next().await.is_some() {} }).await;
                server.close_all().await;
                server.respond(id, Ok(protocol::empty()));
                break Ok(());
            }
            Ok((Message::Request { id, method, params }, _)) => {
                let s = Arc::clone(&server);
                tasks.spawn(async move {
                    // A panic in driver code still gets an answer.
                    let s2 = Arc::clone(&s);
                    let outcome = match tokio::spawn(async move { s2.handle(&method, params).await }).await {
                        Ok(o) => o,
                        Err(_) => Err(RpcError::new(codes::INTERNAL_ERROR, "the driver failed handling this request")),
                    };
                    s.respond(id, outcome);
                });
            }
            // The hub sends no notifications in protocol 1; stray responses are ignored.
            Ok(_) => {}
        }
    };
    tasks.abort_all();
    server.close_all().await;
    drop(out);
    let _ = stop_writer.send(());
    match writer.await {
        Ok(Ok(())) => result,
        Ok(Err(e)) => result.and(Err(e)),
        Err(e) => result.and(Err(std::io::Error::other(e))),
    }
}

struct Slot {
    camera: Arc<dyn Camera>,
    events: Option<Arc<watch::Sender<bool>>>,
}

struct Server<D> {
    driver: Arc<D>,
    cameras: Mutex<HashMap<String, Slot>>,
    out: mpsc::UnboundedSender<String>,
}

fn params<T: DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    serde_json::from_value(v).map_err(RpcError::invalid_params)
}

fn to_value<T: serde::Serialize>(v: T) -> Result<Value, RpcError> {
    serde_json::to_value(v).map_err(|e| RpcError::new(codes::INTERNAL_ERROR, e.to_string()))
}

fn non_empty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

impl<D: Driver> Server<D> {
    fn respond(&self, id: Value, outcome: Result<Value, RpcError>) {
        let _ = self.out.send(Message::Response { id, outcome }.to_line());
    }

    fn camera(&self, handle: &str) -> Result<Arc<dyn Camera>, RpcError> {
        self.cameras
            .lock()
            .expect("poisoned")
            .get(handle)
            .map(|s| Arc::clone(&s.camera))
            .ok_or_else(|| RpcError::unknown_camera(handle))
    }

    async fn insert(&self, handle: String, camera: Arc<dyn Camera>) {
        let old = self.cameras.lock().expect("poisoned").insert(handle, Slot { camera, events: None });
        if let Some(old) = old {
            Self::release(old).await;
        }
    }

    async fn release(slot: Slot) {
        if let Some(ev) = slot.events {
            ev.send_replace(false);
        }
        slot.camera.close().await;
    }

    async fn close_all(&self) {
        let slots: Vec<Slot> = self.cameras.lock().expect("poisoned").drain().map(|(_, s)| s).collect();
        for s in slots {
            Self::release(s).await;
        }
    }

    /// A new subscription for `handle`; the previous one ends.
    fn subscription(&self, handle: &str) -> Result<(Arc<dyn Camera>, Events), RpcError> {
        let mut cams = self.cameras.lock().expect("poisoned");
        let slot = cams.get_mut(handle).ok_or_else(|| RpcError::unknown_camera(handle))?;
        let active = Arc::new(watch::Sender::new(true));
        if let Some(old) = slot.events.replace(Arc::clone(&active)) {
            old.send_replace(false);
        }
        Ok((
            Arc::clone(&slot.camera),
            Events {
                camera: handle.to_string(),
                out: self.out.clone(),
                active,
            },
        ))
    }

    async fn handle(&self, method: &str, p: Value) -> Result<Value, RpcError> {
        use protocol::*;
        match method {
            methods::INITIALIZE => {
                let _: InitializeParams = params(p)?;
                let a = self.driver.about();
                to_value(InitializeResult {
                    protocol: PROTOCOL,
                    brand: a.brand,
                    name: a.name,
                    discovery_port: a.discovery_port,
                    version: a.version,
                })
            }
            methods::DISCOVER => {
                let found = self.driver.discover().await?;
                to_value(DiscoverResult {
                    devices: found
                        .into_iter()
                        .map(|d| DiscoveredCamera {
                            host: d.host,
                            name: d.name,
                            model: d.model,
                        })
                        .collect(),
                })
            }
            methods::PROBE => {
                let p: ProbeParams = params(p)?;
                to_value(ProbeResult {
                    matches: self.driver.probe(&p.host).await,
                })
            }
            methods::CONNECT => {
                let p: ConnectParams = params(p)?;
                let (camera, info) = self
                    .driver
                    .connect(Connect {
                        host: p.host,
                        username: p.username,
                        password: p.password,
                        options: p.options,
                    })
                    .await?;
                self.insert(p.camera, camera).await;
                to_value(info)
            }
            methods::RESTORE => {
                let p: RestoreParams = params(p)?;
                let camera = self
                    .driver
                    .restore(Restore {
                        host: p.host,
                        username: p.username,
                        password: p.password,
                        extra: p.extra,
                    })
                    .await?;
                self.insert(p.camera, camera).await;
                Ok(empty())
            }
            methods::STREAM_SOURCE => {
                let p: StreamParams = params(p)?;
                let s = self.camera(&p.camera)?.stream_source(p.stream).await?;
                to_value(StreamSourceResult {
                    url: s.url,
                    username: non_empty(s.username),
                    password: non_empty(s.password),
                })
            }
            methods::SNAPSHOT => {
                let p: StreamParams = params(p)?;
                let jpeg = self.camera(&p.camera)?.snapshot(p.stream).await?;
                to_value(SnapshotResult {
                    jpeg: base64::engine::general_purpose::STANDARD.encode(jpeg),
                })
            }
            methods::PTZ => {
                let p: PtzParams = params(p)?;
                self.camera(&p.camera)?.ptz(&p.request).await?;
                Ok(empty())
            }
            methods::SIREN => {
                let p: SirenParams = params(p)?;
                self.camera(&p.camera)?.siren(p.on, p.duration_seconds).await?;
                Ok(empty())
            }
            methods::PRIVACY => {
                let p: CameraParams = params(p)?;
                to_value(OnResult {
                    on: self.camera(&p.camera)?.privacy().await?,
                })
            }
            methods::SET_PRIVACY => {
                let p: PrivacyParams = params(p)?;
                to_value(OnResult {
                    on: self.camera(&p.camera)?.set_privacy(p.on).await?,
                })
            }
            methods::LIGHT => {
                let p: CameraParams = params(p)?;
                to_value(self.camera(&p.camera)?.light().await?)
            }
            methods::SET_LIGHT => {
                let p: SetLightParams = params(p)?;
                to_value(self.camera(&p.camera)?.set_light(&p.request).await?)
            }
            methods::SUBSCRIBE => {
                let p: CameraParams = params(p)?;
                let (camera, events) = self.subscription(&p.camera)?;
                match camera.subscribe(events.clone()).await {
                    Ok(()) => Ok(empty()),
                    Err(e) => {
                        events.active.send_replace(false);
                        Err(e.into())
                    }
                }
            }
            methods::CLOSE => {
                let p: CameraParams = params(p)?;
                let slot = self.cameras.lock().expect("poisoned").remove(&p.camera);
                if let Some(slot) = slot {
                    Self::release(slot).await;
                }
                Ok(empty())
            }
            other => Err(RpcError::method_not_found(other)),
        }
    }
}

#[cfg(test)]
mod tests;
