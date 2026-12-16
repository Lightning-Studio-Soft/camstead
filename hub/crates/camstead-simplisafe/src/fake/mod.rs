//! A fake SimpliSafe cloud (feature `fake`) for tests, the example and
//! QA, shaped from simplisafe-python's and homebridge-simplisafe3's code
//! (MIT) and the replies their issues show:
//!
//! - Auth0's sign-in page (`/authorize`, checked as SimpliSafe's app's:
//!   its client, redirect, PKCE) and its form (`/u/login`), which sends the
//!   browser to the app's redirect with a code ([`FakeSimplisafe::browser`]
//!   plays the owner's browser); `/oauth/token` (the code checked against
//!   the challenge; refresh tokens, turned over when asked; an id token
//!   with the account's email);
//! - `/v1/api/authCheck`, the user's subscriptions with two systems' cameras
//!   (a SimpliCam and a Video Doorbell Pro on FLV, an Outdoor Camera on
//!   LiveKit and a Wireless Indoor Camera on Kinesis at home, an outdoor
//!   camera on LiveKit at the cabin);
//! - the media server: FLV live views ([`crate::flv`] muxing ffmpeg's
//!   testsrc2 H.264 and an AAC tone) and MJPEG pictures;
//! - the app hub's `live-view` (a LiveKit room and token, or a signed
//!   Kinesis channel) and `camera-wakeup`; a LiveKit signalling server and a
//!   Kinesis channel, each with a WebRTC sender ([`webrtc`]) reached through
//!   the fake TURN server ([`turn`]) when relay-only;
//! - the event socket, with camera motion, doorbell presses and their
//!   pictures (`/pictures/{id}`, 404 the first time, as SimpliSafe's are
//!   until uploaded).
//!
//! **There's no alarm here**: no arming, disarming, PIN or alarm state to
//! change (every system stays `OFF`). The privacy shutter's setting is a
//! control of the fake's own (`/_fake/shutter`), as if the owner changed it
//! in SimpliSafe's app.
//!
//! The account: `owner@example.com`, password `Fake-simplisafe-pass-1`
//! (typed only on the fake's page), user 424242 (all made up). No real
//! token, id, serial or address.

pub mod turn;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use bytes::Bytes;
use camstead_cloudkeys::VideoCodec;
use futures::SinkExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::auth::REDIRECT;
use crate::flv::Muxer;
use crate::livekit::{self, Request as LkRequest};
use camstead_cloudkeys::webrtc::sender as webrtc;
use webrtc::{Ended, FromClient, Side, ToClient};

pub const EMAIL: &str = "owner@example.com";
pub const PASSWORD: &str = "Fake-simplisafe-pass-1";
pub const UID: u64 = 424_242;
pub const HOME: u64 = 5678;
pub const CABIN: u64 = 5679;
const CLIENT_ID: &str = "42aBZ5lYrVW12jfOuu3CQROitwxg9sN5";
const TURN_USER: &str = "fake-turn-user";
const TONE: &[u8] = include_bytes!("../../../camstead-media/tests/fixtures/tone.aac");

/// One of the fake account's cameras.
#[derive(Debug, Clone)]
pub struct FakeCamera {
    pub uuid: String,
    pub serial: String,
    pub name: String,
    pub model: String,
    pub sid: u64,
    /// `simplisafe` (FLV), `mist` (LiveKit) or `kvs`.
    pub provider: String,
    pub battery: bool,
    pub doorbell: bool,
}

impl FakeCamera {
    pub fn new(n: u8, name: &str, model: &str, sid: u64, provider: &str, battery: bool, doorbell: bool) -> Self {
        let uuid = format!("fa1ce0000000000000000000000000{n:02x}");
        Self {
            serial: uuid[24..].to_string(),
            uuid,
            name: name.into(),
            model: model.into(),
            sid,
            provider: provider.into(),
            battery,
            doorbell,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub email: String,
    pub password: String,
    pub cameras: Vec<FakeCamera>,
    pub expires_in: u64,
    /// Refreshes answer with a new refresh token.
    pub rotate: bool,
    /// How long a LiveKit session lasts (SimpliSafe's token: 10 minutes).
    pub livekit_seconds: u64,
    /// The WebRTC senders take packets only through the fake TURN server.
    pub relay_only: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            cameras: vec![
                FakeCamera::new(1, "Living Room", "SS003", HOME, "simplisafe", false, false),
                FakeCamera::new(2, "Front Door", "SS002", HOME, "simplisafe", false, true),
                FakeCamera::new(3, "Back Yard", "SSOBCM4", HOME, "mist", true, false),
                FakeCamera::new(4, "Hallway", "scout", HOME, "kvs", true, false),
                FakeCamera::new(5, "Cabin Porch", "olympus", CABIN, "mist", true, false),
            ],
            expires_in: 3600,
            rotate: false,
            livekit_seconds: 600,
            relay_only: true,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub pages: u32,
    pub page_sign_ins: u32,
    pub page_refused: u32,
    pub sign_ins: u32,
    pub wrong_codes: u32,
    pub refreshes: u32,
    pub refused_refreshes: u32,
    pub unauthorized: u32,
    pub subscription_reads: u32,
    pub flv_views: u32,
    pub flv_now: u32,
    pub pictures: u32,
    /// Live views, pictures or wakes asked of a camera whose shutter is
    /// closed (asking opens a SimpliCam's): never wanted.
    pub shutter_opened: u32,
    pub live_view_calls: u32,
    pub wakes: u32,
    /// The battery cameras woken while nobody watched them: never wanted.
    pub woken_unwatched: u32,
    pub livekit_joins: u32,
    pub livekit_refused: u32,
    pub livekit_now: u32,
    pub livekit_left_by_client: u32,
    pub livekit_ended_by_server: u32,
    pub kvs_viewers: u32,
    pub kvs_refused: u32,
    pub kvs_now: u32,
    pub kvs_ended: u32,
    pub socket_identifies: u32,
    pub socket_refused: u32,
    pub socket_now: u32,
    pub events_sent: u32,
    pub event_pictures: u32,
    pub frames_sent: u64,
    pub sound_sent: u64,
    /// Any request that would change a system's state: none exist here.
    pub alarm_requests: u32,
}

struct LoginSession {
    challenge: String,
    state: String,
    redirect: String,
}

pub(crate) struct Shared {
    pub opts: Options,
    pub stats: Mutex<Stats>,
    sessions: Mutex<HashMap<String, LoginSession>>,
    /// Codes: code → (challenge, redirect).
    codes: Mutex<HashMap<String, (String, String)>>,
    refresh_tokens: Mutex<HashSet<String>>,
    access_tokens: Mutex<HashSet<String>>,
    /// LiveKit tokens and Kinesis signatures handed out: → camera uuid.
    live_tokens: Mutex<HashMap<String, String>>,
    offline: Mutex<HashSet<String>>,
    shutter_closed: Mutex<HashSet<String>>,
    /// Shutters the owner closes as soon as their system is woken.
    close_when_woken: Mutex<HashSet<String>>,
    /// Pictures: id → asked once already (404 the first time).
    pictures: Mutex<HashMap<String, bool>>,
    /// Cameras being watched now (a live view open).
    watched: Mutex<HashMap<String, u32>>,
    events: broadcast::Sender<Value>,
    down: AtomicBool,
    counter: Mutex<u64>,
    addr: Mutex<Option<SocketAddr>>,
    turn: Mutex<Option<(SocketAddr, String)>>,
    relayed: Arc<Mutex<HashSet<SocketAddr>>>,
    turn_stats: Arc<Mutex<turn::TurnStats>>,
}

impl Shared {
    fn next(&self) -> u64 {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        *c
    }

    fn token(&self, prefix: &str) -> String {
        format!("{prefix}-{}-{}", self.next(), hex::encode(rand::random::<[u8; 8]>()))
    }

    fn stat(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.stats.lock().unwrap());
    }

    fn camera(&self, uuid: &str) -> Option<FakeCamera> {
        self.opts.cameras.iter().find(|c| c.uuid == uuid).cloned()
    }

    fn base(&self) -> String {
        format!("{}", self.addr.lock().unwrap().expect("bound"))
    }

    fn watch(&self, uuid: &str, on: bool) {
        let mut w = self.watched.lock().unwrap();
        let n = w.entry(uuid.to_string()).or_default();
        if on {
            *n += 1;
        } else {
            *n = n.saturating_sub(1);
        }
    }
}

/// A running fake cloud; stops when dropped.
pub struct FakeSimplisafe {
    addr: SocketAddr,
    shared: Arc<Shared>,
    turn: turn::FakeTurn,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakeSimplisafe {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl webrtc::Counter for Shared {
    fn frames(&self, n: u64) {
        self.stat(|s| s.frames_sent += n);
    }
    fn sound(&self, n: u64) {
        self.stat(|s| s.sound_sent += n);
    }
}

impl FakeSimplisafe {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0, 0).await
    }

    /// On given ports (0: any): the cloud's and the TURN server's.
    pub async fn start_on(opts: Options, port: u16, turn_port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake SimpliSafe cloud");
        let addr = listener.local_addr().unwrap();
        let turn_password = format!("fake-turn-{}", hex::encode(rand::random::<[u8; 6]>()));
        let turn = turn::FakeTurn::start(turn_port, TURN_USER.into(), turn_password.clone()).await;
        let shared = Arc::new(Shared {
            opts,
            stats: Mutex::new(Stats::default()),
            sessions: Mutex::new(HashMap::new()),
            codes: Mutex::new(HashMap::new()),
            refresh_tokens: Mutex::new(HashSet::new()),
            access_tokens: Mutex::new(HashSet::new()),
            live_tokens: Mutex::new(HashMap::new()),
            offline: Mutex::new(HashSet::new()),
            shutter_closed: Mutex::new(HashSet::new()),
            close_when_woken: Mutex::new(HashSet::new()),
            pictures: Mutex::new(HashMap::new()),
            watched: Mutex::new(HashMap::new()),
            events: broadcast::channel(64).0,
            down: AtomicBool::new(false),
            counter: Mutex::new(0),
            addr: Mutex::new(Some(addr)),
            turn: Mutex::new(Some((turn.addr, turn_password))),
            relayed: Arc::clone(&turn.relayed),
            turn_stats: Arc::clone(&turn.stats),
        });
        let app = Router::new()
            .route("/authorize", get(authorize))
            .route("/u/login", post(login))
            .route("/oauth/token", post(token))
            .route("/v1/api/authCheck", get(auth_check))
            .route("/v1/users/{uid}/subscriptions", get(subscriptions))
            .route("/media/v1/{uuid}/flv", get(flv))
            .route("/media/v1/{uuid}/mjpg", get(mjpg))
            .route("/app-hub/v2/cameras/{uuid}/{sid}/live-view", get(live_view))
            .route("/app-hub/v1/ss3/subscriptions/{sid}/camera-wakeup", post(wakeup))
            .route("/livekit/rtc", get(livekit_ws))
            .route("/kvs", get(kvs_ws))
            .route("/socket", get(socket_ws))
            .route("/pictures/{id}", get(picture))
            .route("/_fake/motion/{uuid}", post(fake_motion))
            .route("/_fake/ding/{uuid}", post(fake_ding))
            .route("/_fake/shutter/{uuid}/{closed}", post(fake_shutter))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/offline/{uuid}/{on}", post(fake_offline))
            .route("/_fake/state", get(fake_state))
            .fallback(fallback)
            .with_state(Arc::clone(&shared));
        let web = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            addr,
            shared,
            turn,
            tasks: vec![web],
        }
    }

    pub fn url(&self) -> url::Url {
        url::Url::parse(&format!("http://{}/", self.addr)).unwrap()
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn options(&self) -> &Options {
        &self.shared.opts
    }

    /// The driver's options for this fake.
    pub fn driver_options(&self) -> crate::driver::Options {
        crate::driver::Options::at(&self.url())
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().unwrap().clone()
    }

    pub fn turn_stats(&self) -> turn::TurnStats {
        self.turn.stats()
    }

    /// Plays the owner's browser on SimpliSafe's page `url` (what the hub
    /// named): signs in with `email` and `password` and gives the address
    /// the page ended on (the app's redirect, with the code).
    pub async fn browser(&self, url: &str, email: &str, password: &str) -> Result<String, String> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let page = http.get(url).send().await.map_err(|e| e.to_string())?;
        if !page.status().is_success() {
            return Err(format!("the page answered {}", page.status()));
        }
        let html = page.text().await.map_err(|e| e.to_string())?;
        let session = html
            .split("name=\"session\" value=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .ok_or("no session on the page")?
            .to_string();
        let r = http
            .post(self.url().join("u/login").unwrap())
            .form(&[("session", session.as_str()), ("username", email), ("password", password)])
            .send()
            .await
            .map_err(|e| e.to_string())?;
        r.headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| format!("no redirect ({})", r.status()))
    }

    pub fn motion(&self, uuid: &str) {
        send_event(&self.shared, uuid, crate::events::CID_CAMERA_MOTION);
    }

    pub fn ding(&self, uuid: &str) {
        send_event(&self.shared, uuid, crate::events::CID_DOORBELL);
    }

    pub fn set_shutter(&self, uuid: &str, closed: bool) {
        let mut s = self.shared.shutter_closed.lock().unwrap();
        if closed {
            s.insert(uuid.to_string());
        } else {
            s.remove(uuid);
        }
    }

    /// The owner closes `uuid`'s shutter just after its system is next
    /// woken (a change landing while the hub opens a live view).
    pub fn close_shutter_when_woken(&self, uuid: &str) {
        self.shared.close_when_woken.lock().unwrap().insert(uuid.to_string());
    }

    pub fn expire(&self) {
        self.shared.access_tokens.lock().unwrap().clear();
    }

    pub fn revoke(&self) {
        self.shared.access_tokens.lock().unwrap().clear();
        self.shared.refresh_tokens.lock().unwrap().clear();
    }

    pub fn set_down(&self, down: bool) {
        self.shared.down.store(down, Ordering::SeqCst);
    }

    pub fn set_offline(&self, uuid: &str, offline: bool) {
        let mut o = self.shared.offline.lock().unwrap();
        if offline {
            o.insert(uuid.to_string());
        } else {
            o.remove(uuid);
        }
    }

    pub fn refresh_tokens(&self) -> Vec<String> {
        self.shared.refresh_tokens.lock().unwrap().iter().cloned().collect()
    }
}

fn down(s: &Shared) -> Option<Response> {
    s.down
        .load(Ordering::SeqCst)
        .then(|| StatusCode::SERVICE_UNAVAILABLE.into_response())
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get("authorization")?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::to_string)
}

fn authorized(s: &Shared, headers: &HeaderMap) -> bool {
    let ok = bearer(headers).is_some_and(|t| s.access_tokens.lock().unwrap().contains(&t));
    if !ok {
        s.stat(|st| st.unauthorized += 1);
    }
    ok
}

macro_rules! guard {
    ($s:expr, $headers:expr) => {
        if let Some(r) = down(&$s) {
            return r;
        }
        if !authorized(&$s, &$headers) {
            return (StatusCode::UNAUTHORIZED, Json(json!("Unauthorized"))).into_response();
        }
    };
}

/// Anything else: counted when it would change a system (it never does).
async fn fallback(State(s): State<Arc<Shared>>, uri: axum::http::Uri) -> Response {
    let p = uri.path().to_ascii_lowercase();
    if ["state", "alarm", "arm", "pin", "disarm"].iter().any(|w| p.contains(w)) {
        s.stat(|st| st.alarm_requests += 1);
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn authorize(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let ok = q.get("client_id").map(String::as_str) == Some(CLIENT_ID)
        && q.get("code_challenge_method").map(String::as_str) == Some("S256")
        && q.get("response_type").map(String::as_str) == Some("code")
        && q.get("redirect_uri").map(String::as_str) == Some(REDIRECT)
        && q.get("scope").is_some_and(|sc| sc.contains("offline_access"))
        && q.get("device").map(String::as_str) == Some("iPhone")
        && q.get("code_challenge").is_some_and(|c| c.len() == 43);
    if !ok {
        return (StatusCode::BAD_REQUEST, "invalid_request").into_response();
    }
    s.stat(|st| st.pages += 1);
    let sid = s.token("fake-login-session");
    s.sessions.lock().unwrap().insert(
        sid.clone(),
        LoginSession {
            challenge: q["code_challenge"].clone(),
            state: q.get("state").cloned().unwrap_or_default(),
            redirect: q["redirect_uri"].clone(),
        },
    );
    let hint = q.get("login_hint").cloned().unwrap_or_default();
    let html = format!(
        "<html><body><h1>SimpliSafe (fake)</h1><form method=\"post\" action=\"/u/login\">\
         <input type=\"hidden\" name=\"session\" value=\"{sid}\"><input name=\"username\" value=\"{}\">\
         <input name=\"password\" type=\"password\"><button>Continue</button></form></body></html>",
        hint.replace(['"', '<', '>'], "")
    );
    ([("content-type", "text/html")], html).into_response()
}

#[derive(Deserialize)]
struct LoginForm {
    session: String,
    username: String,
    password: String,
}

async fn login(State(s): State<Arc<Shared>>, Form(f): Form<LoginForm>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let Some(session) = s.sessions.lock().unwrap().remove(&f.session) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if f.username.trim().to_lowercase() != s.opts.email || f.password != s.opts.password {
        s.stat(|st| st.page_refused += 1);
        return (StatusCode::UNAUTHORIZED, "Wrong email or password").into_response();
    }
    s.stat(|st| st.page_sign_ins += 1);
    let code = s.token("fake-ss-code");
    s.codes
        .lock()
        .unwrap()
        .insert(code.clone(), (session.challenge.clone(), session.redirect.clone()));
    let mut r = StatusCode::FOUND.into_response();
    r.headers_mut().insert(
        "location",
        HeaderValue::from_str(&format!("{}?code={code}&state={}", session.redirect, session.state)).unwrap(),
    );
    r
}

fn issue(s: &Shared, refresh: Option<String>) -> Response {
    let rt = refresh.unwrap_or_else(|| s.token("fake-ss-rt"));
    let at = s.token("fake-ss-at");
    s.refresh_tokens.lock().unwrap().insert(rt.clone());
    s.access_tokens.lock().unwrap().insert(at.clone());
    let payload = B64URL.encode(json!({ "email": s.opts.email, "sub": "auth0|fake" }).to_string());
    Json(json!({
        "access_token": at, "refresh_token": rt, "id_token": format!("e30.{payload}.fake-signature"),
        "scope": "openid email https://api.simplisafe.com/scopes/user:platform offline_access",
        "expires_in": s.opts.expires_in, "token_type": "Bearer",
    }))
    .into_response()
}

async fn token(State(s): State<Arc<Shared>>, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if b["client_id"].as_str() != Some(CLIENT_ID) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "access_denied"}))).into_response();
    }
    match b["grant_type"].as_str() {
        Some("authorization_code") => {
            let code = b["code"].as_str().unwrap_or_default();
            let Some((challenge, redirect)) = s.codes.lock().unwrap().remove(code) else {
                s.stat(|st| st.wrong_codes += 1);
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({"error": "invalid_grant", "error_description": "Invalid authorization code"})),
                )
                    .into_response();
            };
            let verifier = b["code_verifier"].as_str().unwrap_or_default();
            if B64URL.encode(Sha256::digest(verifier.as_bytes())) != challenge || b["redirect_uri"].as_str() != Some(redirect.as_str()) {
                s.stat(|st| st.wrong_codes += 1);
                return (StatusCode::FORBIDDEN, Json(json!({"error": "invalid_grant"}))).into_response();
            }
            s.stat(|st| st.sign_ins += 1);
            issue(&s, None)
        }
        Some("refresh_token") => {
            let rt = b["refresh_token"].as_str().unwrap_or_default().to_string();
            if !s.refresh_tokens.lock().unwrap().contains(&rt) {
                s.stat(|st| st.refused_refreshes += 1);
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({"error": "invalid_grant", "error_description": "Unknown or invalid refresh token."})),
                )
                    .into_response();
            }
            s.stat(|st| st.refreshes += 1);
            if s.opts.rotate {
                s.refresh_tokens.lock().unwrap().remove(&rt);
                return issue(&s, None);
            }
            // As SimpliSafe usually answers: a new access token, no new refresh token.
            let at = s.token("fake-ss-at");
            s.access_tokens.lock().unwrap().insert(at.clone());
            Json(json!({ "access_token": at, "expires_in": s.opts.expires_in, "token_type": "Bearer" })).into_response()
        }
        _ => (StatusCode::BAD_REQUEST, Json(json!({"error": "unsupported_grant_type"}))).into_response(),
    }
}

async fn auth_check(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    guard!(s, headers);
    Json(json!({ "userId": UID, "isAdmin": false })).into_response()
}

fn camera_json(s: &Shared, c: &FakeCamera) -> Value {
    let online = !s.offline.lock().unwrap().contains(&c.uuid);
    let closed = s.shutter_closed.lock().unwrap().contains(&c.uuid);
    let shutter = if closed { "closed" } else { "open" };
    json!({
        "uuid": c.uuid, "serial": c.serial, "uid": UID, "sid": c.sid, "model": c.model,
        "status": if online { "online" } else { "offline" },
        "cameraSettings": {
            "cameraName": c.name, "pictureQuality": "1080p", "shutterHome": "open", "shutterAway": "open", "shutterOff": shutter,
            "canStream": false, "canRecord": false, "micEnable": true,
            "admin": { "firmwareVersion": "1.53.4.44377", "webRTCProvider": c.provider, "region": "us-east-1" },
        },
        "cameraStatus": { "firmwareVersion": "1.53.4.44377", "batteryPercentage": if c.battery { json!(94) } else { Value::Null } },
        "supportedFeatures": {
            "providers": { "webrtc": if c.provider == "simplisafe" { "none" } else { "kvs" }, "recording": "kvs", "live": "none" },
            "wired": !c.battery, "battery": c.battery, "doorbell": c.doorbell, "privacyShutter": c.model == "SS003",
            "microphone": true, "speaker": true, "videoEncoding": "h264", "audioEncodings": ["aac"],
        },
        "subscription": { "enabled": true, "planSku": "SSVM1", "storageDays": 30 },
        "currentState": { "online": online, "connected": online },
    })
}

async fn subscriptions(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path(uid): Path<u64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    guard!(s, headers);
    if uid != UID || q.get("activeOnly").map(String::as_str) != Some("true") {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.subscription_reads += 1);
    let system = |sid: u64, name: &str| {
        json!({
            "uid": UID, "sid": sid, "sStatus": 20, "activated": 1_445_034_752u64, "planSku": "SSEDSM2", "planName": "Interactive Monitoring",
            "status": { "hasBaseStation": true, "isActive": true, "monitoring": "Active" },
            "subscriptionFeatures": { "cameraFeatures": { "liveView": true, "maxRecordingCameras": 10, "recordingStorageDays": 30 } },
            "location": { "sid": sid, "name": name, "system": { "serial": format!("FAKEBS{sid}"), "version": 3, "alarmState": "OFF", "isOffline": false,
                "cameras": s.opts.cameras.iter().filter(|c| c.sid == sid).map(|c| camera_json(&s, c)).collect::<Vec<_>>() } },
        })
    };
    Json(json!({ "subscriptions": [system(HOME, "Home"), system(CABIN, "Cabin")] })).into_response()
}

/// The ADTS frames of the tone, and its rate.
fn adts_frames() -> (Vec<Vec<u8>>, u32) {
    let mut out = Vec::new();
    let mut rest = TONE;
    let mut rate = 16000;
    while rest.len() >= 7 {
        let len = (usize::from(rest[3] & 3) << 11) | (usize::from(rest[4]) << 3) | usize::from(rest[5] >> 5);
        if len < 7 || len > rest.len() {
            break;
        }
        if let Some((f, h)) = camstead_cloudkeys::AudioFormat::from_adts(rest) {
            rate = f.sample_rate;
            out.push(rest[h..len].to_vec());
        }
        rest = &rest[len..];
    }
    (out, rate)
}

/// Marks a camera watched while its guard lives.
struct Watched(Arc<Shared>, String, &'static str);

impl Drop for Watched {
    fn drop(&mut self) {
        self.0.watch(&self.1, false);
        let kind = self.2;
        self.0.stat(|st| match kind {
            "flv" => st.flv_now = st.flv_now.saturating_sub(1),
            "livekit" => st.livekit_now = st.livekit_now.saturating_sub(1),
            _ => st.kvs_now = st.kvs_now.saturating_sub(1),
        });
    }
}

async fn flv(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path(uuid): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    guard!(s, headers);
    let Some(cam) = s.camera(&uuid).filter(|c| c.provider == "simplisafe") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if s.offline.lock().unwrap().contains(&uuid) {
        return StatusCode::CONFLICT.into_response();
    }
    if s.shutter_closed.lock().unwrap().contains(&uuid) {
        s.stat(|st| st.shutter_opened += 1);
    }
    if q.get("audioEncoding").map(String::as_str) != Some("AAC") || !q.contains_key("x") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    s.stat(|st| {
        st.flv_views += 1;
        st.flv_now += 1;
    });
    s.watch(&cam.uuid, true);
    let guard = Watched(Arc::clone(&s), cam.uuid.clone(), "flv");
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(32);
    let shared = Arc::clone(&s);
    tokio::spawn(async move {
        let _guard = guard;
        let aus = camstead_cloudkeys::testing::pattern(VideoCodec::H264);
        let (aac, rate) = adts_frames();
        let asc = camstead_cloudkeys::AudioFormat::aac_lc(rate, 1).map(|f| f.asc).unwrap_or_default();
        let mut mux = Muxer::new();
        if tx.send(Ok(Bytes::from(Muxer::header(true, true)))).await.is_err() {
            return;
        }
        let fps = u64::from(camstead_cloudkeys::testing::FPS);
        let start = tokio::time::Instant::now();
        let (mut frame, mut sound) = (0u64, 0u64);
        loop {
            let video_at = Duration::from_millis(frame * 1000 / fps);
            let audio_at = Duration::from_millis(sound * 1024 * 1000 / u64::from(rate));
            tokio::time::sleep_until(start + video_at.min(audio_at)).await;
            let chunk = if video_at <= audio_at {
                let au = &aus[(frame as usize) % aus.len()];
                let key = camstead_cloudkeys::feed::is_keyframe(VideoCodec::H264, au);
                frame += 1;
                if frame.is_multiple_of(10) {
                    shared.stat(|st| st.frames_sent += 10);
                }
                mux.video(video_at.as_millis() as u64, au, key)
            } else {
                let f = &aac[(sound as usize) % aac.len()];
                sound += 1;
                if sound.is_multiple_of(50) {
                    shared.stat(|st| st.sound_sent += 50);
                }
                mux.aac(audio_at.as_millis() as u64, &asc, f)
            };
            if tx.send(Ok(Bytes::from(chunk))).await.is_err() {
                return;
            }
        }
    });
    let stream = futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|c| (c, rx)) });
    ([("content-type", "video/x-flv")], Body::from_stream(stream)).into_response()
}

/// A small JPEG (markers only).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x11]);
    v.extend_from_slice(b"fake simplisafe");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

async fn mjpg(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(uuid): Path<String>) -> Response {
    guard!(s, headers);
    let Some(cam) = s.camera(&uuid).filter(|c| c.provider == "simplisafe") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if s.shutter_closed.lock().unwrap().contains(&cam.uuid) {
        s.stat(|st| st.shutter_opened += 1);
    }
    s.stat(|st| st.pictures += 1);
    let mut body = b"--frame\r\nContent-Type: image/jpeg\r\n\r\n".to_vec();
    body.extend(test_jpeg());
    body.extend_from_slice(b"\r\n--frame\r\n");
    ([("content-type", "multipart/x-mixed-replace; boundary=frame")], body).into_response()
}

async fn live_view(State(s): State<Arc<Shared>>, headers: HeaderMap, Path((uuid, sid)): Path<(String, u64)>) -> Response {
    guard!(s, headers);
    // SimpliSafe's gateway checks the Host header (2026-09).
    let host = headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if host != s.base() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(cam) = s.camera(&uuid).filter(|c| c.sid == sid && c.provider != "simplisafe") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if s.shutter_closed.lock().unwrap().contains(&cam.uuid) {
        s.stat(|st| st.shutter_opened += 1);
    }
    s.stat(|st| st.live_view_calls += 1);
    let token = s.token("fake-ss-live");
    s.live_tokens.lock().unwrap().insert(token.clone(), cam.uuid.clone());
    let online = if s.offline.lock().unwrap().contains(&cam.uuid) {
        "offline"
    } else {
        "online"
    };
    let base = s.base();
    if cam.provider == "mist" {
        return Json(
            json!({ "liveKitDetails": { "liveKitURL": format!("ws://{base}/livekit"), "userToken": token }, "cameraStatus": online }),
        )
        .into_response();
    }
    let (turn, password) = s.turn.lock().unwrap().clone().expect("a TURN server");
    Json(json!({
        "signedChannelEndpoint": format!(
            "ws://{base}/kvs?X-Amz-ChannelARN=arn%3Aaws%3Akinesisvideo%3Aus-east-1%3A000000000000%3Achannel%2Ffake-{}&X-Amz-ClientId=fake-viewer&X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Expires=299&X-Amz-Signature={token}",
            cam.serial
        ),
        "clientId": "fake-viewer",
        "iceServers": [{ "urls": [format!("turn:{turn}?transport=udp")], "username": TURN_USER, "credential": password }],
    }))
    .into_response()
}

async fn wakeup(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(sid): Path<u64>, Json(b): Json<Value>) -> Response {
    guard!(s, headers);
    if b["wakeAll"] != true {
        return StatusCode::BAD_REQUEST.into_response();
    }
    // Every battery camera of the system wakes: those nobody watches count,
    // and so does any whose shutter is closed (waking may open it).
    let watched = s.watched.lock().unwrap().clone();
    let woken: Vec<&FakeCamera> = s.opts.cameras.iter().filter(|c| c.sid == sid && c.battery).collect();
    let unwatched = woken.iter().filter(|c| watched.get(&c.uuid).copied().unwrap_or(0) == 0).count() as u32;
    let closed = {
        let closed = s.shutter_closed.lock().unwrap();
        woken.iter().filter(|c| closed.contains(&c.uuid)).count() as u32
    };
    // The camera being opened isn't watched yet: one of them is it.
    s.stat(|st| {
        st.wakes += 1;
        st.woken_unwatched += unwatched.saturating_sub(1);
        st.shutter_opened += closed;
    });
    let now_closed: Vec<String> = {
        let mut later = s.close_when_woken.lock().unwrap();
        let mine: Vec<String> = later.iter().filter(|u| woken.iter().any(|c| c.uuid == **u)).cloned().collect();
        later.retain(|u| !mine.contains(u));
        mine
    };
    s.shutter_closed.lock().unwrap().extend(now_closed);
    (StatusCode::ACCEPTED, Json(json!({}))).into_response()
}

#[derive(Deserialize)]
struct LkQuery {
    access_token: String,
    #[serde(default)]
    auto_subscribe: String,
    #[serde(default)]
    protocol: String,
}

async fn livekit_ws(State(s): State<Arc<Shared>>, Query(q): Query<LkQuery>, up: WebSocketUpgrade) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let cam = s.live_tokens.lock().unwrap().remove(&q.access_token);
    let Some(uuid) = cam.filter(|_| q.auto_subscribe == "1" && q.protocol == livekit::PROTOCOL.to_string()) else {
        s.stat(|st| st.livekit_refused += 1);
        return StatusCode::UNAUTHORIZED.into_response();
    };
    up.on_upgrade(move |socket| livekit_session(s, uuid, socket))
}

async fn livekit_session(s: Arc<Shared>, uuid: String, mut socket: WebSocket) {
    let (turn, password) = s.turn.lock().unwrap().clone().expect("a TURN server");
    let ice = vec![crate::api::IceServer {
        urls: vec![format!("turn:{turn}?transport=udp"), format!("turns:{turn}?transport=tcp")],
        username: TURN_USER.into(),
        credential: password,
    }];
    if socket
        .send(WsMessage::Binary(livekit::response::join(&ice, 15).into()))
        .await
        .is_err()
    {
        return;
    }
    s.stat(|st| {
        st.livekit_joins += 1;
        st.livekit_now += 1;
    });
    s.watch(&uuid, true);
    let _guard = Watched(Arc::clone(&s), uuid.clone(), "livekit");
    let (from_tx, from_rx) = mpsc::channel(64);
    let (to_tx, mut to_rx) = mpsc::channel(64);
    let (stop_tx, stop_rx) = oneshot::channel();
    let relay = s.opts.relay_only.then(|| Arc::clone(&s.relayed));
    let counter: Arc<dyn webrtc::Counter> = Arc::clone(&s) as Arc<dyn webrtc::Counter>;
    let mut sender = tokio::spawn(webrtc::sender(
        Side::Offerer,
        from_rx,
        to_tx,
        stop_rx,
        Duration::from_secs(s.opts.livekit_seconds),
        relay,
        counter,
    ));
    let mut stop_tx = Some(stop_tx);
    let ended = loop {
        tokio::select! {
            m = socket.recv() => {
                let Some(Ok(m)) = m else { break Ended::Client };
                let WsMessage::Binary(b) = m else { continue };
                match livekit::request::read(&b) {
                    Some(LkRequest::Answer { sdp, id: 1 }) => { let _ = from_tx.send(FromClient::Answer(sdp)).await; }
                    Some(LkRequest::Trickle { candidate, target }) if target == livekit::SUBSCRIBER => {
                        let _ = from_tx.send(FromClient::Candidate(candidate)).await;
                    }
                    Some(LkRequest::Ping) => {
                        let _ = socket.send(WsMessage::Binary(livekit::response::pong(0).into())).await;
                    }
                    Some(LkRequest::Leave) => break Ended::Client,
                    _ => {}
                }
            }
            o = to_rx.recv() => {
                let bytes = match o {
                    Some(ToClient::Offer(sdp)) => livekit::response::offer(&sdp, 1),
                    Some(ToClient::Candidate(c)) => livekit::response::trickle(&c, livekit::SUBSCRIBER),
                    Some(ToClient::Answer(_)) => continue,
                    None => continue,
                };
                if socket.send(WsMessage::Binary(bytes.into())).await.is_err() {
                    break Ended::Client;
                }
            }
            r = &mut sender => break r.unwrap_or(Ended::Failed),
        }
    };
    if let Some(t) = stop_tx.take() {
        let _ = t.send(());
    }
    if ended == Ended::Server {
        // The token's ten minutes: the server says leave (CONNECTION_TIMEOUT).
        let _ = socket.send(WsMessage::Binary(livekit::response::leave(14).into())).await;
    }
    let _ = socket.close().await;
    s.stat(|st| match ended {
        Ended::Server => st.livekit_ended_by_server += 1,
        _ => st.livekit_left_by_client += 1,
    });
}

async fn kvs_ws(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>, up: WebSocketUpgrade) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let sig = q.get("X-Amz-Signature").cloned().unwrap_or_default();
    let cam = s.live_tokens.lock().unwrap().remove(&sig);
    let Some(uuid) = cam.filter(|_| q.contains_key("X-Amz-ChannelARN") && q.contains_key("X-Amz-ClientId")) else {
        s.stat(|st| st.kvs_refused += 1);
        return StatusCode::FORBIDDEN.into_response();
    };
    up.on_upgrade(move |socket| kvs_session(s, uuid, socket))
}

fn master(kind: &str, payload: Value) -> String {
    json!({ "senderClientId": "", "messageType": kind, "messagePayload": B64.encode(payload.to_string()) }).to_string()
}

async fn kvs_session(s: Arc<Shared>, uuid: String, mut socket: WebSocket) {
    s.stat(|st| {
        st.kvs_viewers += 1;
        st.kvs_now += 1;
    });
    s.watch(&uuid, true);
    let _guard = Watched(Arc::clone(&s), uuid, "kvs");
    let (from_tx, from_rx) = mpsc::channel(64);
    let (to_tx, mut to_rx) = mpsc::channel(64);
    let (stop_tx, stop_rx) = oneshot::channel();
    let relay = s.opts.relay_only.then(|| Arc::clone(&s.relayed));
    let counter: Arc<dyn webrtc::Counter> = Arc::clone(&s) as Arc<dyn webrtc::Counter>;
    let mut sender = tokio::spawn(webrtc::sender(
        Side::Answerer,
        from_rx,
        to_tx,
        stop_rx,
        Duration::from_secs(3600),
        relay,
        counter,
    ));
    // Kinesis sends empty frames now and then.
    let _ = socket.send(WsMessage::Text(String::new().into())).await;
    let mut stop_tx = Some(stop_tx);
    loop {
        tokio::select! {
            m = socket.recv() => {
                let Some(Ok(m)) = m else { break };
                let WsMessage::Text(t) = m else { continue };
                let Ok(v) = serde_json::from_str::<Value>(t.as_str()) else { continue };
                let payload = v["messagePayload"]
                    .as_str()
                    .and_then(|p| B64.decode(p).ok())
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .unwrap_or(Value::Null);
                match v["action"].as_str() {
                    Some("SDP_OFFER") => {
                        if let Some(sdp) = payload["sdp"].as_str() {
                            let _ = from_tx.send(FromClient::Offer(sdp.to_string())).await;
                        }
                    }
                    Some("ICE_CANDIDATE") => {
                        if let Some(c) = payload["candidate"].as_str() {
                            let _ = from_tx.send(FromClient::Candidate(c.to_string())).await;
                        }
                    }
                    _ => {}
                }
            }
            o = to_rx.recv() => {
                let text = match o {
                    Some(ToClient::Answer(sdp)) => master("SDP_ANSWER", json!({ "type": "answer", "sdp": sdp })),
                    Some(ToClient::Candidate(c)) => master("ICE_CANDIDATE", json!({ "candidate": c, "sdpMid": "0", "sdpMLineIndex": 0 })),
                    Some(ToClient::Offer(_)) | None => continue,
                };
                if socket.send(WsMessage::Text(text.into())).await.is_err() {
                    break;
                }
            }
            _ = &mut sender => break,
        }
    }
    if let Some(t) = stop_tx.take() {
        let _ = t.send(());
    }
    let _ = socket.close().await;
    s.stat(|st| st.kvs_ended += 1);
}

async fn socket_ws(State(s): State<Arc<Shared>>, up: WebSocketUpgrade) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    up.on_upgrade(move |socket| event_socket(s, socket))
}

fn service(kind: &str, data: Value) -> String {
    json!({ "type": kind, "source": "service", "id": "ts:0", "specversion": "1.0", "datacontenttype": "application/json", "data": data })
        .to_string()
}

async fn event_socket(s: Arc<Shared>, mut socket: WebSocket) {
    // The identify first.
    let ok = match tokio::time::timeout(Duration::from_secs(5), socket.recv()).await {
        Ok(Some(Ok(WsMessage::Text(t)))) => serde_json::from_str::<Value>(t.as_str()).is_ok_and(|v| {
            v["type"] == "com.simplisafe.connection.identify"
                && v["data"]["auth"]["schema"] == "bearer"
                && v["data"]["join"][0] == format!("uid:{UID}")
                && v["data"]["auth"]["token"]
                    .as_str()
                    .is_some_and(|t| s.access_tokens.lock().unwrap().contains(t))
        }),
        _ => false,
    };
    if !ok {
        s.stat(|st| st.socket_refused += 1);
        let _ = socket
            .send(WsMessage::Text(service("com.simplisafe.service.error", json!({})).into()))
            .await;
        let _ = socket.close().await;
        return;
    }
    s.stat(|st| {
        st.socket_identifies += 1;
        st.socket_now += 1;
    });
    let mut rx = s.events.subscribe();
    for m in [
        service(
            "com.simplisafe.service.hello",
            json!({ "key": "FakeKey", "timeouts": { "heartbeat": 45000, "inactivity": 30000 } }),
        ),
        service("com.simplisafe.service.registered", json!({})),
        service("com.simplisafe.namespace.subscribed", json!({ "namespace": format!("uid:{UID}") })),
    ] {
        if socket.send(WsMessage::Text(m.into())).await.is_err() {
            break;
        }
    }
    loop {
        tokio::select! {
            m = socket.recv() => match m {
                Some(Ok(WsMessage::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
            e = rx.recv() => match e {
                Ok(v) => {
                    if socket.send(WsMessage::Text(v.to_string().into())).await.is_err() {
                        break;
                    }
                    s.stat(|st| st.events_sent += 1);
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
    s.stat(|st| st.socket_now = st.socket_now.saturating_sub(1));
}

fn send_event(s: &Shared, uuid: &str, cid: u64) {
    let Some(c) = s.camera(uuid) else { return };
    let n = s.next();
    let picture = format!("fakeclip{n}");
    s.pictures.lock().unwrap().insert(picture.clone(), false);
    let base = s.base();
    let (subject, sensor) = if cid == crate::events::CID_DOORBELL {
        ("Doorbell Rang", 15)
    } else {
        ("Camera Detected Motion", 17)
    };
    let v = json!({
        "id": format!("id:{n}"), "time": "2026-10-22T12:00:00.000Z", "type": "com.simplisafe.event.standard", "source": "messagequeue",
        "specversion": "1.0", "datacontenttype": "application/json",
        "data": {
            "eventUuid": format!("fakeevent{n:08}"), "eventId": 900_000 + n, "eventTimestamp": 1_761_134_400u64 + n, "eventCid": cid,
            "zoneCid": "1", "sensorType": sensor, "sensorSerial": c.serial, "sensorName": c.name, "account": "FAKEACCT", "userId": UID, "sid": c.sid,
            "info": format!("\"{}\" {subject}", c.name), "pinName": "", "eventType": "activityCam", "messageSubject": subject,
            "internal": { "type": "pir", "mainCamera": c.uuid, "mainCameraName": c.name },
            "videoStartedBy": c.uuid,
            "video": { c.uuid.clone(): { "clipId": picture, "preroll": 3, "postroll": 7, "recordingType": "KVS", "region": "us-east-1",
                "_links": { "snapshot/jpg": { "href": format!("http://{base}/pictures/{picture}?x=1{{&width}}"), "method": "GET", "templated": true } } } },
        },
    });
    let _ = s.events.send(v);
}

async fn picture(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    guard!(s, headers);
    if !q.contains_key("width") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut p = s.pictures.lock().unwrap();
    let Some(asked) = p.get_mut(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Not uploaded yet the first time.
    if !*asked {
        *asked = true;
        return StatusCode::NOT_FOUND.into_response();
    }
    drop(p);
    s.stat(|st| st.event_pictures += 1);
    ([("content-type", "image/jpeg")], test_jpeg()).into_response()
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(uuid): Path<String>) -> StatusCode {
    send_event(&s, &uuid, crate::events::CID_CAMERA_MOTION);
    StatusCode::NO_CONTENT
}

async fn fake_ding(State(s): State<Arc<Shared>>, Path(uuid): Path<String>) -> StatusCode {
    send_event(&s, &uuid, crate::events::CID_DOORBELL);
    StatusCode::NO_CONTENT
}

async fn fake_shutter(State(s): State<Arc<Shared>>, Path((uuid, closed)): Path<(String, u8)>) -> StatusCode {
    let mut c = s.shutter_closed.lock().unwrap();
    if closed == 1 {
        c.insert(uuid);
    } else {
        c.remove(&uuid);
    }
    StatusCode::NO_CONTENT
}

async fn fake_expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.access_tokens.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_revoke(State(s): State<Arc<Shared>>) -> StatusCode {
    s.access_tokens.lock().unwrap().clear();
    s.refresh_tokens.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_down(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(true, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_up(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(false, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_offline(State(s): State<Arc<Shared>>, Path((uuid, on)): Path<(String, u8)>) -> StatusCode {
    let mut o = s.offline.lock().unwrap();
    if on == 1 {
        o.insert(uuid);
    } else {
        o.remove(&uuid);
    }
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Json<Value> {
    let st = s.stats.lock().unwrap().clone();
    let mut v = serde_json::to_value(st).unwrap_or(Value::Null);
    v["turn"] = serde_json::to_value(s.turn_stats.lock().unwrap().clone()).unwrap_or(Value::Null);
    Json(v)
}
