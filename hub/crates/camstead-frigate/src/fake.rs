//! A fake Frigate (feature `fake`) for tests, the example and QA, shaped
//! from Frigate 0.18's code (MIT):
//!
//! - `GET /api/version` (no login), `POST /api/login` (`{"user",
//!   "password"}`: `200` with the `frigate_token` cookie, `401 {"message":
//!   "Login failed"}` counted), the bearer token checked on everything
//!   else (`401`); with no users (`open`), no login at all;
//! - `GET /api/config`: four cameras (one with a sub stream and three
//!   tracked objects, one without a restream, one off), go2rtc's streams,
//!   its RTSP port and login;
//! - `GET /api/{camera}/latest.jpg`;
//! - `GET /ws`: what it publishes, `{"topic","payload"}` with `events`'
//!   payload as a JSON string.
//!
//! It has no RTSP of its own: the tests use `camstead_rtsps`' fake camera
//! with go2rtc's login, the QA script mediamtx (`POST /_fake/rtsp-auth`
//! checks its logins). Controls (no login): `POST /_fake/event` (`{"camera",
//! "label", "type"}`: `new`, `end`), `POST /_fake/motion/{camera}/{ON|OFF}`,
//! `POST /_fake/drop` (every WebSocket closes), `GET /_fake/state`.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures::SinkExt;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

#[derive(Debug, Clone)]
pub struct Options {
    pub user: String,
    pub password: String,
    /// No users: no login (`auth.enabled: false`, or port 5000).
    pub open: bool,
    pub rtsp_port: u16,
    pub rtsp_user: String,
    pub rtsp_password: String,
    pub tls: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            user: "viewer".into(),
            password: "fake-frigate-password-0001".into(),
            open: false,
            rtsp_port: 8554,
            rtsp_user: "go2rtc".into(),
            rtsp_password: "fake-go2rtc-rtsp-0001".into(),
            tls: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub refused: u32,
    pub logins: u32,
    pub unauthorized: u32,
    pub configs: u32,
    pub snapshots: u32,
    pub sockets_open: usize,
    pub socket_opens: u32,
    pub rtsp_ok: u32,
    pub rtsp_refused: u32,
    pub drops: u32,
}

struct Inner {
    opts: Options,
    stats: Stats,
    tokens: Vec<String>,
    n: u64,
}

pub struct Shared {
    inner: Mutex<Inner>,
    messages: broadcast::Sender<String>,
    drop: watch::Sender<u64>,
}

pub struct FakeFrigate {
    pub addr: SocketAddr,
    pub fingerprint: Option<String>,
    shared: Arc<Shared>,
}

impl FakeFrigate {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address"), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let tls = opts.tls;
        let (messages, _) = broadcast::channel(256);
        let (drop, _) = watch::channel(0);
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                opts,
                stats: Stats::default(),
                tokens: Vec::new(),
                n: 0,
            }),
            messages,
            drop,
        });
        let app = Router::new()
            .route("/api/version", get(|| async { "0.18.2-fake" }))
            .route("/api/login", post(login))
            .route("/api/config", get(config))
            .route("/api/{camera}/latest.jpg", get(latest))
            .route("/ws", get(ws))
            .route("/_fake/event", post(push_event))
            .route("/_fake/motion/{camera}/{on}", post(push_motion))
            .route("/_fake/drop", post(drop_all))
            .route("/_fake/rtsp-auth", post(rtsp_auth))
            .route("/_fake/state", get(state))
            .with_state(Arc::clone(&shared));
        let (addr, fingerprint) = camstead_bridge::testing::serve(app, bind, tls).await;
        Self { addr, fingerprint, shared }
    }

    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.addr.port())
    }

    pub fn stats(&self) -> Stats {
        let mut s = self.shared.inner.lock().expect("poisoned").stats.clone();
        s.sockets_open = self.shared.messages.receiver_count();
        s
    }

    /// An object (or a sound) on `camera`: `new`, then `end`.
    pub fn event(&self, camera: &str, label: &str, kind: &str) {
        event(&self.shared, camera, label, kind);
    }

    pub fn motion(&self, camera: &str, on: bool) {
        let _ = self
            .shared
            .messages
            .send(json!({ "topic": format!("{camera}/motion"), "payload": if on { "ON" } else { "OFF" } }).to_string());
    }

    pub fn drop_sockets(&self) {
        self.shared.inner.lock().expect("poisoned").stats.drops += 1;
        self.shared.drop.send_modify(|n| *n += 1);
    }

    /// Every token stops working (a password change).
    pub fn revoke_tokens(&self) {
        self.shared.inner.lock().expect("poisoned").tokens.clear();
    }
}

fn event(s: &Shared, camera: &str, label: &str, kind: &str) {
    // A new object gets the next id; its updates and end, the same.
    let id = {
        let mut inner = s.inner.lock().expect("poisoned");
        if kind == "new" {
            inner.n += 1;
        }
        format!("1792700000.{}-{camera}-{label}", inner.n)
    };
    let end_time = if kind == "end" { json!(1_792_700_009.5) } else { Value::Null };
    let payload = json!({
        "type": kind,
        "before": { "id": id, "camera": camera, "label": label },
        "after": { "id": id, "camera": camera, "label": label, "sub_label": null, "start_time": 1_792_700_000.1, "end_time": end_time, "active": kind != "end" },
    });
    let _ = s
        .messages
        .send(json!({ "topic": "events", "payload": payload.to_string() }).to_string());
}

async fn push_event(State(s): State<Arc<Shared>>, body: Bytes) -> StatusCode {
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    event(
        &s,
        v["camera"].as_str().unwrap_or("front_door"),
        v["label"].as_str().unwrap_or("person"),
        v["type"].as_str().unwrap_or("new"),
    );
    StatusCode::NO_CONTENT
}

async fn push_motion(State(s): State<Arc<Shared>>, Path((camera, on)): Path<(String, String)>) -> StatusCode {
    let _ = s
        .messages
        .send(json!({ "topic": format!("{camera}/motion"), "payload": on.to_ascii_uppercase() }).to_string());
    StatusCode::NO_CONTENT
}

async fn drop_all(State(s): State<Arc<Shared>>) -> StatusCode {
    s.inner.lock().expect("poisoned").stats.drops += 1;
    s.drop.send_modify(|n| *n += 1);
    StatusCode::NO_CONTENT
}

async fn state(State(s): State<Arc<Shared>>) -> axum::Json<Stats> {
    let mut st = s.inner.lock().expect("poisoned").stats.clone();
    st.sockets_open = s.messages.receiver_count();
    axum::Json(st)
}

/// mediamtx's HTTP auth: publishing is free; reading needs go2rtc's login.
async fn rtsp_auth(State(s): State<Arc<Shared>>, body: Bytes) -> StatusCode {
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if v["action"] == "publish" {
        return StatusCode::OK;
    }
    let mut inner = s.inner.lock().expect("poisoned");
    let ok = v["user"].as_str() == Some(inner.opts.rtsp_user.as_str()) && v["password"].as_str() == Some(inner.opts.rtsp_password.as_str());
    if ok {
        inner.stats.rtsp_ok += 1;
        StatusCode::OK
    } else {
        if !v["user"].as_str().unwrap_or_default().is_empty() {
            inner.stats.rtsp_refused += 1;
        }
        StatusCode::UNAUTHORIZED
    }
}

fn authorized(s: &Shared, headers: &HeaderMap) -> bool {
    let mut inner = s.inner.lock().expect("poisoned");
    if inner.opts.open {
        return true;
    }
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_string);
    let ok = token.is_some_and(|t| inner.tokens.contains(&t));
    if !ok {
        inner.stats.unauthorized += 1;
    }
    ok
}

async fn login(State(s): State<Arc<Shared>>, body: Bytes) -> Response {
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut inner = s.inner.lock().expect("poisoned");
    if inner.opts.open {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(json!({ "message": "Authentication is disabled" })),
        )
            .into_response();
    }
    if v["user"].as_str() != Some(inner.opts.user.as_str()) || v["password"].as_str() != Some(inner.opts.password.as_str()) {
        inner.stats.refused += 1;
        return (StatusCode::UNAUTHORIZED, axum::Json(json!({ "message": "Login failed" }))).into_response();
    }
    inner.stats.logins += 1;
    let token = format!("eyJhbGciOiJIUzI1NiJ9.fake-frigate-{:04}.sig", inner.stats.logins);
    inner.tokens.push(token.clone());
    (
        StatusCode::OK,
        [(
            header::SET_COOKIE,
            format!("frigate_token={token}; HttpOnly; Max-Age=86400; Path=/"),
        )],
    )
        .into_response()
}

async fn config(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut inner = s.inner.lock().expect("poisoned");
    inner.stats.configs += 1;
    let o = &inner.opts;
    axum::Json(json!({
        "cameras": {
            "front_door": {
                "enabled": true, "audio": { "enabled": true },
                "detect": { "width": 1280, "height": 720 },
                "ffmpeg": { "inputs": [{ "path": "rtsp://127.0.0.1:8554/front_door", "roles": ["record", "detect"] }] },
                "live": { "streams": { "Main Stream": "front_door", "Sub Stream": "front_door_sub" } },
                "objects": { "track": ["person", "car", "dog"] },
            },
            "yard": { "enabled": true, "live": { "streams": { "yard": "yard" } }, "audio": { "enabled": false } },
            "garage": { "enabled": true, "audio": { "enabled": false } },
            "attic": { "enabled": false, "live": { "streams": { "attic": "attic" } } },
        },
        "go2rtc": {
            "streams": { "front_door": ["rtsp://camera-1/main"], "front_door_sub": ["rtsp://camera-1/sub"], "yard": ["rtsp://camera-2/main"], "attic": ["rtsp://camera-3/main"] },
            "rtsp": { "listen": format!(":{}", o.rtsp_port), "username": o.rtsp_user, "password": o.rtsp_password },
        },
        "mqtt": { "enabled": false },
    }))
    .into_response()
}

async fn latest(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(camera): Path<String>) -> Response {
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !["front_door", "yard", "garage", "attic"].contains(&camera.as_str()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.inner.lock().expect("poisoned").stats.snapshots += 1;
    ([(header::CONTENT_TYPE, "image/jpeg")], JPEG).into_response()
}

async fn ws(State(s): State<Arc<Shared>>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    upgrade.on_upgrade(move |socket| feed(s, socket))
}

async fn feed(s: Arc<Shared>, mut socket: WebSocket) {
    s.inner.lock().expect("poisoned").stats.socket_opens += 1;
    let mut rx = s.messages.subscribe();
    let mut drops = s.drop.subscribe();
    drops.mark_unchanged();
    loop {
        tokio::select! {
            m = rx.recv() => {
                let Ok(m) = m else { continue };
                if socket.send(Message::text(m)).await.is_err() {
                    break;
                }
            }
            r = socket.recv() => match r {
                Some(Ok(Message::Ping(p))) => { let _ = socket.send(Message::Pong(p)).await; }
                Some(Ok(_)) => {}
                _ => break,
            },
            _ = drops.changed() => break,
        }
    }
    let _ = socket.close().await;
}
