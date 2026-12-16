//! External camera drivers (`contracts/driver-protocol.md`, ADR 0021): a
//! brand supported by a separate program, in any language. The hub starts
//! it as a child process and talks JSON-RPC over its stdin and stdout;
//! [`ExtFactory`] and [`ExtCamera`] make it look like any built-in driver.
//!
//! - The hub picks each camera's handle, so a restarted driver gets the same
//!   handles back through `restore`.
//! - A driver that exits (or hangs) is started again with backoff, and its
//!   cameras are restored. Meanwhile their calls fail as offline and their
//!   event streams end, so the hub shows them reconnecting.
//! - Stream addresses are asked once a camera connects and after each
//!   restore; the URL is kept with the camera (`extra.streams`), so streams
//!   start at once after a hub restart. Stream passwords aren't stored.
//! - Camera passwords are redacted from the driver's log lines and error
//!   messages.
//!
//! The process and its JSON-RPC connection, the call time limits and the
//! stream address check are the driver SDK's `client` (Apache-2.0, shared
//! with the test kit), re-exported here as before.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine;
use camstead_core::api::{Capabilities, LightRequest, LightState, PtzRequest, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, Discovered, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_driver_sdk::protocol::{self, CameraInfo, ErrorKind, methods};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};

/// The driver process and its connection (the SDK's `client`).
pub use camstead_driver_sdk::client as rpc;
/// How long each call may take.
pub use camstead_driver_sdk::client::timeouts;
pub use rpc::{CallError, Conn, DriverCommand, Process, Warning, check_stream_url};

/// Waits between restarts of a driver that keeps stopping; one that ran a
/// minute starts again from the first.
const BACKOFF: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];
const STABLE_AFTER: Duration = Duration::from_secs(60);

/// Why a driver didn't start.
#[derive(Debug, Clone, PartialEq)]
pub enum StartError {
    /// The program couldn't be run.
    Spawn(String),
    /// It didn't answer `initialize` properly.
    Handshake(String),
    /// It speaks another protocol version.
    Protocol(u32),
    /// Its brand id isn't valid, or another driver has it.
    Brand(String),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::Spawn(e) => write!(f, "can't run it: {e}"),
            StartError::Handshake(e) => write!(f, "no valid answer to initialize: {e}"),
            StartError::Protocol(v) => write!(f, "it speaks driver protocol {v}; this hub speaks {}", protocol::PROTOCOL),
            StartError::Brand(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for StartError {}

/// A brand served by an external driver process.
pub struct ExtFactory {
    shared: Arc<Shared>,
}

struct Shared {
    cmd: DriverCommand,
    about: protocol::InitializeResult,
    conn: watch::Sender<Option<Arc<Conn>>>,
    /// Every live camera by handle, to restore after a restart.
    cameras: Mutex<HashMap<String, Weak<CamState>>>,
    /// Event subscriptions by handle.
    subs: Mutex<HashMap<String, mpsc::UnboundedSender<DriverEvent>>>,
    secrets: Secrets,
    stopping: AtomicBool,
    restarts: AtomicU32,
}

/// Passwords the hub gave the driver: never in a log line or an error.
#[derive(Clone, Default)]
struct Secrets(Arc<Mutex<Vec<String>>>);

impl Secrets {
    fn add(&self, s: &str) {
        // Very short "passwords" would redact half the log.
        if s.len() >= 3 {
            let mut v = self.0.lock().expect("poisoned");
            if !v.iter().any(|x| x == s) {
                v.push(s.to_string());
            }
        }
    }

    /// `text` without secrets or control characters, at most `max` chars.
    fn clean(&self, text: &str, max: usize) -> String {
        let mut t: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        for s in self.0.lock().expect("poisoned").iter() {
            t = t.replace(s.as_str(), "<redacted>");
        }
        if t.chars().count() > max {
            t = t.chars().take(max).collect::<String>() + "…";
        }
        t
    }
}

fn hub_name() -> String {
    format!("camstead-hub {}", env!("CARGO_PKG_VERSION"))
}

/// Starts the driver and shakes hands.
async fn launch(
    cmd: &DriverCommand,
    secrets: &Secrets,
    label: &Arc<OnceLock<String>>,
) -> Result<(Process, protocol::InitializeResult), StartError> {
    let fallback = cmd.short_name();
    let (s, l) = (secrets.clone(), Arc::clone(label));
    let sink: rpc::StderrSink = Arc::new(move |line: &str| {
        let name = l.get().map(String::as_str).unwrap_or(&fallback);
        info!(target: "camstead_extdriver::log", driver = %name, "{}", s.clean(line, 1000));
    });
    let mut p = Conn::spawn(cmd, sink).map_err(|e| StartError::Spawn(e.to_string()))?;
    let params = serde_json::to_value(protocol::InitializeParams {
        protocol: protocol::PROTOCOL,
        hub: hub_name(),
    })
    .expect("serializable");
    let answer = p.conn.call(methods::INITIALIZE, params, timeouts::INITIALIZE).await;
    let fail = |p: &mut Process| {
        let _ = p.child.start_kill();
    };
    let about = match answer {
        Ok(v) => serde_json::from_value::<protocol::InitializeResult>(v).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let about = match about {
        Ok(a) => a,
        Err(e) => {
            fail(&mut p);
            return Err(StartError::Handshake(e));
        }
    };
    if about.protocol != protocol::PROTOCOL {
        fail(&mut p);
        return Err(StartError::Protocol(about.protocol));
    }
    if !protocol::valid_brand(&about.brand) {
        fail(&mut p);
        return Err(StartError::Brand(format!(
            "brand {:?} isn't valid (2-32 lowercase letters, digits, - and _)",
            about.brand
        )));
    }
    let _ = label.set(about.brand.clone());
    Ok((p, about))
}

impl ExtFactory {
    /// Starts the driver; `taken` are the brands already in use (built-in
    /// drivers and drivers started before).
    pub async fn start(cmd: DriverCommand, taken: &[&str]) -> Result<Arc<ExtFactory>, StartError> {
        let secrets = Secrets::default();
        let label = Arc::new(OnceLock::new());
        let (p, about) = launch(&cmd, &secrets, &label).await?;
        if taken.contains(&about.brand.as_str()) {
            let mut child = p.child;
            let _ = child.start_kill();
            return Err(StartError::Brand(format!(
                "brand {:?} is already taken by another driver",
                about.brand
            )));
        }
        info!(driver = %about.brand, name = %about.name, version = ?about.version, program = %cmd.program.display(), "external driver started");
        let shared = Arc::new(Shared {
            cmd,
            about,
            conn: watch::Sender::new(Some(Arc::clone(&p.conn))),
            cameras: Mutex::new(HashMap::new()),
            subs: Mutex::new(HashMap::new()),
            secrets,
            stopping: AtomicBool::new(false),
            restarts: AtomicU32::new(0),
        });
        tokio::spawn(pump(Arc::downgrade(&shared), p.notifications));
        tokio::spawn(supervise(Arc::clone(&shared), label, p.child, p.conn));
        Ok(Arc::new(ExtFactory { shared }))
    }

    /// The driver's display name ("Acme cameras").
    pub fn name(&self) -> &str {
        &self.shared.about.name
    }

    /// The running process, if any (tests, diagnostics).
    pub fn pid(&self) -> Option<u32> {
        self.shared.conn.borrow().as_ref().and_then(|c| c.pid())
    }

    /// How many times the driver was started again.
    pub fn restarts(&self) -> u32 {
        self.shared.restarts.load(Ordering::SeqCst)
    }

    /// Asks the driver to stop and waits a moment for it.
    pub async fn shutdown(&self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        let conn = self.shared.conn.borrow().clone();
        if let Some(conn) = conn {
            let _ = conn.call(methods::SHUTDOWN, protocol::empty(), timeouts::SHUTDOWN).await;
            conn.close_stdin();
            let _ = tokio::time::timeout(timeouts::SHUTDOWN, conn.closed()).await;
        }
    }
}

/// Watches the process; starts it again when it stops.
async fn supervise(shared: Arc<Shared>, label: Arc<OnceLock<String>>, mut child: tokio::process::Child, mut conn: Arc<Conn>) {
    let brand = shared.about.brand.clone();
    let mut started = Instant::now();
    let mut attempt = 0usize;
    loop {
        let mut check = tokio::time::interval(Duration::from_secs(5));
        let status = loop {
            tokio::select! {
                s = child.wait() => break s.ok(),
                _ = conn.closed() => {
                    // Stdout closed: it should be exiting.
                    if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
                        let _ = child.kill().await;
                    }
                    break child.wait().await.ok();
                }
                _ = check.tick() => {
                    if conn.hung() {
                        warn!(driver = %brand, "external driver stopped answering; restarting it");
                        let _ = child.kill().await;
                        break child.wait().await.ok();
                    }
                }
            }
        };
        went_down(&shared, &conn);
        if shared.stopping.load(Ordering::SeqCst) {
            debug!(driver = %brand, "external driver stopped");
            return;
        }
        if started.elapsed() >= STABLE_AFTER {
            attempt = 0;
        }
        loop {
            let wait = BACKOFF[attempt.min(BACKOFF.len() - 1)];
            attempt += 1;
            warn!(driver = %brand, status = ?status, "external driver stopped; starting it again in {} s", wait.as_secs());
            tokio::time::sleep(wait).await;
            if shared.stopping.load(Ordering::SeqCst) {
                return;
            }
            match launch(&shared.cmd, &shared.secrets, &label).await {
                Ok((p, about)) if about.brand == brand => {
                    child = p.child;
                    conn = p.conn;
                    started = Instant::now();
                    shared.conn.send_replace(Some(Arc::clone(&conn)));
                    shared.restarts.fetch_add(1, Ordering::SeqCst);
                    tokio::spawn(pump(Arc::downgrade(&shared), p.notifications));
                    let cams: Vec<Arc<CamState>> = shared
                        .cameras
                        .lock()
                        .expect("poisoned")
                        .values()
                        .filter_map(Weak::upgrade)
                        .collect();
                    info!(driver = %brand, cameras = cams.len(), "external driver started again");
                    for cam in cams {
                        tokio::spawn(restore_camera(Arc::clone(&shared), cam));
                    }
                    break;
                }
                Ok((mut p, about)) => {
                    warn!(driver = %brand, now = %about.brand, "the driver names another brand now; not using it");
                    let _ = p.child.start_kill();
                }
                Err(e) => warn!(driver = %brand, "external driver didn't start: {e}"),
            }
        }
    }
}

/// The process is gone: calls fail, cameras wait for a restore, event
/// streams end (the hub shows the cameras reconnecting).
fn went_down(shared: &Shared, conn: &Arc<Conn>) {
    let current = shared.conn.borrow().clone();
    if current.as_ref().is_some_and(|c| Arc::ptr_eq(c, conn)) {
        shared.conn.send_replace(None);
    }
    for cam in shared.cameras.lock().expect("poisoned").values().filter_map(Weak::upgrade) {
        cam.ready.send_replace(false);
    }
    shared.subs.lock().expect("poisoned").clear();
}

/// Routes the driver's notifications to its cameras' event streams.
async fn pump(shared: Weak<Shared>, mut notes: mpsc::UnboundedReceiver<(String, Value)>) {
    while let Some((method, params)) = notes.recv().await {
        let Some(shared) = shared.upgrade() else { return };
        let camera = params["camera"].as_str().unwrap_or_default().to_string();
        let event = match method.as_str() {
            methods::EVENT => match serde_json::from_value::<protocol::EventParams>(params) {
                Ok(ev) => {
                    let (active, unknown) = ev.parse();
                    if !unknown.is_empty() {
                        debug!(driver = %shared.about.brand, kinds = ?unknown, "detections the hub doesn't know; ignored");
                    }
                    Some(DriverEvent::Detections(active))
                }
                Err(e) => {
                    warn!(driver = %shared.about.brand, "a malformed event: {e}");
                    None
                }
            },
            methods::PRIVACY_CHANGED => params["on"].as_bool().map(DriverEvent::Privacy),
            methods::EVENTS_ENDED => {
                shared.subs.lock().expect("poisoned").remove(&camera);
                None
            }
            other => {
                debug!(driver = %shared.about.brand, method = other, "unknown notification; ignored");
                None
            }
        };
        if let Some(event) = event {
            let mut subs = shared.subs.lock().expect("poisoned");
            if let Some(tx) = subs.get(&camera)
                && tx.send(event).is_err()
            {
                subs.remove(&camera);
            }
        }
    }
}

/// Restores one camera on the current process, retrying while it fails.
async fn restore_camera(shared: Arc<Shared>, cam: Arc<CamState>) {
    let mut attempt = 0usize;
    loop {
        if cam.closed.load(Ordering::SeqCst) {
            return;
        }
        let Some(conn) = shared.conn.borrow().clone() else {
            // Down again: the supervisor restores it after the next start.
            return;
        };
        let params = serde_json::to_value(protocol::RestoreParams {
            camera: cam.handle.clone(),
            host: cam.host.clone(),
            username: cam.username.clone(),
            password: cam.password.clone(),
            extra: cam.driver_extra.clone(),
        })
        .expect("serializable");
        match conn.call(methods::RESTORE, params, timeouts::RESTORE).await {
            Ok(_) => {
                let streams: Vec<StreamId> = {
                    let s = cam.sources.lock().expect("poisoned");
                    if s.is_empty() {
                        vec![StreamId::Sub, StreamId::Main]
                    } else {
                        s.keys().copied().collect()
                    }
                };
                for stream in streams {
                    match fetch_source(&shared, &conn, &cam, stream).await {
                        Ok(src) => {
                            cam.sources.lock().expect("poisoned").insert(stream, src);
                        }
                        Err(e) => debug!(driver = %shared.about.brand, stream = stream.as_str(), "stream address: {e}"),
                    }
                }
                cam.ready.send_replace(true);
                return;
            }
            Err(CallError::Closed) => return,
            Err(e) => {
                let wait = BACKOFF[attempt.min(BACKOFF.len() - 1)] * 2;
                attempt += 1;
                warn!(driver = %shared.about.brand, host = %cam.host, "restoring a camera failed ({}); again in {} s", shared.secrets.clean(&e.to_string(), 300), wait.as_secs());
                tokio::time::sleep(wait).await;
            }
        }
    }
}

/// Asks where a stream is, and checks the answer.
async fn fetch_source(shared: &Shared, conn: &Conn, cam: &CamState, stream: StreamId) -> Result<StreamSource, DriverError> {
    let params = json!({ "camera": cam.handle, "stream": stream });
    let v = conn
        .call(methods::STREAM_SOURCE, params, timeouts::STREAM_SOURCE)
        .await
        .map_err(|e| shared.error(e, methods::STREAM_SOURCE))?;
    let r: protocol::StreamSourceResult =
        serde_json::from_value(v).map_err(|e| DriverError::Other(format!("the driver's stream address is malformed: {e}")))?;
    check_stream_url(&r.url)?;
    if let Some(p) = &r.password {
        shared.secrets.add(p);
    }
    Ok(StreamSource {
        url: r.url,
        username: r.username.filter(|u| !u.is_empty()).unwrap_or_else(|| cam.username.clone()),
        password: r.password.filter(|p| !p.is_empty()).unwrap_or_else(|| cam.password.clone()),
    })
}

impl Shared {
    /// A failed call as the hub's error, without secrets.
    fn error(&self, e: CallError, method: &str) -> DriverError {
        let name = &self.about.name;
        match e {
            CallError::Rpc(e) => match e.to_driver_error() {
                DriverError::Offline(m) => DriverError::Offline(self.secrets.clean(&m, 300)),
                DriverError::Unsupported(m) => DriverError::Unsupported(self.secrets.clean(&m, 300)),
                DriverError::InvalidSetting(m) => DriverError::InvalidSetting(self.secrets.clean(&m, 300)),
                DriverError::Other(m) => DriverError::Other(self.secrets.clean(&m, 300)),
                other => other,
            },
            CallError::Timeout(t) => DriverError::Offline(format!("{name} didn't answer {method} in {} s", t.as_secs())),
            CallError::Closed => DriverError::Offline(format!("the {name} driver isn't running")),
        }
    }

    fn current(&self) -> Result<Arc<Conn>, DriverError> {
        self.conn
            .borrow()
            .clone()
            .ok_or_else(|| DriverError::Offline(format!("the {} driver isn't running", self.about.name)))
    }
}

#[async_trait]
impl DriverFactory for ExtFactory {
    fn brand(&self) -> &str {
        &self.shared.about.brand
    }

    fn discovery_port(&self) -> Option<u16> {
        self.shared.about.discovery_port
    }

    /// The driver searches its own way (protocol 1 sends it no LAN).
    async fn discover(&self, _lan: &[std::net::IpAddr]) -> Vec<Discovered> {
        let Ok(conn) = self.shared.current() else { return Vec::new() };
        let found = match conn.call(methods::DISCOVER, protocol::empty(), timeouts::DISCOVER).await {
            Ok(v) => serde_json::from_value::<protocol::DiscoverResult>(v),
            Err(e) => {
                debug!(driver = %self.shared.about.brand, "discovery: {e}");
                return Vec::new();
            }
        };
        match found {
            Ok(r) => r
                .devices
                .into_iter()
                .filter(|d| !d.host.is_empty() && d.host.len() <= 253 && !d.host.contains(['/', ' ', '@', '?', '#']))
                .map(|d| Discovered {
                    host: d.host,
                    name: d.name.map(|n| self.shared.secrets.clean(&n, 48)),
                    model: d.model.map(|m| self.shared.secrets.clean(&m, 48)),
                    id: None,
                    paired: None,
                })
                .collect(),
            Err(e) => {
                warn!(driver = %self.shared.about.brand, "malformed discovery answer: {e}");
                Vec::new()
            }
        }
    }

    async fn probe(&self, host: &str) -> bool {
        let Ok(conn) = self.shared.current() else { return false };
        match conn.call(methods::PROBE, json!({ "host": host }), timeouts::PROBE).await {
            Ok(v) => v["match"].as_bool().unwrap_or(false),
            Err(_) => false,
        }
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let shared = &self.shared;
        let conn = shared.current()?;
        shared.secrets.add(&req.password);
        let handle = camstead_core::ids::new_id();
        let params = serde_json::to_value(protocol::ConnectParams {
            camera: handle.clone(),
            host: req.host.clone(),
            username: req.username.clone(),
            password: req.password.clone(),
            options: req.options.clone(),
        })
        .expect("serializable");
        let v = conn
            .call(methods::CONNECT, params, timeouts::CONNECT)
            .await
            .map_err(|e| shared.error(e, methods::CONNECT))?;
        let info = match serde_json::from_value::<CameraInfo>(v) {
            Ok(i) if !i.streams.is_empty() => Ok(i),
            Ok(_) => Err(DriverError::Other("the driver gave the camera no streams".into())),
            Err(e) => Err(DriverError::Other(format!("the driver's camera details are malformed: {e}"))),
        };
        let info = match info {
            Ok(i) => i,
            Err(e) => {
                let _ = conn.call(methods::CLOSE, json!({ "camera": handle }), timeouts::CLOSE).await;
                return Err(e);
            }
        };
        let state = Arc::new(CamState {
            handle,
            host: req.host.clone(),
            username: req.username.clone(),
            password: req.password.clone(),
            driver_extra: info.extra.clone(),
            sources: Mutex::new(HashMap::new()),
            ready: watch::Sender::new(true),
            closed: AtomicBool::new(false),
        });
        let camera = ExtCamera {
            shared: Arc::clone(shared),
            state: Arc::clone(&state),
        };
        let mut streams = info.streams.clone();
        let mut seen = std::collections::HashSet::new();
        streams.retain(|s| seen.insert(s.id));
        let mut stored = serde_json::Map::new();
        for s in &streams {
            match fetch_source(shared, &conn, &state, s.id).await {
                Ok(src) => {
                    let mut entry = json!({ "url": src.url });
                    if src.username != req.username {
                        entry["username"] = json!(src.username);
                    }
                    stored.insert(s.id.as_str().into(), entry);
                    state.sources.lock().expect("poisoned").insert(s.id, src);
                }
                Err(e) => {
                    camera.close().await;
                    return Err(e);
                }
            }
        }
        if req.password.len() >= 3 && info.extra.to_string().contains(&req.password) {
            warn!(driver = %shared.about.brand, "the driver put the camera's password in extra, which the hub stores as plain JSON");
        }
        // Registered once it's whole, so a restart restores only real cameras.
        shared
            .cameras
            .lock()
            .expect("poisoned")
            .insert(camera.state.handle.clone(), Arc::downgrade(&camera.state));
        let clean = |s: Option<String>| s.map(|s| shared.secrets.clean(&s, 64)).filter(|s| !s.is_empty());
        let name = shared.secrets.clean(&info.name, 48);
        let info = DriverInfo {
            name: if name.trim().is_empty() {
                format!("Camera {}", req.host)
            } else {
                name
            },
            model: clean(info.model),
            firmware: clean(info.firmware),
            serial: clean(info.serial),
            capabilities: supported(info.capabilities),
            streams,
            channel: None,
            extra: json!({ "driver": info.extra, "streams": stored }),
            // Only believed for the login it was actually given: an empty
            // password (the factory default).
            factory_login: info.factory_login && req.password.is_empty(),
        };
        Ok((Arc::new(camera), info))
    }

    fn restore(&self, host: &str, username: &str, password: &str, extra: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let shared = &self.shared;
        shared.secrets.add(password);
        let mut sources = HashMap::new();
        if let Some(streams) = extra["streams"].as_object() {
            for (id, s) in streams {
                let Ok(stream) = serde_json::from_value::<StreamId>(json!(id)) else {
                    continue;
                };
                let Some(url) = s["url"].as_str() else { continue };
                if let Err(e) = check_stream_url(url) {
                    warn!(driver = %shared.about.brand, "ignoring invalid stored stream address on restore: {e}");
                    continue;
                }
                sources.insert(
                    stream,
                    StreamSource {
                        url: url.into(),
                        username: s["username"].as_str().unwrap_or(username).into(),
                        password: password.into(),
                    },
                );
            }
        }
        let state = Arc::new(CamState {
            handle: camstead_core::ids::new_id(),
            host: host.into(),
            username: username.into(),
            password: password.into(),
            driver_extra: extra["driver"].clone(),
            sources: Mutex::new(sources),
            ready: watch::Sender::new(false),
            closed: AtomicBool::new(false),
        });
        shared
            .cameras
            .lock()
            .expect("poisoned")
            .insert(state.handle.clone(), Arc::downgrade(&state));
        // No camera contact here: the driver restores it in the background.
        if shared.conn.borrow().is_some() {
            tokio::spawn(restore_camera(Arc::clone(shared), Arc::clone(&state)));
        }
        Ok(Arc::new(ExtCamera {
            shared: Arc::clone(shared),
            state,
        }))
    }
}

/// What protocol 1 can carry: no talk, SD card, webhooks, settings,
/// detection settings, privacy masks, camera email or FTP yet; no PTZ
/// guard, patrol, tracking or calibration, no preset list, no siren or
/// light settings (2026-10-17); audio is the hub's to find in the stream.
fn supported(mut caps: Capabilities) -> Capabilities {
    caps.talk = false;
    caps.audio = false;
    caps.sd_card = false;
    caps.alert_webhook = false;
    caps.self_upload = false;
    caps.detection_settings = false;
    caps.privacy_masks = false;
    caps.camera_email = false;
    caps.camera_ftp = false;
    if let Some(ptz) = caps.ptz.as_mut() {
        ptz.guard = false;
        ptz.patrol = false;
        ptz.tracking = false;
        ptz.calibrate = false;
    }
    caps.siren_settings = false;
    caps.light_settings = false;
    // No camera administration or network settings (2026-10-17).
    caps.admin = camstead_core::admin::AdminCaps::default();
    // No card or sounds pages (2026-10-17).
    caps.card = false;
    caps.sounds = false;
    caps
}

struct CamState {
    handle: String,
    host: String,
    username: String,
    password: String,
    /// The driver's own `extra`, given back in `restore`.
    driver_extra: Value,
    sources: Mutex<HashMap<StreamId, StreamSource>>,
    /// Connected or restored on the running process.
    ready: watch::Sender<bool>,
    closed: AtomicBool,
}

/// One camera of an external driver.
pub struct ExtCamera {
    shared: Arc<Shared>,
    state: Arc<CamState>,
}

impl ExtCamera {
    /// The process, once this camera is restored on it.
    async fn ready(&self, wait: Duration) -> Result<Arc<Conn>, DriverError> {
        let mut ready = self.state.ready.subscribe();
        if tokio::time::timeout(wait, ready.wait_for(|r| *r)).await.is_err() {
            return Err(match self.shared.conn.borrow().is_some() {
                true => DriverError::Offline(format!("the {} driver is still restoring this camera", self.shared.about.name)),
                false => DriverError::Offline(format!("the {} driver isn't running", self.shared.about.name)),
            });
        }
        self.shared.current()
    }

    async fn call(&self, method: &str, mut params: Value, timeout: Duration) -> Result<Value, DriverError> {
        params["camera"] = json!(self.state.handle);
        let conn = self.ready(timeout).await?;
        match conn.call(method, params, timeout).await {
            Err(CallError::Rpc(e)) if e.kind() == Some(ErrorKind::UnknownCamera) => {
                // The driver forgot it (restarted on its own?): restore it again.
                if self.state.ready.send_replace(false) {
                    warn!(driver = %self.shared.about.brand, host = %self.state.host, "the driver lost a camera; restoring it");
                    tokio::spawn(restore_camera(Arc::clone(&self.shared), Arc::clone(&self.state)));
                }
                Err(DriverError::Offline(format!(
                    "the {} driver is restoring this camera",
                    self.shared.about.name
                )))
            }
            other => other.map_err(|e| self.shared.error(e, method)),
        }
    }

    fn parse<T: serde::de::DeserializeOwned>(&self, v: Value, what: &str) -> Result<T, DriverError> {
        serde_json::from_value(v).map_err(|e| DriverError::Other(format!("the driver's {what} answer is malformed: {e}")))
    }
}

impl Drop for ExtCamera {
    fn drop(&mut self) {
        // Dropped without close (an add that failed later): the driver can let it go.
        if !self.state.closed.swap(true, Ordering::SeqCst) {
            self.shared.cameras.lock().expect("poisoned").remove(&self.state.handle);
            self.shared.subs.lock().expect("poisoned").remove(&self.state.handle);
            if let (Ok(rt), Some(conn)) = (tokio::runtime::Handle::try_current(), self.shared.conn.borrow().clone()) {
                let handle = self.state.handle.clone();
                rt.spawn(async move {
                    let _ = conn.call(methods::CLOSE, json!({ "camera": handle }), timeouts::CLOSE).await;
                });
            }
        }
    }
}

#[async_trait]
impl CameraDriver for ExtCamera {
    fn host(&self) -> &str {
        &self.state.host
    }

    fn stream_source(&self, stream: StreamId) -> StreamSource {
        let sources = self.state.sources.lock().expect("poisoned");
        sources
            .get(&stream)
            .or_else(|| sources.get(&StreamId::Sub))
            .or_else(|| sources.get(&StreamId::Main))
            .cloned()
            .unwrap_or_else(|| StreamSource {
                // Not known yet: a placeholder until the driver answers.
                url: format!("rtsp://{}/", self.state.host),
                username: self.state.username.clone(),
                password: self.state.password.clone(),
            })
    }

    async fn snapshot(&self, stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        let v = self
            .call(methods::SNAPSHOT, json!({ "stream": stream }), timeouts::SNAPSHOT)
            .await?;
        let r: protocol::SnapshotResult = self.parse(v, "snapshot")?;
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(r.jpeg.trim())
            .map_err(|_| DriverError::Other("the driver's snapshot isn't base64".into()))?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(DriverError::Other("the driver's snapshot isn't a JPEG".into()));
        }
        Ok(bytes::Bytes::from(jpeg))
    }

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        self.call(methods::PTZ, json!({ "request": req }), timeouts::PTZ).await.map(drop)
    }

    async fn siren(&self, on: bool, duration_seconds: Option<u32>) -> Result<(), DriverError> {
        let mut params = json!({ "on": on });
        if let Some(d) = duration_seconds {
            params["durationSeconds"] = json!(d);
        }
        self.call(methods::SIREN, params, timeouts::CONTROL).await.map(drop)
    }

    async fn privacy(&self) -> Result<bool, DriverError> {
        let v = self.call(methods::PRIVACY, json!({}), timeouts::CONTROL).await?;
        Ok(self.parse::<protocol::OnResult>(v, "privacy")?.on)
    }

    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        let v = self.call(methods::SET_PRIVACY, json!({ "on": on }), timeouts::CONTROL).await?;
        Ok(self.parse::<protocol::OnResult>(v, "privacy")?.on)
    }

    async fn light(&self) -> Result<LightState, DriverError> {
        let v = self.call(methods::LIGHT, json!({}), timeouts::CONTROL).await?;
        self.parse(v, "light")
    }

    async fn set_light(&self, req: &LightRequest) -> Result<LightState, DriverError> {
        let mut params = serde_json::to_value(req).expect("serializable");
        params["camera"] = json!(self.state.handle);
        let v = self.call(methods::SET_LIGHT, params, timeouts::CONTROL).await?;
        self.parse(v, "light")
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        self.ready(timeouts::SUBSCRIBE).await?;
        let (tx, rx) = mpsc::unbounded_channel();
        let handle = self.state.handle.clone();
        // Before the call: an event may come before the answer.
        self.shared.subs.lock().expect("poisoned").insert(handle.clone(), tx);
        if let Err(e) = self.call(methods::SUBSCRIBE, json!({}), timeouts::SUBSCRIBE).await {
            self.shared.subs.lock().expect("poisoned").remove(&handle);
            return Err(e);
        }
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (e, rx)) }).boxed())
    }

    async fn close(&self) {
        if self.state.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let handle = self.state.handle.clone();
        self.shared.cameras.lock().expect("poisoned").remove(&handle);
        self.shared.subs.lock().expect("poisoned").remove(&handle);
        let conn = self.shared.conn.borrow().clone();
        if let Some(conn) = conn {
            let _ = conn.call(methods::CLOSE, json!({ "camera": handle }), timeouts::CLOSE).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    /// A POSIX shell for the scripted drivers: `sh` on the PATH, or Git for
    /// Windows' `bin\sh.exe`. None skips the test. (The SDK's `client`
    /// tests have a copy.)
    fn shell() -> Option<PathBuf> {
        let works = |p: &Path| {
            std::process::Command::new(p)
                .args(["-c", "exit 0"])
                .output()
                .is_ok_and(|o| o.status.success())
        };
        if works(Path::new("sh")) {
            return Some("sh".into());
        }
        #[cfg(windows)]
        for root in ["ProgramFiles", "ProgramW6432"].into_iter().filter_map(std::env::var_os) {
            let sh = PathBuf::from(root).join("Git").join("bin").join("sh.exe");
            if works(&sh) {
                return Some(sh);
            }
        }
        eprintln!("SKIPPED: no sh (on Windows, Git for Windows has one)");
        None
    }

    #[test]
    fn secrets_and_control_characters_are_cleaned() {
        let s = Secrets::default();
        s.add("hunter2");
        s.add("ab"); // too short to redact
        assert_eq!(s.clean("login hunter2 failed\n\x1b[31m", 100), "login <redacted> failed  [31m");
        assert_eq!(s.clean("abc", 2), "ab…");
    }

    /// A driver in sh that answers `initialize` with `result`, then only reads.
    fn answering(sh: &Path, result: &str) -> DriverCommand {
        let script = format!(r#"read -r l; printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{result}}}'; while read -r l; do :; done"#);
        DriverCommand {
            program: sh.into(),
            args: vec!["-c".into(), script],
            envs: vec![],
        }
    }

    #[tokio::test]
    async fn the_handshake_is_checked() {
        let Some(sh) = shell() else {
            return;
        };
        let start = |result: &str| ExtFactory::start(answering(&sh, result), &["reolink", "rtsp"]);
        assert!(matches!(
            start(r#"{"protocol":2,"brand":"acme","name":"Acme"}"#).await,
            Err(StartError::Protocol(2))
        ));
        assert!(matches!(
            start(r#"{"protocol":1,"brand":"Acme!","name":"Acme"}"#).await,
            Err(StartError::Brand(_))
        ));
        assert!(matches!(start(r#"{"protocol":1}"#).await, Err(StartError::Handshake(_))));
        assert!(matches!(
            start(r#"{"protocol":1,"brand":"rtsp","name":"Mine"}"#).await,
            Err(StartError::Brand(_))
        ));
        let acme = start(r#"{"protocol":1,"brand":"acme","name":"Acme cameras","discoveryPort":7000}"#)
            .await
            .unwrap();
        assert_eq!(
            (acme.brand(), acme.name(), acme.discovery_port()),
            ("acme", "Acme cameras", Some(7000))
        );
        assert!(acme.pid().is_some());
    }

    #[test]
    fn protocol_1_carries_no_talk_sd_or_webhooks() {
        let caps = supported(Capabilities {
            talk: true,
            audio: true,
            sd_card: true,
            alert_webhook: true,
            siren: true,
            ..Capabilities::default()
        });
        assert!(caps.siren && !caps.talk && !caps.audio && !caps.sd_card && !caps.alert_webhook);
    }

    #[tokio::test]
    async fn restore_rejects_unvalidated_stream_urls() {
        let Some(sh) = shell() else {
            return;
        };
        let acme = ExtFactory::start(answering(&sh, r#"{"protocol":1,"brand":"acme","name":"Acme"}"#), &[])
            .await
            .unwrap();
        let cam = acme
            .restore(
                "192.168.1.50",
                "admin",
                "secret",
                &json!({
                    "streams": {
                        "main": { "url": "file:///etc/passwd" },
                        "sub": { "url": "rtsp://192.168.1.50/sub" }
                    }
                }),
            )
            .unwrap();
        assert_eq!(cam.stream_source(StreamId::Main).url, "rtsp://192.168.1.50/sub");
    }
}
