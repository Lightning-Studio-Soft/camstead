//! `MatterFactory` and `MatterCamera`: the hub's driver for Matter cameras
//! (ADR 0063).
//!
//! Adding: the camera is already in the owner's other ecosystem (Apple
//! Home, Google Home, SmartThings, Alexa); the owner shares it from there,
//! which opens a commissioning window with a new code, and types that code
//! (or scans its QR) in Camstead: `matterCode` (or the password field).
//! The hub commissions it onto its own fabric as one more admin; the other
//! ecosystem keeps it. The address is the one typed, else the hub finds it
//! by the code's discriminator over mDNS ([`DriverFactory::locate`]).
//!
//! What a camera keeps: its endpoints in `extra`, and as its password the
//! [`Login`] (the hub's fabric, the camera's node ID and its index for the
//! hub's fabric), handed to the hub through `extra[KEEP_AS_PASSWORD]`. The
//! setup code is never kept.
//!
//! Removing it here removes the hub's fabric from the camera (`forget`).

use std::collections::{BTreeSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::api::{Capabilities, Detection, PtzRequest, StreamId, StreamInfo};
use camstead_core::driver::{
    CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, KEEP_AS_PASSWORD, StreamSource,
};
use camstead_core::frames::FrameSource;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::{info, warn};

use crate::code::SetupCode;
use crate::discover;
use crate::events::{self, Tracker};
use crate::fabric::{Fabric, Login, random_node_id};
use crate::live::{Live, MatterFrames};
use crate::node::{Node, NodeError};
use crate::ops::{self, Described, FEATURE_AUDIO, FEATURE_SNAPSHOT};
use crate::peer::{self, Callee};

pub const BRAND: &str = "matter";

/// Matter's operational port.
pub const MATTER_PORT: u16 = 5540;

/// How the driver runs.
#[derive(Debug, Clone)]
pub struct Options {
    /// The port cameras answer on unless an address names one.
    pub port: u16,
    /// How often events are read.
    pub poll_every: Duration,
    /// How long a WebRTC session outlives its last viewer.
    pub linger: Duration,
    /// How long the first picture may take (under the engine's 20 s).
    pub first_frame: Duration,
    /// How long an mDNS search waits for answers.
    pub search: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            port: MATTER_PORT,
            poll_every: Duration::from_secs(1),
            linger: Duration::from_secs(10),
            first_frame: Duration::from_secs(15),
            search: Duration::from_secs(3),
        }
    }
}

pub struct MatterFactory {
    opts: Options,
    node: Mutex<Option<Node>>,
    /// Fabrics the hub runs (its own; any a camera moved from Phone only
    /// brought), the first one for new cameras.
    fabrics: Mutex<Vec<Fabric>>,
}

impl Default for MatterFactory {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

fn node_error(e: NodeError) -> DriverError {
    match e {
        NodeError::Unreachable(m) => DriverError::Offline(m),
        NodeError::Refused(_) => DriverError::AuthFailed,
        NodeError::Failed(m) => DriverError::Other(m),
        NodeError::Stopped => DriverError::Other("the hub's Matter node stopped".into()),
    }
}

impl MatterFactory {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            node: Mutex::new(None),
            fabrics: Mutex::new(Vec::new()),
        }
    }

    /// The hub's Matter node, started on first use.
    fn node(&self) -> Result<Node, DriverError> {
        let mut n = self.node.lock().expect("poisoned");
        if let Some(node) = n.as_ref() {
            return Ok(node.clone());
        }
        let node = Node::start().map_err(node_error)?;
        *n = Some(node.clone());
        Ok(node)
    }

    fn remember(&self, fabric: &Fabric) {
        let mut f = self.fabrics.lock().expect("poisoned");
        if !f.iter().any(|x| x.fabric_id == fabric.fabric_id) {
            f.push(fabric.clone());
        }
    }

    /// The fabric new cameras join: the hub's, made on the first add.
    async fn fabric(&self, node: &Node) -> Result<Fabric, DriverError> {
        if let Some(f) = self.fabrics.lock().expect("poisoned").first().cloned() {
            return Ok(f);
        }
        let fabric = node
            .call(|ctx| Box::pin(async move { Fabric::create(ctx.crypto) }))
            .await
            .map_err(node_error)?
            .map_err(|e| DriverError::Other(e.to_string()))?;
        info!(fabric = %format_args!("{:016X}", fabric.fabric_id), "the hub made its Matter fabric");
        self.remember(&fabric);
        Ok(self.fabrics.lock().expect("poisoned").first().cloned().unwrap_or(fabric))
    }

    /// `host` (`a.b.c.d`, `a.b.c.d:port`, `[v6]:port` or a name) as an address.
    async fn address(&self, host: &str) -> Result<SocketAddr, DriverError> {
        let host = host.trim();
        if let Ok(a) = host.parse::<SocketAddr>() {
            return Ok(a);
        }
        if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            return Ok(SocketAddr::new(ip, self.opts.port));
        }
        let (name, port) = match host.rsplit_once(':') {
            Some((n, p)) if p.parse::<u16>().is_ok() => (n.to_string(), p.parse().unwrap_or(self.opts.port)),
            _ => (host.to_string(), self.opts.port),
        };
        tokio::net::lookup_host((name.as_str(), port))
            .await
            .ok()
            .and_then(|mut a| a.find(SocketAddr::is_ipv4))
            .ok_or_else(|| DriverError::Offline(format!("{name} doesn't resolve")))
    }

    fn camera(&self, host: &str, addr: SocketAddr, login: Login, saved: Saved) -> Result<MatterCamera, DriverError> {
        let node = self.node()?;
        self.remember(&login.fabric);
        let callee = Callee {
            node: node.clone(),
            fabric: login.fabric.clone(),
            camera: login.node,
            endpoint: saved.endpoint,
            addr,
            first_frame: self.opts.first_frame,
        };
        let live = Live::new(
            format!("matter/{:016X}", login.node),
            self.opts.linger,
            self.opts.first_frame,
            move || {
                let callee = callee.clone();
                Box::pin(async move { peer::start(&callee).await })
            },
        );
        let frames = MatterFrames::new(live.clone());
        Ok(MatterCamera {
            host: host.to_string(),
            addr,
            login,
            saved,
            node,
            live,
            frames,
            poll_every: self.opts.poll_every,
        })
    }

    /// The setup code the owner typed: `matterCode`, else the password.
    fn code(req: &ConnectRequest) -> Result<SetupCode, DriverError> {
        let text = req.options["matterCode"]
            .as_str()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or(&req.password);
        SetupCode::parse(text).map_err(|e| DriverError::InvalidSetting(e.to_string()))
    }
}

/// What a camera keeps (`DriverInfo::extra`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saved {
    endpoint: u16,
    switches: Vec<u16>,
    occupancy: Vec<u16>,
    zones: bool,
    features: u32,
    vendor_id: Option<u16>,
    product_id: Option<u16>,
}

impl Saved {
    fn of(d: &Described) -> Option<Self> {
        Some(Self {
            endpoint: d.camera?,
            switches: d.switches.clone(),
            occupancy: d.occupancy.clone(),
            zones: d.zones,
            features: d.features,
            vendor_id: d.vendor_id,
            product_id: d.product_id,
        })
    }

    fn to_json(&self, login: &Login) -> Value {
        json!({
            "node": format!("{:016X}", login.node),
            "fabric": format!("{:016X}", login.fabric.fabric_id),
            "endpoint": self.endpoint,
            "switches": self.switches,
            "occupancy": self.occupancy,
            "zones": self.zones,
            "features": self.features,
            "vendorId": self.vendor_id,
            "productId": self.product_id,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let list = |k: &str| -> Vec<u16> {
            v[k].as_array()
                .map(|a| a.iter().filter_map(|x| x.as_u64().and_then(|n| u16::try_from(n).ok())).collect())
                .unwrap_or_default()
        };
        Some(Self {
            endpoint: u16::try_from(v["endpoint"].as_u64()?).ok()?,
            switches: list("switches"),
            occupancy: list("occupancy"),
            zones: v["zones"].as_bool().unwrap_or(false),
            features: v["features"].as_u64().and_then(|f| u32::try_from(f).ok()).unwrap_or(0),
            vendor_id: v["vendorId"].as_u64().and_then(|n| u16::try_from(n).ok()),
            product_id: v["productId"].as_u64().and_then(|n| u16::try_from(n).ok()),
        })
    }

    fn capabilities(&self) -> Capabilities {
        let mut detections = Vec::new();
        if self.zones || !self.occupancy.is_empty() {
            detections.push(Detection::Motion);
        }
        if !self.switches.is_empty() {
            detections.push(Detection::Visitor);
        }
        Capabilities {
            snapshot: self.features & FEATURE_SNAPSHOT != 0,
            audio: self.features & FEATURE_AUDIO != 0,
            detections,
            ..Capabilities::default()
        }
    }
}

fn streams() -> Vec<StreamInfo> {
    // One WebRTC session serves both: the camera picks its live-view stream.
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

fn info_of(d: &Described, saved: &Saved, login: &Login) -> DriverInfo {
    let model = match (&d.vendor, &d.product) {
        (Some(v), Some(p)) if !p.starts_with(v.as_str()) => Some(format!("{v} {p}")),
        (_, Some(p)) => Some(p.clone()),
        (Some(v), None) => Some(v.clone()),
        _ => None,
    };
    DriverInfo {
        name: d
            .label
            .clone()
            .or_else(|| d.product.clone())
            .unwrap_or_else(|| "Matter camera".into()),
        model,
        firmware: d.firmware.clone(),
        serial: d.serial.clone().or_else(|| d.unique_id.clone()),
        capabilities: saved.capabilities(),
        streams: streams(),
        channel: None,
        extra: saved.to_json(login),
        factory_login: false,
    }
}

#[async_trait]
impl DriverFactory for MatterFactory {
    fn brand(&self) -> &str {
        BRAND
    }

    async fn locate(&self, options: &Value, lan: &[IpAddr]) -> Result<Option<String>, DriverError> {
        let Some(text) = options["matterCode"].as_str() else {
            return Ok(None);
        };
        let code = SetupCode::parse(text).map_err(|e| DriverError::InvalidSetting(e.to_string()))?;
        let found = discover::commissionable(code.discriminator, lan, self.opts.search).await;
        let Some(f) = found.into_iter().find(|f| f.window.unwrap_or(0) > 0) else {
            return Err(DriverError::Offline(
                "no Matter camera with this code is waiting on the home network; share it again from its app".into(),
            ));
        };
        info!(addr = %f.addr, "a Matter camera waiting to be added answered");
        Ok(Some(if f.addr.port() == self.opts.port {
            f.addr.ip().to_string()
        } else {
            f.addr.to_string()
        }))
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        if req.host.trim().is_empty() {
            return Err(DriverError::InvalidSetting("the camera's address is needed".into()));
        }
        let addr = self.address(&req.host).await?;
        let node = self.node()?;
        // A camera moved from Phone only brings its kept login: no new code.
        let login = match Login::decode(&req.password) {
            Some(login) => login,
            None => {
                let code = Self::code(req)?;
                let fabric = self.fabric(&node).await?;
                let camera = random_node_id(rand::random);
                info!(%addr, "commissioning a Matter camera");
                let unreachable = |e| match e {
                    NodeError::Unreachable(_) => DriverError::Offline(format!(
                        "no Matter camera answered at {addr}; share it again from its app and check the address"
                    )),
                    e => node_error(e),
                };
                // PASE on a node of its own, which goes with it (rs-matter
                // 0.4.1 would reuse a finished PASE session for the next
                // camera at this address); CASE on the hub's.
                let pase = Node::start().map_err(node_error)?;
                let f = fabric.clone();
                let joined = pase
                    .call(move |ctx| Box::pin(async move { ops::commission_pase(ctx, &f, addr, code.passcode, camera).await }))
                    .await
                    .and_then(|r| r)
                    .map_err(unreachable)?;
                drop(pase);
                let f = fabric.clone();
                let index = node
                    .call(move |ctx| Box::pin(async move { ops::commission_case(ctx, &f, addr, joined).await }))
                    .await
                    .and_then(|r| r)
                    .map_err(unreachable)?;
                Login {
                    fabric,
                    node: camera,
                    index,
                }
            }
        };
        let (fabric, camera) = (login.fabric.clone(), login.node);
        let described = node
            .call(move |ctx| {
                Box::pin(async move {
                    let i = ops::prepare(ctx, &fabric, camera, addr)?;
                    ops::describe(ctx, i, camera).await
                })
            })
            .await
            .and_then(|r| r)
            .map_err(node_error)?;
        let Some(saved) = Saved::of(&described) else {
            // Not a camera: the hub leaves it again.
            let (fabric, index) = (login.fabric.clone(), login.index);
            let _ = node
                .call(move |ctx| {
                    Box::pin(async move {
                        let i = ops::prepare(ctx, &fabric, camera, addr)?;
                        ops::remove_fabric(ctx, i, camera, index).await
                    })
                })
                .await;
            return Err(DriverError::Unsupported("this Matter device has no camera".into()));
        };
        let mut info = info_of(&described, &saved, &login);
        info.extra[KEEP_AS_PASSWORD] = json!(login.encode());
        info!(%addr, model = ?info.model, node = %format_args!("{camera:016X}"), "Matter camera added");
        let camera = self.camera(req.host.trim(), addr, login, saved)?;
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, _username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let saved = Saved::from_json(extra).ok_or_else(|| DriverError::InvalidSetting("Matter details missing".into()))?;
        let login = Login::decode(password).ok_or(DriverError::AuthFailed)?;
        let addr = match host.parse::<SocketAddr>() {
            Ok(a) => a,
            Err(_) => SocketAddr::new(
                host.trim_matches(['[', ']'])
                    .parse::<IpAddr>()
                    .map_err(|_| DriverError::InvalidSetting("the camera's address".into()))?,
                self.opts.port,
            ),
        };
        Ok(Arc::new(self.camera(host, addr, login, saved)?))
    }
}

/// One Matter camera.
pub struct MatterCamera {
    host: String,
    addr: SocketAddr,
    login: Login,
    saved: Saved,
    node: Node,
    live: Live,
    frames: Arc<MatterFrames>,
    poll_every: Duration,
}

impl MatterCamera {
    /// The camera's live sessions (tests).
    pub fn live(&self) -> &Live {
        &self.live
    }

    async fn job<T, F>(&self, f: F) -> Result<T, DriverError>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(&'a crate::node::Ctx<'a>, std::num::NonZeroU8) -> futures::future::LocalBoxFuture<'a, Result<T, NodeError>>
            + Send
            + 'static,
    {
        let (fabric, camera, addr) = (self.login.fabric.clone(), self.login.node, self.addr);
        self.node
            .call(move |ctx| {
                Box::pin(async move {
                    let i = ops::prepare(ctx, &fabric, camera, addr)?;
                    f(ctx, i).await
                })
            })
            .await
            .and_then(|r| r)
            .map_err(node_error)
    }
}

#[async_trait]
impl CameraDriver for MatterCamera {
    fn host(&self) -> &str {
        &self.host
    }

    /// `matter://<host>/<stream>`: the engine opens it through
    /// [`Self::frame_source`].
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        MatterFrames::link(&self.host, stream)
    }

    fn frame_source(&self) -> Option<Arc<dyn FrameSource>> {
        Some(Arc::clone(&self.frames) as Arc<dyn FrameSource>)
    }

    /// A WebRTC session only while someone watches or records.
    fn on_demand(&self) -> bool {
        true
    }

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let camera = self.login.node;
        let d = self.job(move |ctx, i| Box::pin(ops::describe(ctx, i, camera))).await?;
        let saved = Saved::of(&d).unwrap_or_else(|| self.saved.clone());
        Ok(Some(info_of(&d, &saved, &self.login)))
    }

    async fn snapshot(&self, stream: StreamId) -> Result<Bytes, DriverError> {
        if self.saved.features & FEATURE_SNAPSHOT == 0 {
            return Err(DriverError::Unsupported("this Matter camera takes no snapshots".into()));
        }
        let (camera, endpoint) = (self.login.node, self.saved.endpoint);
        let (w, h) = match stream {
            StreamId::Main => (1920, 1080),
            StreamId::Sub => (640, 360),
        };
        let jpeg = self
            .job(move |ctx, i| Box::pin(ops::capture_snapshot(ctx, i, camera, endpoint, w, h)))
            .await?;
        Ok(Bytes::from(jpeg))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("pan and tilt on Matter cameras".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Matter cameras have no siren here".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let paths = events::paths(
            Some(self.saved.endpoint),
            self.saved.zones,
            &self.saved.switches,
            &self.saved.occupancy,
        );
        let camera = self.login.node;
        // The first read only marks what's there (and says the camera answers).
        let p = paths.clone();
        let seen = if paths.is_empty() {
            // Nothing to watch: a read of its identity says it answers.
            self.job(move |ctx, i| Box::pin(async move { ops::describe(ctx, i, camera).await.map(|_| 0u64) }))
                .await?
        } else {
            self.job(move |ctx, i| {
                Box::pin(async move {
                    ops::read_events(ctx, i, camera, &p, 0)
                        .await
                        .map(|e| e.iter().map(|e| e.number).max().unwrap_or(0))
                })
            })
            .await?
        };
        let watch = Watch {
            node: self.node.clone(),
            fabric: self.login.fabric.clone(),
            camera,
            addr: self.addr,
            paths,
            next: seen + 1,
            tracker: Tracker::default(),
            pending: VecDeque::new(),
            tick: tokio::time::interval(self.poll_every),
            started: false,
            failures: 0,
        };
        Ok(futures::stream::unfold(watch, |mut w| async move { w.next().await.map(|e| (e, w)) }).boxed())
    }

    async fn forget(&self) {
        // The camera hears EndSession before the hub leaves its fabric.
        self.live.stop_and_wait(Duration::from_secs(5)).await;
        let (camera, index) = (self.login.node, self.login.index);
        match self.job(move |ctx, i| Box::pin(ops::remove_fabric(ctx, i, camera, index))).await {
            Ok(()) => info!(node = %format_args!("{camera:016X}"), "the hub's fabric left the Matter camera"),
            Err(e) => warn!(
                node = %format_args!("{camera:016X}"),
                "the hub's fabric couldn't be removed from the camera ({e}); remove Camstead in its other app"
            ),
        }
    }

    async fn close(&self) {
        self.live.stop();
    }
}

/// A camera's event stream: a read every `tick`.
struct Watch {
    node: Node,
    fabric: Fabric,
    camera: u64,
    addr: SocketAddr,
    paths: Vec<(u16, u32)>,
    next: u64,
    tracker: Tracker,
    /// Detections a read passed through, not said yet.
    pending: VecDeque<BTreeSet<Detection>>,
    tick: tokio::time::Interval,
    started: bool,
    failures: u32,
}

impl Watch {
    async fn next(&mut self) -> Option<DriverEvent> {
        if !self.started {
            self.started = true;
            return Some(DriverEvent::Detections(BTreeSet::new()));
        }
        if let Some(s) = self.pending.pop_front() {
            return Some(DriverEvent::Detections(s));
        }
        loop {
            self.tick.tick().await;
            if self.paths.is_empty() {
                continue;
            }
            let (fabric, camera, addr, paths, from) = (self.fabric.clone(), self.camera, self.addr, self.paths.clone(), self.next);
            let read = self
                .node
                .call(move |ctx| {
                    Box::pin(async move {
                        let i = ops::prepare(ctx, &fabric, camera, addr)?;
                        ops::read_events(ctx, i, camera, &paths, from).await
                    })
                })
                .await
                .and_then(|r| r);
            let now = Instant::now();
            let mut fresh = Vec::new();
            match read {
                Ok(list) => {
                    self.failures = 0;
                    for e in list {
                        if e.number >= self.next {
                            self.next = e.number + 1;
                            fresh.push(e);
                        }
                    }
                }
                Err(e) => {
                    self.failures += 1;
                    // Two misses in a row: the stream ends; the hub subscribes again.
                    if self.failures >= 2 {
                        warn!(node = %format_args!("{:016X}", self.camera), "the Matter camera's events stopped: {e}");
                        return None;
                    }
                }
            }
            // A start and its end in one read are both said, in order.
            self.pending.extend(self.tracker.states(&fresh, now));
            if let Some(s) = self.pending.pop_front() {
                return Some(DriverEvent::Detections(s));
            }
        }
    }
}
