//! A fake UniFi Protect console for the driver's tests and the QA script
//! (`examples/fake_protect.rs`): the official Integration API under
//! `/proxy/protect/integration/v1` as Ubiquiti's OpenAPI document (7.3.70)
//! describes it, behind `X-API-KEY`, over HTTPS with a throwaway
//! certificate made for each run, with its two WebSockets. Replies are
//! shaped from that document and uiprotect's recorded frames (MIT); every
//! id, alias and MAC here is made up.
//!
//! Unauthenticated control routes under `/_fake/` let tests and the QA
//! script drive it: `POST /_fake/event` (a frame, sent on the events
//! socket), `POST /_fake/device` (a frame on the devices socket), `POST
//! /_fake/drop` (closes every socket), `POST /_fake/rotate/{camera}` (new
//! aliases, as turning RTSP off and on does), `POST
//! /_fake/state/{camera}/{state}`, `GET /_fake/state`.

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, watch};

pub const API: &str = "/proxy/protect/integration";

/// One camera the console has adopted.
#[derive(Debug, Clone)]
pub struct FakeCamera {
    pub id: String,
    pub name: String,
    pub model: String,
    pub state: String,
    pub speaker: bool,
    pub mic: bool,
    pub smart: Vec<String>,
    pub audio: Vec<String>,
    pub package: bool,
    /// The aliases each quality gets once it's turned on.
    pub aliases: [String; 3],
    /// Which of high, medium, low are on.
    pub on: [bool; 3],
}

impl FakeCamera {
    pub fn bullet() -> Self {
        Self {
            id: "66f0a1b2c3d4e5f6a7b8c901".into(),
            name: "Driveway".into(),
            model: "UVC G4 Bullet".into(),
            state: "CONNECTED".into(),
            speaker: false,
            mic: true,
            smart: vec!["person".into(), "vehicle".into(), "animal".into()],
            audio: vec!["alrmBabyCry".into(), "alrmSmoke".into()],
            package: false,
            aliases: ["QaDrivewayHigh01".into(), "QaDrivewayMed001".into(), "QaDrivewayLow001".into()],
            on: [false, false, false],
        }
    }

    pub fn doorbell() -> Self {
        Self {
            id: "66f0a1b2c3d4e5f6a7b8c902".into(),
            name: "Front door".into(),
            model: "UVC G4 Doorbell Pro".into(),
            state: "CONNECTED".into(),
            speaker: true,
            mic: true,
            smart: vec!["person".into(), "package".into()],
            audio: vec![],
            package: true,
            aliases: ["QaDoorHigh000001".into(), "QaDoorMedium0001".into(), "QaDoorLow0000001".into()],
            // Its owner turned on high already.
            on: [true, false, false],
        }
    }

    pub fn ptz() -> Self {
        Self {
            id: "66f0a1b2c3d4e5f6a7b8c903".into(),
            name: "Yard".into(),
            model: "UVC G5 PTZ".into(),
            state: "CONNECTED".into(),
            speaker: true,
            mic: true,
            smart: vec!["person".into(), "vehicle".into()],
            audio: vec![],
            package: false,
            aliases: ["QaYardHigh000001".into(), "QaYardMedium0001".into(), "QaYardLow0000001".into()],
            on: [true, true, true],
        }
    }

    fn json(&self) -> Value {
        json!({
            "id": self.id, "modelKey": "camera", "state": self.state, "name": self.name, "type": self.model,
            "guid": null, "mac": "020000000001", "isMicEnabled": self.mic,
            "osdSettings": { "isNameEnabled": true, "isDateEnabled": true, "isLogoEnabled": false, "isDebugEnabled": false, "overlayLocation": "topLeft" },
            "ledSettings": { "isEnabled": true, "welcomeLed": false, "floodLed": false },
            "lcdMessage": {}, "micVolume": 100, "activePatrolSlot": null, "videoMode": "default", "hdrType": "auto",
            "featureFlags": {
                "supportFullHdSnapshot": true, "hasHdr": true, "smartDetectTypes": self.smart, "smartDetectAudioTypes": self.audio,
                "videoModes": ["default"], "hasMic": self.mic, "hasLedStatus": true, "hasSpeaker": self.speaker
            },
            "smartDetectSettings": { "objectTypes": self.smart, "audioTypes": [] },
            "hasPackageCamera": self.package,
        })
    }
}

/// How the fake behaves.
#[derive(Debug, Clone)]
pub struct Config {
    pub api_key: String,
    pub cameras: Vec<FakeCamera>,
    /// The address the console puts in the links it hands out (another of
    /// its networks: the driver must use the one it was given).
    pub link_host: String,
    /// Where a talk-back session points (`127.0.0.1:<port>`).
    pub talk_port: u16,
    pub talk_codec: String,
    pub version: String,
    /// Requests a second before `429` (Protect's own is about 10).
    pub rate_limit: Option<usize>,
    /// Has the devices WebSocket (an old Protect doesn't).
    pub devices_socket: bool,
    pub snapshot: Vec<u8>,
    pub port: u16,
    /// Answers DESCRIBE on a port of its own for the aliases turned on, as
    /// Protect's plain RTSP (7447) does (the QA script uses mediamtx instead).
    pub rtsp: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            api_key: "fake-protect-api-key-0001".into(),
            cameras: vec![FakeCamera::bullet(), FakeCamera::doorbell()],
            link_host: "192.0.2.10".into(),
            talk_port: 7004,
            talk_codec: "opus".into(),
            version: "7.3.70".into(),
            rate_limit: Some(10),
            devices_socket: true,
            snapshot: test_jpeg(),
            port: 0,
            rtsp: true,
        }
    }
}

/// ffmpeg's testsrc2 at 896×512 through mediamtx, as it describes itself.
pub const H264_SDP: &str = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=No Name\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1; profile-level-id=42C01F; sprop-parameter-sets=Z0LAH9oDgEGwEQAAAwABAAADABSPGDKg,aM4PyA==\r\n";
/// A camera on Protect's "Enhanced" encoding.
pub const H265_SDP: &str = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=No Name\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\na=rtpmap:96 H265/90000\r\n";

/// A small JPEG (markers only; nothing decodes it).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x0b]);
    v.extend_from_slice(b"fake unifi");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

/// What the fake saw.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Requests and socket opens with a wrong or no key.
    pub refused: usize,
    pub requests: usize,
    pub too_many: usize,
    pub event_opens: usize,
    pub device_opens: usize,
    /// Sockets open now.
    pub live_events: usize,
    pub live_devices: usize,
    /// `POST …/rtsps-stream`: camera and qualities.
    pub streams_made: Vec<(String, Vec<String>)>,
    pub gotos: Vec<(String, i64)>,
    pub talk_sessions: usize,
    pub snapshots: Vec<(String, String)>,
    pub drops: usize,
    /// DESCRIBEs on the plain RTSP port, by path.
    pub describes: Vec<String>,
}

struct Inner {
    cfg: Config,
    stats: Stats,
    recent: VecDeque<Instant>,
}

#[derive(Clone)]
struct Shared {
    inner: Arc<Mutex<Inner>>,
    events: broadcast::Sender<String>,
    devices: broadcast::Sender<String>,
    drop: watch::Sender<u64>,
}

pub struct Fake {
    pub addr: SocketAddr,
    pub fingerprint: String,
    /// The plain RTSP port (0 without one).
    pub rtsp_port: u16,
    shared: Shared,
}

impl Fake {
    pub async fn start(cfg: Config) -> Self {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let port = cfg.port;
        let rtsp = cfg.rtsp;
        let (events, _) = broadcast::channel(256);
        let (devices, _) = broadcast::channel(256);
        let shared = Shared {
            inner: Arc::new(Mutex::new(Inner {
                cfg,
                stats: Stats::default(),
                recent: VecDeque::new(),
            })),
            events,
            devices,
            drop: watch::channel(0).0,
        };
        let v1 = Router::new()
            .route("/meta/info", get(meta))
            .route("/nvrs", get(nvrs))
            .route("/cameras", get(cameras))
            .route("/cameras/{id}", get(camera))
            .route("/cameras/{id}/rtsps-stream", get(streams).post(make_streams))
            .route("/cameras/{id}/snapshot", get(snapshot))
            .route("/cameras/{id}/ptz/goto/{slot}", post(goto))
            .route("/cameras/{id}/talkback-session", post(talkback))
            .route("/subscribe/events", get(events_ws))
            .route("/subscribe/devices", get(devices_ws));
        let app = Router::new()
            .nest(&format!("{API}/v1"), v1)
            .route("/_fake/event", post(push_event))
            .route("/_fake/device", post(push_device))
            .route("/_fake/drop", post(drop_sockets))
            .route("/_fake/rotate/{id}", post(rotate))
            .route("/_fake/state/{id}/{state}", post(set_state))
            .route("/_fake/state", get(state))
            .with_state(shared.clone());
        let tcp = TcpListener::bind(("127.0.0.1", port)).await.expect("bind the fake console");
        let addr = tcp.local_addr().unwrap();
        let (acceptor, fingerprint) = tls_acceptor();
        let listener = TlsListener::start(tcp, acceptor);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let rtsp_port = if rtsp { rtsp_server(shared.clone()).await } else { 0 };
        Self {
            addr,
            fingerprint,
            rtsp_port,
            shared,
        }
    }

    /// `127.0.0.1:<port>`, as the owner would type the console's address.
    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.addr.port())
    }

    pub fn stats(&self) -> Stats {
        let mut s = self.shared.inner.lock().unwrap().stats.clone();
        s.live_events = self.shared.events.receiver_count();
        s.live_devices = self.shared.devices.receiver_count();
        s
    }

    pub fn camera(&self, id: &str) -> FakeCamera {
        self.shared
            .inner
            .lock()
            .unwrap()
            .cfg
            .cameras
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .unwrap()
    }

    /// Sends a frame on the events socket; the subscribers it reached.
    pub fn event(&self, frame: Value) -> usize {
        self.shared.events.send(frame.to_string()).unwrap_or(0)
    }

    pub fn device(&self, frame: Value) -> usize {
        self.shared.devices.send(frame.to_string()).unwrap_or(0)
    }

    pub fn drop_sockets(&self) {
        self.shared.drop.send_modify(|n| *n += 1);
        self.shared.inner.lock().unwrap().stats.drops += 1;
    }

    pub fn set_state(&self, id: &str, state: &str) {
        set_camera_state(&self.shared, id, state);
    }

    pub fn rotate(&self, id: &str) {
        rotate_aliases(&self.shared, id);
    }

    pub fn set_key(&self, key: &str) {
        self.shared.inner.lock().unwrap().cfg.api_key = key.into();
    }
}

/// Accepts TCP, then TLS on its own task, so a slow handshake holds no one up.
struct TlsListener {
    rx: mpsc::Receiver<(tokio_rustls::server::TlsStream<TcpStream>, SocketAddr)>,
    addr: SocketAddr,
}

impl TlsListener {
    fn start(tcp: TcpListener, acceptor: tokio_rustls::TlsAcceptor) -> Self {
        let addr = tcp.local_addr().unwrap();
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let Ok((stream, peer)) = tcp.accept().await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let acceptor = acceptor.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    if let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(5), acceptor.accept(stream)).await {
                        let _ = tx.send((tls, peer)).await;
                    }
                });
            }
        });
        Self { rx, addr }
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.rx.recv().await {
            Some(c) => c,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.addr)
    }
}

fn tls_acceptor() -> (tokio_rustls::TlsAcceptor, String) {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    let ck = rcgen::generate_simple_self_signed(vec!["unifi.local".to_string(), "127.0.0.1".to_string()]).unwrap();
    let der = ck.cert.der().clone();
    let fingerprint = camstead_unifi::tls::fingerprint(der.as_ref());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der], key)
        .unwrap();
    (tokio_rustls::TlsAcceptor::from(Arc::new(config)), fingerprint)
}

fn error(status: StatusCode, name: &str, message: &str) -> Response {
    (status, axum::Json(json!({ "error": message, "name": name }))).into_response()
}

/// The key check and the rate limit, as the console applies them.
fn admit(s: &Shared, headers: &HeaderMap) -> Option<Response> {
    let mut inner = s.inner.lock().unwrap();
    let key = headers.get("x-api-key").and_then(|v| v.to_str().ok()).unwrap_or("");
    if key != inner.cfg.api_key {
        inner.stats.refused += 1;
        return Some(error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", "Unauthorized"));
    }
    let now = Instant::now();
    while inner
        .recent
        .front()
        .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1))
    {
        inner.recent.pop_front();
    }
    if let Some(limit) = inner.cfg.rate_limit
        && inner.recent.len() >= limit
    {
        inner.stats.too_many += 1;
        return Some((StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "1")], "").into_response());
    }
    inner.recent.push_back(now);
    inner.stats.requests += 1;
    None
}

fn json_ok(v: Value) -> Response {
    ([("RateLimit-Policy", "\"default\";q=10;w=1")], axum::Json(v)).into_response()
}

async fn meta(State(s): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    let v = s.inner.lock().unwrap().cfg.version.clone();
    json_ok(json!({ "applicationVersion": v }))
}

async fn nvrs(State(s): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    json_ok(json!({
        "id": "66f0a1b2c3d4e5f6a7b8c900", "modelKey": "nvr", "name": "Home console", "type": "UCG-Max", "guid": null,
        "mac": "020000000000", "doorbellSettings": { "defaultMessageText": "Welcome" },
        "armMode": { "status": "disabled", "armProfileId": null, "armedAt": null, "willBeArmedAt": null, "breachDetectedAt": null,
                     "breachEventCount": 0, "breachTriggerEventId": null, "breachEventId": null }
    }))
}

async fn cameras(State(s): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    // Not in id order: the driver sorts.
    let list: Vec<Value> = s.inner.lock().unwrap().cfg.cameras.iter().rev().map(FakeCamera::json).collect();
    json_ok(Value::Array(list))
}

fn find(s: &Shared, id: &str) -> Option<FakeCamera> {
    s.inner.lock().unwrap().cfg.cameras.iter().find(|c| c.id == id).cloned()
}

fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "NOT_FOUND", "Entity 'camera' not found")
}

async fn camera(State(s): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    match find(&s, &id) {
        Some(c) => json_ok(c.json()),
        None => not_found(),
    }
}

const QUALITIES: [&str; 3] = ["high", "medium", "low"];

fn links(cfg: &Config, c: &FakeCamera) -> Value {
    let mut m = serde_json::Map::new();
    for (i, q) in QUALITIES.iter().enumerate() {
        let v = if c.on[i] {
            json!(format!("rtsps://{}:7441/{}?enableSrtp", cfg.link_host, c.aliases[i]))
        } else {
            Value::Null
        };
        m.insert((*q).to_string(), v);
    }
    if c.package {
        m.insert("package".into(), Value::Null);
    }
    Value::Object(m)
}

async fn streams(State(s): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    let inner = s.inner.lock().unwrap();
    match inner.cfg.cameras.iter().find(|c| c.id == id) {
        Some(c) => json_ok(links(&inner.cfg, c)),
        None => not_found(),
    }
}

async fn make_streams(State(s): State<Shared>, headers: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    let asked: Vec<String> = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v["qualities"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|q| q.as_str().map(str::to_string))
        .collect();
    if asked.is_empty() || asked.iter().any(|q| !QUALITIES.contains(&q.as_str()) && q != "package") {
        return error(StatusCode::BAD_REQUEST, "BAD_REQUEST", "qualities");
    }
    let mut inner = s.inner.lock().unwrap();
    inner.stats.streams_made.push((id.clone(), asked.clone()));
    let host = inner.cfg.link_host.clone();
    let Some(c) = inner.cfg.cameras.iter_mut().find(|c| c.id == id) else {
        return not_found();
    };
    let mut out = serde_json::Map::new();
    for q in &asked {
        if let Some(i) = QUALITIES.iter().position(|x| x == q) {
            c.on[i] = true;
            out.insert(q.clone(), json!(format!("rtsps://{host}:7441/{}?enableSrtp", c.aliases[i])));
        }
    }
    json_ok(Value::Object(out))
}

async fn snapshot(
    State(s): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    let Some(c) = find(&s, &id) else {
        return not_found();
    };
    if c.state != "CONNECTED" {
        return error(StatusCode::SERVICE_UNAVAILABLE, "CAMERA_OFFLINE", "Camera is offline");
    }
    let mut inner = s.inner.lock().unwrap();
    inner.stats.snapshots.push((id, q.get("highQuality").cloned().unwrap_or_default()));
    ([(header::CONTENT_TYPE, "image/jpeg")], inner.cfg.snapshot.clone()).into_response()
}

async fn goto(State(s): State<Shared>, headers: HeaderMap, Path((id, slot)): Path<(String, String)>) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    let Some(c) = find(&s, &id) else {
        return not_found();
    };
    let Ok(slot) = slot.parse::<i64>() else {
        return error(StatusCode::BAD_REQUEST, "BAD_REQUEST", "slot");
    };
    if !c.model.contains("PTZ") {
        return error(StatusCode::BAD_REQUEST, "BAD_REQUEST", "Camera does not support PTZ");
    }
    // Slots 0-3 saved on this fake camera, and home.
    if !(-1..=3).contains(&slot) {
        return error(StatusCode::NOT_FOUND, "NOT_FOUND", "Preset not found");
    }
    s.inner.lock().unwrap().stats.gotos.push((id, slot));
    StatusCode::NO_CONTENT.into_response()
}

async fn talkback(State(s): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    let Some(c) = find(&s, &id) else {
        return not_found();
    };
    if !c.speaker {
        return error(StatusCode::BAD_REQUEST, "BAD_REQUEST", "Camera does not have a speaker");
    }
    let mut inner = s.inner.lock().unwrap();
    inner.stats.talk_sessions += 1;
    json_ok(json!({
        "url": format!("rtp://127.0.0.1:{}", inner.cfg.talk_port),
        "codec": inner.cfg.talk_codec, "samplingRate": 24000, "bitsPerSample": 16
    }))
}

async fn events_ws(State(s): State<Shared>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    s.inner.lock().unwrap().stats.event_opens += 1;
    let rx = s.events.subscribe();
    let drop = s.drop.subscribe();
    ws.on_upgrade(move |socket| serve_socket(socket, rx, drop))
}

async fn devices_ws(State(s): State<Shared>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if !s.inner.lock().unwrap().cfg.devices_socket {
        return not_found();
    }
    if let Some(r) = admit(&s, &headers) {
        return r;
    }
    s.inner.lock().unwrap().stats.device_opens += 1;
    let rx = s.devices.subscribe();
    let drop = s.drop.subscribe();
    ws.on_upgrade(move |socket| serve_socket(socket, rx, drop))
}

/// Sends each frame; answers pings (axum does); closes on a drop.
async fn serve_socket(mut socket: WebSocket, mut rx: broadcast::Receiver<String>, mut drop: watch::Receiver<u64>) {
    drop.borrow_and_update();
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Ok(text) => if socket.send(Message::Text(text.into())).await.is_err() { break },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            },
            changed = drop.changed() => {
                if changed.is_ok() {
                    let _ = socket.send(Message::Close(None)).await;
                }
                break;
            }
            m = socket.recv() => match m {
                Some(Ok(_)) => continue,
                _ => break,
            },
        }
    }
}

async fn push_event(State(s): State<Shared>, body: Bytes) -> Response {
    let n = s.events.send(String::from_utf8_lossy(&body).into_owned()).unwrap_or(0);
    axum::Json(json!({ "sentTo": n })).into_response()
}

async fn push_device(State(s): State<Shared>, body: Bytes) -> Response {
    let n = s.devices.send(String::from_utf8_lossy(&body).into_owned()).unwrap_or(0);
    axum::Json(json!({ "sentTo": n })).into_response()
}

async fn drop_sockets(State(s): State<Shared>) -> Response {
    s.drop.send_modify(|n| *n += 1);
    s.inner.lock().unwrap().stats.drops += 1;
    StatusCode::NO_CONTENT.into_response()
}

fn rotate_aliases(s: &Shared, id: &str) {
    let mut inner = s.inner.lock().unwrap();
    if let Some(c) = inner.cfg.cameras.iter_mut().find(|c| c.id == id) {
        for a in &mut c.aliases {
            let n = a.len();
            *a = format!("{}R", &a[..n - 1]);
        }
    }
}

async fn rotate(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    rotate_aliases(&s, &id);
    StatusCode::NO_CONTENT.into_response()
}

fn set_camera_state(s: &Shared, id: &str, state: &str) {
    if let Some(c) = s.inner.lock().unwrap().cfg.cameras.iter_mut().find(|c| c.id == id) {
        c.state = state.to_string();
    }
    let frame = json!({ "type": "update", "item": { "id": id, "modelKey": "camera", "state": state } });
    let _ = s.devices.send(frame.to_string());
}

async fn set_state(State(s): State<Shared>, Path((id, state)): Path<(String, String)>) -> Response {
    set_camera_state(&s, &id, &state);
    StatusCode::NO_CONTENT.into_response()
}

async fn state(State(s): State<Shared>) -> Response {
    let mut stats = s.inner.lock().unwrap().stats.clone();
    stats.live_events = s.events.receiver_count();
    stats.live_devices = s.devices.receiver_count();
    axum::Json(serde_json::to_value(stats).unwrap()).into_response()
}

/// Protect's plain RTSP: DESCRIBE answers an alias that's on (a PTZ
/// camera's in H.265), 404 anything else. No login: the alias is it.
async fn rtsp_server(s: Shared) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let s = s.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(n) = sock.read(&mut chunk).await else { return };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    while let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                        buf.drain(..end + 4);
                        let reply = rtsp_answer(&s, &head);
                        if sock.write_all(reply.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    port
}

fn rtsp_answer(s: &Shared, head: &str) -> String {
    let mut lines = head.lines();
    let first = lines.next().unwrap_or_default().to_string();
    let cseq = lines
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("cseq"))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_else(|| "1".into());
    let url = first.split(' ').nth(1).unwrap_or_default().to_string();
    if !first.starts_with("DESCRIBE") {
        return format!("RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nPublic: OPTIONS, DESCRIBE\r\n\r\n");
    }
    let path = url.splitn(4, '/').nth(3).unwrap_or_default().to_string();
    let mut inner = s.inner.lock().unwrap();
    inner.stats.describes.push(path.clone());
    let sdp = inner.cfg.cameras.iter().find_map(|c| {
        let i = c.aliases.iter().position(|a| *a == path)?;
        c.on[i].then(|| if c.model.contains("PTZ") { H265_SDP } else { H264_SDP })
    });
    match sdp {
        Some(sdp) => format!(
            "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nContent-Base: {url}/\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
            sdp.len()
        ),
        None => format!("RTSP/1.0 404 Not Found\r\nCSeq: {cseq}\r\n\r\n"),
    }
}

/// An event frame for `camera`, as Protect sends one when it starts.
pub fn started(id: &str, kind: &str, camera: &str, smart: &[&str]) -> Value {
    let mut item = json!({ "id": id, "modelKey": "event", "type": kind, "start": 1_760_000_000_000_i64, "device": camera });
    if !smart.is_empty() || kind.starts_with("smart") {
        item["smartDetectTypes"] = json!(smart);
    }
    json!({ "type": "add", "item": item })
}

/// The update that ends it.
pub fn ended(id: &str) -> Value {
    json!({ "type": "update", "item": { "id": id, "modelKey": "event", "end": 1_760_000_006_000_i64 } })
}

/// A doorbell's ring.
pub fn ring(id: &str, camera: &str) -> Value {
    json!({ "type": "add", "item": { "id": id, "modelKey": "event", "type": "ring", "start": 1_760_000_000_000_i64, "end": 1_760_000_000_500_i64, "device": camera } })
}
