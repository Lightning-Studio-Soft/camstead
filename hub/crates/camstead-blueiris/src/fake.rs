//! A fake Blue Iris (feature `fake`) for tests, the example and QA, shaped
//! from Blue Iris's help ("JSON interface") and ha-blueiris (Apache-2.0):
//!
//! - `POST /json`: `login` in two steps (a session, then
//!   `MD5("user:session:password")`; a wrong one counted, and after
//!   `ban_after` the address banned: `403` on everything), `camlist` (two
//!   cameras, a disabled one, the "All cameras" group and its cycle),
//!   `alertlist` (the alerts the controls make, with an AI memo), `ptz`,
//!   `logout`; `Invalid session` for a session it ended;
//! - `GET /image/{camera}?session=`.
//!
//! It has no RTSP of its own: the tests use `camstead_rtsps`' fake camera
//! with Blue Iris's user, the QA script mediamtx. Controls (no login):
//! `POST /_fake/motion/{camera}/{on|off}`, `POST /_fake/alert/{camera}`
//! (body: the memo, `person:87%`), `POST /_fake/expire`, `GET /_fake/state`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Serialize;
use serde_json::{Value, json};

pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

#[derive(Debug, Clone)]
pub struct Options {
    pub user: String,
    pub password: String,
    pub ban_after: u32,
    pub tls: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            user: "camstead".into(),
            password: "fake-blueiris-password-0001".into(),
            ban_after: 5,
            tls: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub refused: u32,
    pub logins: u32,
    pub banned: bool,
    pub sessions_handed: u32,
    pub camlists: u32,
    pub alertlists: u32,
    pub snapshots: u32,
    pub ptz: Vec<Value>,
    /// Requests whose User-Agent was missing or short (Blue Iris bans those).
    pub bad_agents: u32,
}

struct Inner {
    opts: Options,
    stats: Stats,
    sessions: HashMap<String, bool>,
    motion: HashMap<String, bool>,
    alerts: Vec<Value>,
    n: u64,
}

pub struct Shared {
    inner: Mutex<Inner>,
}

pub struct FakeBlueIris {
    pub addr: SocketAddr,
    pub fingerprint: Option<String>,
    shared: Arc<Shared>,
}

impl FakeBlueIris {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address"), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let tls = opts.tls;
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                opts,
                stats: Stats::default(),
                sessions: HashMap::new(),
                motion: HashMap::new(),
                alerts: Vec::new(),
                n: 0,
            }),
        });
        let app = Router::new()
            .route("/json", post(json_cmd))
            .route("/image/{camera}", get(image))
            .route("/_fake/motion/{camera}/{on}", post(motion))
            .route("/_fake/alert/{camera}", post(alert))
            .route("/_fake/expire", post(expire))
            .route("/_fake/state", get(state))
            .with_state(Arc::clone(&shared));
        let (addr, fingerprint) = camstead_bridge::testing::serve(app, bind, tls).await;
        Self { addr, fingerprint, shared }
    }

    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.addr.port())
    }

    pub fn stats(&self) -> Stats {
        self.shared.inner.lock().expect("poisoned").stats.clone()
    }

    pub fn motion(&self, camera: &str, on: bool) {
        self.shared.inner.lock().expect("poisoned").motion.insert(camera.into(), on);
    }

    pub fn alert(&self, camera: &str, memo: &str) {
        add_alert(&self.shared, camera, memo);
    }

    pub fn expire_sessions(&self) {
        self.shared.inner.lock().expect("poisoned").sessions.clear();
    }
}

fn add_alert(s: &Shared, camera: &str, memo: &str) {
    let mut inner = s.inner.lock().expect("poisoned");
    inner.n += 1;
    let n = inner.n;
    inner.alerts.push(json!({
        "camera": camera, "path": format!("@{}", 1_000_000 + n), "clip": format!("@{}", 999_000 + n),
        "memo": memo, "res": "1920x1080", "zones": 1, "date": 1_792_700_000 + i64::try_from(n).unwrap_or(0), "flags": 1 << 17,
    }));
}

async fn motion(State(s): State<Arc<Shared>>, Path((camera, on)): Path<(String, String)>) -> StatusCode {
    s.inner.lock().expect("poisoned").motion.insert(camera, on == "on");
    StatusCode::NO_CONTENT
}

async fn alert(State(s): State<Arc<Shared>>, Path(camera): Path<String>, body: Bytes) -> StatusCode {
    add_alert(&s, &camera, &String::from_utf8_lossy(&body));
    StatusCode::NO_CONTENT
}

async fn expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.inner.lock().expect("poisoned").sessions.clear();
    StatusCode::NO_CONTENT
}

async fn state(State(s): State<Arc<Shared>>) -> axum::Json<Stats> {
    axum::Json(s.inner.lock().expect("poisoned").stats.clone())
}

fn agent_ok(headers: &HeaderMap) -> bool {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|a| a.len() >= 10)
}

fn md5_hex(s: &str) -> String {
    use md5::{Digest, Md5};
    hex::encode(Md5::digest(s.as_bytes()))
}

fn cameras(inner: &Inner) -> Value {
    let m = |c: &str| inner.motion.get(c).copied().unwrap_or(false);
    json!([
        { "optionDisplay": "+All cameras", "optionValue": "Index", "group": ["door", "drive"], "rects": [], "xsize": 2, "ysize": 1 },
        { "optionDisplay": "+All cameras cycle", "optionValue": "@Index", "group": ["door", "drive"] },
        { "optionDisplay": "Front door", "optionValue": "door", "isEnabled": true, "isOnline": true, "isMotion": m("door"), "isTriggered": m("door"),
          "isAlerting": false, "audio": true, "ptz": false, "type": 4, "width": 1920, "height": 1080, "fps": 15.0 },
        { "optionDisplay": "Driveway", "optionValue": "drive", "isEnabled": true, "isOnline": true, "isMotion": m("drive"), "isTriggered": m("drive"),
          "isAlerting": false, "audio": false, "ptz": true, "type": 4, "width": 2560, "height": 1440, "fps": 15.0 },
        { "optionDisplay": "Old garage", "optionValue": "garage", "isEnabled": false, "isOnline": false, "type": 4, "width": 1280, "height": 720 },
    ])
}

async fn json_cmd(State(s): State<Arc<Shared>>, headers: HeaderMap, body: Bytes) -> Response {
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut inner = s.inner.lock().expect("poisoned");
    if inner.stats.banned {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !agent_ok(&headers) {
        inner.stats.bad_agents += 1;
    }
    let cmd = v["cmd"].as_str().unwrap_or_default();
    let session = v["session"].as_str().unwrap_or_default().to_string();
    if cmd == "login" {
        if let Some(resp) = v["response"].as_str() {
            let want = md5_hex(&format!("{}:{session}:{}", inner.opts.user, inner.opts.password));
            if inner.sessions.contains_key(&session) && resp == want {
                inner.sessions.insert(session.clone(), true);
                inner.stats.logins += 1;
                return axum::Json(json!({ "result": "success", "session": session, "data": {
                    "system name": "Fake Blue Iris", "admin": false, "user": inner.opts.user, "ptz": true, "audio": true,
                    "clips": true, "version": "6.0.0.1", "tzone": -300, "streams": ["Streaming 0"], "sessionlimit": 0 } }))
                .into_response();
            }
            inner.stats.refused += 1;
            if inner.stats.refused >= inner.opts.ban_after {
                inner.stats.banned = true;
            }
            return axum::Json(json!({ "result": "fail", "session": session, "data": { "reason": "Invalid credentials" } }))
                .into_response();
        }
        inner.stats.sessions_handed += 1;
        let new = format!("{:032x}", 0xb1_0000_0000_u64 + u64::from(inner.stats.sessions_handed));
        inner.sessions.insert(new.clone(), false);
        return axum::Json(json!({ "result": "fail", "session": new, "data": { "auth-exempt": false, "reason": "missing response" } }))
            .into_response();
    }
    if inner.sessions.get(&session) != Some(&true) {
        return axum::Json(json!({ "result": "fail", "data": { "reason": "Invalid session" } })).into_response();
    }
    let data = match cmd {
        "camlist" => {
            inner.stats.camlists += 1;
            cameras(&inner)
        }
        "alertlist" => {
            inner.stats.alertlists += 1;
            let camera = v["camera"].as_str().unwrap_or("Index").to_string();
            let from = v["startdate"].as_i64().unwrap_or(0);
            let mut list: Vec<Value> = inner
                .alerts
                .iter()
                .filter(|a| (camera == "Index" || a["camera"] == camera.as_str()) && a["date"].as_i64().unwrap_or(0) >= from)
                .cloned()
                .collect();
            list.reverse();
            json!(list)
        }
        "ptz" => {
            inner.stats.ptz.push(json!({ "camera": v["camera"], "button": v["button"] }));
            Value::Null
        }
        "logout" => {
            inner.sessions.remove(&session);
            Value::Null
        }
        _ => return axum::Json(json!({ "result": "fail", "data": { "reason": "unknown command" } })).into_response(),
    };
    axum::Json(json!({ "result": "success", "session": session, "data": data })).into_response()
}

async fn image(State(s): State<Arc<Shared>>, Path(camera): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    let mut inner = s.inner.lock().expect("poisoned");
    if inner.stats.banned {
        return StatusCode::FORBIDDEN.into_response();
    }
    if q.get("session").and_then(|sid| inner.sessions.get(sid)) != Some(&true) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !["door", "drive", "garage"].contains(&camera.as_str()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    inner.stats.snapshots += 1;
    ([(header::CONTENT_TYPE, "image/jpeg")], JPEG).into_response()
}
