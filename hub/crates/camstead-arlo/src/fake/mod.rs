//! A fake Arlo cloud (feature `fake`) for tests, the example and QA, shaped
//! from ha-eisenberg's and go-arlo's code (MIT): the sign-in host's
//! `/api/auth` (the password in base64), the code by text or email
//! (`getFactors`, `startAuth`, `finishAuth`) and the trusted browser
//! (`startPairingFactor`, then `getFactorId` with its cookie, turned over
//! at each use); the app API's `session/v3`, `v2/users/devices`, `notify`
//! (the base stations' subscriptions, `activityState: idle`) and
//! `startStream` (an RTSP link only for Arlo's iPhone app's user agent);
//! an MQTT broker over WebSocket (`/mqtt`) whose base-station events reach
//! only a session the base station was told to publish to in the last two
//! minutes; the last pictures; and an RTSPS media server ([`media`]) with
//! its own certificate authority.
//!
//! The account: `owner@example.com`, `Fake-arlo-pass-1`, code `246810`
//! (all made up), a SmartHub with two cameras and a doorbell on Wi-Fi
//! alone. No real token, id or address: everything here is made up.
//!
//! Controls: `POST /_fake/motion/{id}?on=1&person=1`, `/_fake/ding/{id}`,
//! `/_fake/expire` (tokens stop working), `/_fake/revoke` (tokens and the
//! trusted browsers), `/_fake/down`, `/_fake/up`, `/_fake/offline/{id}/{0|1}`,
//! `/_fake/mfa/{0|1}`; `GET /_fake/state`.

pub mod media;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::Router;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::mqtt::{Packet, matches};
use media::{Media, MediaStats};

/// The domain the fake media server's certificate names.
pub const DOMAIN: &str = "arlo.test";
const USER_ID: &str = "FAKEUSER-1";

/// One of the fake account's devices.
#[derive(Debug, Clone)]
pub struct FakeDevice {
    pub id: String,
    pub name: String,
    /// `basestation`, `camera`, `doorbell`.
    pub kind: String,
    pub model: String,
    /// Its base station's id (its own for one on Wi-Fi alone).
    pub parent: String,
    pub x_cloud_id: String,
}

impl FakeDevice {
    fn new(id: &str, name: &str, kind: &str, model: &str, parent: &str, xc: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            model: model.into(),
            parent: parent.into(),
            x_cloud_id: xc.into(),
        }
    }

    fn on_base(&self) -> bool {
        self.parent != self.id
    }

    fn topic_kind(&self) -> &str {
        if self.kind == "doorbell" { "doorbells" } else { "cameras" }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub email: String,
    pub password: String,
    pub code: String,
    /// Whether Arlo asks for its code (it hasn't since 2026-10-06).
    pub mfa: bool,
    pub devices: Vec<FakeDevice>,
    /// Tokens' lifetime.
    pub expires_in: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            email: "owner@example.com".into(),
            password: "Fake-arlo-pass-1".into(),
            code: "246810".into(),
            mfa: true,
            devices: vec![
                FakeDevice::new("FAKEBS0001", "Home Base", "basestation", "VMB4540", "FAKEBS0001", "FAKE-XC-1"),
                FakeDevice::new("FAKECAM0001", "Back Yard", "camera", "VMC4040P", "FAKEBS0001", "FAKE-XC-1"),
                FakeDevice::new("FAKECAM0002", "Garage", "camera", "VMC4041P", "FAKEBS0001", "FAKE-XC-1"),
                FakeDevice::new("FAKEDB0001", "Front Door", "doorbell", "AVD2001", "FAKEDB0001", "FAKE-XC-2"),
            ],
            expires_in: 7200,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// `/api/auth` calls with the right password.
    pub auths: u32,
    pub refused_auths: u32,
    /// Codes sent (text or email).
    pub codes_sent: u32,
    pub wrong_codes: u32,
    /// Sign-ins the trusted browser finished without a code.
    pub trusted_sign_ins: u32,
    /// Trusted-browser cookies handed out (each turns the last one over).
    pub trust_cookies: u32,
    pub device_lists: u32,
    /// `startStream` calls that gave a link (none before the owner's yes).
    pub streams_started: u32,
    /// `startStream` asked without Arlo's iPhone app's user agent.
    pub streams_not_mobile: u32,
    /// `activityState: idle` seen.
    pub streams_stopped: u32,
    /// Base-station subscriptions renewed, per base station.
    pub base_pings: HashMap<String, u32>,
    /// Pings sent to a camera on Wi-Fi alone (never wanted: it would wake).
    pub camera_pings: u32,
    pub pictures: u32,
    /// Broker connections now, and refused ones.
    pub broker_now: u32,
    pub broker_refused: u32,
    pub published: u32,
    /// Requests refused for a missing or old token.
    pub unauthorized: u32,
    /// The media server.
    pub playing: u32,
    pub plays: u32,
    pub media_refused: u32,
    pub frames_sent: u64,
    pub audio_frames_sent: u64,
}

struct Shared {
    opts: Options,
    port: u16,
    media_port: u16,
    stats: Mutex<Stats>,
    /// Tokens that work for the app API.
    tokens: Mutex<HashSet<String>>,
    /// Tokens from `/api/auth` waiting for their code: token → nothing yet.
    pre_tokens: Mutex<HashSet<String>>,
    /// Factor auth codes sent: code → the token it belongs to.
    factor_codes: Mutex<HashMap<String, String>>,
    /// Browser auth codes from `finishAuth`, waiting for `startPairingFactor`.
    browser_codes: Mutex<HashSet<String>>,
    /// The trusted browser's cookie value that works now.
    trust: Mutex<Option<String>>,
    offline: Mutex<HashSet<String>>,
    /// When each base station was last told to publish.
    pinged: Mutex<HashMap<String, Instant>>,
    /// Egress tokens per camera.
    streams: Mutex<HashMap<String, Vec<String>>>,
    mfa: AtomicBool,
    down: AtomicBool,
    counter: Mutex<u64>,
    bus: broadcast::Sender<(String, Vec<u8>)>,
    /// Bumped to drop every broker connection (a revoke).
    kick: broadcast::Sender<()>,
    media: Arc<Media>,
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

    fn device(&self, id: &str) -> Option<&FakeDevice> {
        self.opts.devices.iter().find(|d| d.id == id)
    }
}

/// A running fake cloud; stops when dropped.
pub struct FakeArlo {
    addr: SocketAddr,
    shared: Arc<Shared>,
    authority: Arc<camstead_cloudkeys::testing::Authority>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakeArlo {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl FakeArlo {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0, 0).await
    }

    /// On given ports (0: any): the cloud's and the media server's.
    pub async fn start_on(opts: Options, port: u16, media_port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake Arlo cloud");
        let addr = listener.local_addr().unwrap();
        let media_listener = tokio::net::TcpListener::bind(("127.0.0.1", media_port))
            .await
            .expect("a port for the fake media server");
        let media_port = media_listener.local_addr().unwrap().port();
        let authority = Arc::new(camstead_cloudkeys::testing::Authority::new(DOMAIN));
        let media = Arc::new(Media::new());
        let shared = Arc::new(Shared {
            mfa: AtomicBool::new(opts.mfa),
            opts,
            port: addr.port(),
            media_port,
            stats: Mutex::new(Stats::default()),
            tokens: Mutex::new(HashSet::new()),
            pre_tokens: Mutex::new(HashSet::new()),
            factor_codes: Mutex::new(HashMap::new()),
            browser_codes: Mutex::new(HashSet::new()),
            trust: Mutex::new(None),
            offline: Mutex::new(HashSet::new()),
            pinged: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            down: AtomicBool::new(false),
            counter: Mutex::new(0),
            bus: broadcast::channel(256).0,
            kick: broadcast::channel(4).0,
            media: Arc::clone(&media),
        });
        let app = Router::new()
            .route("/api/auth", post(auth))
            .route("/api/getFactorId", post(get_factor_id))
            .route("/api/getFactors", get(get_factors))
            .route("/api/startAuth", post(start_auth))
            .route("/api/finishAuth", post(finish_auth))
            .route("/api/startPairingFactor", post(start_pairing))
            .route("/hmsweb/users/session/v3", get(session_v3))
            .route("/hmsweb/v2/users/devices", get(devices))
            .route("/hmsweb/users/devices/notify/{parent}", post(notify))
            .route("/hmsweb/users/devices/startStream", post(start_stream))
            .route("/_media/last/{file}", get(last_picture))
            .route("/mqtt", get(broker))
            .route("/_fake/motion/{id}", post(fake_motion))
            .route("/_fake/ding/{id}", post(fake_ding))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/offline/{id}/{on}", post(fake_offline))
            .route("/_fake/mfa/{on}", post(fake_mfa))
            .route("/_fake/state", get(fake_state))
            .with_state(Arc::clone(&shared));
        let web = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let media_task = tokio::spawn(media::serve(media_listener, authority.server_config(), media));
        Self {
            addr,
            shared,
            authority,
            tasks: vec![web, media_task],
        }
    }

    /// `http://127.0.0.1:<port>/`, for `Endpoints::at`.
    pub fn url(&self) -> url::Url {
        url::Url::parse(&format!("http://{}/", self.addr)).unwrap()
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn media_port(&self) -> u16 {
        self.shared.media_port
    }

    pub fn options(&self) -> &Options {
        &self.shared.opts
    }

    /// The media server's authority: what a client of the fake trusts.
    pub fn authority(&self) -> &camstead_cloudkeys::testing::Authority {
        &self.authority
    }

    /// The driver's options for this fake.
    pub fn driver_options(&self) -> crate::driver::Options {
        crate::driver::Options::at(&self.url(), self.authority.ca.clone(), DOMAIN)
    }

    pub fn stats(&self) -> Stats {
        stats(&self.shared)
    }

    /// Motion starts (`on`) or ends on a camera; `person`: the smart feed
    /// says a person.
    pub fn motion(&self, id: &str, on: bool, person: bool) {
        motion(&self.shared, id, on, person);
    }

    pub fn ding(&self, id: &str) {
        publish_state(&self.shared, id, json!({ "buttonPressed": true }));
    }

    /// Tokens stop working (the hub signs in again with the trusted
    /// browser, which Arlo turns over).
    pub fn expire(&self) {
        self.shared.tokens.lock().unwrap().clear();
    }

    /// Tokens and the trusted browser stop working (signed out in Arlo's
    /// app): only a sign-in with the code helps.
    pub fn revoke(&self) {
        self.shared.tokens.lock().unwrap().clear();
        *self.shared.trust.lock().unwrap() = None;
        let _ = self.shared.kick.send(());
    }

    pub fn set_down(&self, down: bool) {
        self.shared.down.store(down, Ordering::SeqCst);
        // The broker goes with the rest.
        if down {
            let _ = self.shared.kick.send(());
        }
    }

    pub fn set_offline(&self, id: &str, offline: bool) {
        let mut o = self.shared.offline.lock().unwrap();
        if offline {
            o.insert(id.to_string());
        } else {
            o.remove(id);
        }
    }

    pub fn set_mfa(&self, on: bool) {
        self.shared.mfa.store(on, Ordering::SeqCst);
    }

    /// Tokens that work now (none of them may be in a log).
    pub fn tokens(&self) -> Vec<String> {
        self.shared.tokens.lock().unwrap().iter().cloned().collect()
    }

    /// The trusted browser's cookie value that works now.
    pub fn trust_cookie(&self) -> Option<String> {
        self.shared.trust.lock().unwrap().clone()
    }
}

fn stats(s: &Shared) -> Stats {
    let mut st = s.stats.lock().unwrap().clone();
    let m: MediaStats = s.media.stats.lock().unwrap().clone();
    st.playing = m.playing;
    st.plays = m.plays;
    st.media_refused = m.refused;
    st.frames_sent = m.frames_sent;
    st.audio_frames_sent = m.audio_frames_sent;
    st
}

fn down(s: &Shared) -> Option<Response> {
    s.down
        .load(Ordering::SeqCst)
        .then(|| StatusCode::SERVICE_UNAVAILABLE.into_response())
}

fn meta(code: u16, message: &str, data: Value) -> Json<Value> {
    Json(json!({ "meta": { "code": code, "message": message, "error": code }, "data": data }))
}

/// The ocapi token from `Authorization` (base64 of it).
fn ocapi_token(headers: &HeaderMap) -> Option<String> {
    let v = headers.get("authorization")?.to_str().ok()?;
    String::from_utf8(B64.decode(v).ok()?).ok()
}

fn known(s: &Shared, token: &str) -> bool {
    s.pre_tokens.lock().unwrap().contains(token) || s.tokens.lock().unwrap().contains(token)
}

fn issue(s: &Shared) -> String {
    let t = s.token("fake-arlo-tok");
    s.tokens.lock().unwrap().insert(t.clone());
    t
}

fn trust_set(s: &Shared) -> HeaderValue {
    let v = s.token("fake-trust");
    *s.trust.lock().unwrap() = Some(v.clone());
    s.stat(|st| st.trust_cookies += 1);
    HeaderValue::from_str(&format!("browser_trust_{USER_ID}={v}; Path=/; HttpOnly; Max-Age=1209600")).unwrap()
}

fn trusted(s: &Shared, headers: &HeaderMap) -> bool {
    let Some(now) = s.trust.lock().unwrap().clone() else {
        return false;
    };
    headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.split(';').any(|p| p.trim() == format!("browser_trust_{USER_ID}={now}")))
}

async fn auth(State(s): State<Arc<Shared>>, headers: HeaderMap, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if headers.get("x-user-device-id").is_none() || headers.get("auth-version").is_none() {
        return meta(400, "missing headers", Value::Null).into_response();
    }
    let password = b["password"]
        .as_str()
        .and_then(|p| B64.decode(p).ok())
        .and_then(|p| String::from_utf8(p).ok())
        .unwrap_or_default();
    if b["email"].as_str().map(|e| e.trim().to_lowercase()) != Some(s.opts.email.clone()) || password != s.opts.password {
        s.stat(|st| st.refused_auths += 1);
        return meta(401, "Invalid email or password", Value::Null).into_response();
    }
    s.stat(|st| st.auths += 1);
    let issued = chrono_now();
    let mfa = s.mfa.load(Ordering::SeqCst);
    let token = if mfa {
        let t = s.token("fake-arlo-pre");
        s.pre_tokens.lock().unwrap().insert(t.clone());
        t
    } else {
        issue(&s)
    };
    meta(
        200,
        "",
        json!({
            "token": token, "userId": USER_ID, "authenticated": issued, "issued": issued,
            "expiresIn": issued + s.opts.expires_in, "authCompleted": !mfa,
            "MFA_State": if mfa { "ENABLED" } else { "DISABLED" }, "mfa": mfa,
        }),
    )
    .into_response()
}

/// Seconds since the Unix epoch (the fake's own clock, for `issued`).
fn chrono_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

async fn get_factor_id(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !ocapi_token(&headers).is_some_and(|t| known(&s, &t)) {
        return meta(401, "Invalid token", Value::Null).into_response();
    }
    if trusted(&s, &headers) {
        meta(200, "", json!({ "factorId": "browser-1" })).into_response()
    } else {
        meta(400, "Invalid factor data", json!({ "error": 9261 })).into_response()
    }
}

async fn get_factors(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !ocapi_token(&headers).is_some_and(|t| known(&s, &t)) {
        return meta(401, "Invalid token", Value::Null).into_response();
    }
    meta(
        200,
        "",
        json!({ "items": [
            { "factorId": "push-1", "factorType": "PUSH", "displayName": "Owner's phone", "factorRole": "PRIMARY" },
            { "factorId": "sms-1", "factorType": "SMS", "displayName": "+1 ***-***-0100", "factorRole": "SECONDARY" },
            { "factorId": "email-1", "factorType": "EMAIL", "displayName": "ow****@example.com", "factorRole": "SECONDARY" },
        ]}),
    )
    .into_response()
}

async fn start_auth(State(s): State<Arc<Shared>>, headers: HeaderMap, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let Some(token) = ocapi_token(&headers).filter(|t| known(&s, t)) else {
        return meta(401, "Invalid token", Value::Null).into_response();
    };
    match b["factorId"].as_str() {
        Some("browser-1") if trusted(&s, &headers) => {
            s.stat(|st| st.trusted_sign_ins += 1);
            let full = issue(&s);
            let mut r = meta(200, "", json!({ "authCompleted": true, "accessToken": { "token": full } })).into_response();
            // The cookie turns over: the old one stops working.
            r.headers_mut().append("set-cookie", trust_set(&s));
            r
        }
        Some("sms-1" | "email-1") => {
            s.stat(|st| st.codes_sent += 1);
            let code = s.token("fake-fac");
            s.factor_codes.lock().unwrap().insert(code.clone(), token);
            meta(200, "", json!({ "factorAuthCode": code })).into_response()
        }
        _ => meta(400, "Invalid factor", Value::Null).into_response(),
    }
}

async fn finish_auth(State(s): State<Arc<Shared>>, headers: HeaderMap, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let token = ocapi_token(&headers).unwrap_or_default();
    let fac = b["factorAuthCode"].as_str().unwrap_or_default().to_string();
    if s.factor_codes.lock().unwrap().get(&fac) != Some(&token) {
        return meta(400, "Invalid factor auth code", Value::Null).into_response();
    }
    if b["otp"].as_str() != Some(s.opts.code.as_str()) {
        s.stat(|st| st.wrong_codes += 1);
        return meta(400, "Invalid OTP", Value::Null).into_response();
    }
    s.factor_codes.lock().unwrap().remove(&fac);
    let full = issue(&s);
    let browser = s.token("fake-bac");
    s.browser_codes.lock().unwrap().insert(browser.clone());
    meta(200, "", json!({ "authCompleted": true, "token": full, "browserAuthCode": browser })).into_response()
}

async fn start_pairing(State(s): State<Arc<Shared>>, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let code = b["factorAuthCode"].as_str().unwrap_or_default();
    if !s.browser_codes.lock().unwrap().remove(code) {
        return meta(400, "Invalid browser auth code", Value::Null).into_response();
    }
    let mut r = meta(200, "", Value::Null).into_response();
    r.headers_mut().append("set-cookie", trust_set(&s));
    r
}

/// The app API's token (raw), when it works.
fn api_token(s: &Shared, headers: &HeaderMap) -> Option<String> {
    let t = headers.get("authorization")?.to_str().ok()?.to_string();
    if s.tokens.lock().unwrap().contains(&t) {
        Some(t)
    } else {
        s.stat(|st| st.unauthorized += 1);
        None
    }
}

fn api_ok(data: Value) -> Response {
    Json(json!({ "success": true, "data": data })).into_response()
}

fn invalid_token() -> Response {
    Json(json!({ "success": false, "data": { "error": "2015", "message": "Invalid Token" } })).into_response()
}

async fn session_v3(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if api_token(&s, &headers).is_none() {
        return invalid_token();
    }
    api_ok(json!({ "mqttUrl": format!("ws://127.0.0.1:{}", s.port), "supportsMultiLocation": true }))
}

fn device_json(s: &Shared, d: &FakeDevice) -> Value {
    let online = !s.offline.lock().unwrap().contains(&d.id);
    let camera = d.kind != "basestation";
    let mut v = json!({
        "deviceId": d.id, "deviceName": d.name, "deviceType": d.kind, "modelId": d.model,
        "parentId": d.parent, "xCloudId": d.x_cloud_id, "uniqueId": format!("{USER_ID}_{}", d.id),
        "userId": USER_ID, "userRole": "OWNER", "state": "provisioned", "interfaceVersion": "4",
        "properties": { "connectionState": if online { "available" } else { "unavailable" }, "swVersion": "1.2.3" },
        "connectivity": { "connected": online, "signalStrength": 4 },
        "allowedMqttTopics": [format!("d/{}/out/{}/{}/#", d.x_cloud_id, d.topic_kind(), d.id)],
    });
    if camera {
        v["properties"]["batteryLevel"] = json!(87);
        v["presignedLastImageUrl"] = json!(format!("http://127.0.0.1:{}/_media/last/{}.jpg", s.port, d.id));
    }
    v
}

async fn devices(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if api_token(&s, &headers).is_none() {
        return invalid_token();
    }
    s.stat(|st| st.device_lists += 1);
    api_ok(Value::Array(s.opts.devices.iter().map(|d| device_json(&s, d)).collect()))
}

async fn notify(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(parent): Path<String>, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if api_token(&s, &headers).is_none() {
        return invalid_token();
    }
    let Some(target) = s.device(&parent).cloned() else {
        return Json(json!({ "success": false, "data": { "error": "2217", "message": "The device does not exist." } })).into_response();
    };
    let resource = b["resource"].as_str().unwrap_or_default();
    if resource.starts_with("subscriptions/") {
        if target.kind == "basestation" {
            s.pinged.lock().unwrap().insert(target.id.clone(), Instant::now());
            s.stat(|st| *st.base_pings.entry(target.id.clone()).or_default() += 1);
        } else {
            s.stat(|st| st.camera_pings += 1);
        }
    } else if let Some(cam) = resource.strip_prefix("cameras/")
        && b["properties"]["activityState"].as_str() == Some("idle")
    {
        s.stat(|st| st.streams_stopped += 1);
        let gone = s.streams.lock().unwrap().remove(cam).unwrap_or_default();
        let mut tokens = s.media.tokens.lock().unwrap();
        for t in gone {
            tokens.remove(&t);
        }
    }
    api_ok(Value::Null)
}

async fn start_stream(State(s): State<Arc<Shared>>, headers: HeaderMap, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if api_token(&s, &headers).is_none() {
        return invalid_token();
    }
    let cam = b["properties"]["cameraId"].as_str().unwrap_or_default().to_string();
    let Some(d) = s.device(&cam).cloned() else {
        return Json(json!({ "success": false, "data": { "error": "2217", "message": "The device does not exist." } })).into_response();
    };
    // Addressed to its base station (ha-eisenberg #24).
    if b["to"].as_str() != Some(d.parent.as_str()) {
        return Json(json!({ "success": false, "data": { "error": "2217", "message": "The device does not exist." } })).into_response();
    }
    if s.offline.lock().unwrap().contains(&cam) {
        return Json(json!({ "success": false, "data": { "error": "4006", "message": "Camera is offline" } })).into_response();
    }
    let mobile = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ua| ua.contains("iPhone") || ua.contains("Android"));
    if !mobile {
        s.stat(|st| st.streams_not_mobile += 1);
        return api_ok(json!({ "url": format!("https://127.0.0.1:{}/dash/{cam}.mpd", s.media_port) }));
    }
    s.stat(|st| st.streams_started += 1);
    let token = s.token("fake-egress");
    s.media.tokens.lock().unwrap().insert(token.clone());
    s.streams.lock().unwrap().entry(cam.clone()).or_default().push(token.clone());
    let n = s.next();
    api_ok(json!({
        "url": format!("rtsp://127.0.0.1:{}/vzmodulelive/{cam}_{n}?egressToken={token}&userAgent=arloMobileClient&cameraId={cam}", s.media_port),
        "bandwidthTestUrl": "", "nextgenServer": false,
    }))
}

/// A small JPEG (markers only; nothing decodes it).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x0b]);
    v.extend_from_slice(b"fake arlo");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

async fn last_picture(State(s): State<Arc<Shared>>, Path(file): Path<String>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let id = file.trim_end_matches(".jpg");
    if s.device(id).is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.pictures += 1);
    ([("content-type", "image/jpeg")], test_jpeg()).into_response()
}

/// A camera's state message, on its topic: published only where Arlo
/// would (a camera on a base station, to a session the base station was
/// told to publish to in the last two minutes).
fn publish_state(s: &Shared, id: &str, properties: Value) {
    let Some(d) = s.device(id).cloned() else { return };
    if d.on_base() {
        let fresh = s
            .pinged
            .lock()
            .unwrap()
            .get(&d.parent)
            .is_some_and(|at| at.elapsed() < Duration::from_secs(120));
        if !fresh {
            return;
        }
    }
    let kind = d.topic_kind();
    let topic = format!("d/{}/out/{kind}/{}/is", d.x_cloud_id, d.id);
    let payload = json!({
        "action": "is", "from": d.id, "to": null, "resource": format!("{kind}/{}", d.id),
        "transId": format!("fake!{}", s.next()), "properties": properties,
    });
    s.stat(|st| st.published += 1);
    let _ = s.bus.send((topic, payload.to_string().into_bytes()));
}

fn motion(s: &Shared, id: &str, on: bool, person: bool) {
    publish_state(s, id, json!({ "motionDetected": on }));
    if on && person {
        let topic = format!("u/{USER_ID}/in/feed/live");
        let payload =
            json!({ "resource": "feedNotification", "properties": { "objCategory": "Person", "uniqueId": format!("{USER_ID}_{id}") } });
        s.stat(|st| st.published += 1);
        let _ = s.bus.send((topic, payload.to_string().into_bytes()));
    }
}

async fn broker(State(s): State<Arc<Shared>>, ws: WebSocketUpgrade) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    ws.protocols(["mqtt"]).on_upgrade(move |socket| broker_session(s, socket))
}

async fn broker_session(s: Arc<Shared>, mut socket: WebSocket) {
    let mut buf = Vec::new();
    let mut subs: Vec<String> = Vec::new();
    let mut bus = s.bus.subscribe();
    let mut kick = s.kick.subscribe();
    let mut connected = false;
    loop {
        tokio::select! {
            m = socket.recv() => {
                let Some(Ok(m)) = m else { break };
                let WsMessage::Binary(b) = m else { continue };
                buf.extend_from_slice(&b);
                while let Ok(Some(p)) = Packet::take(&mut buf) {
                    let reply = match p {
                        Packet::Connect { username, password, .. } => {
                            let ok = username == USER_ID && s.tokens.lock().unwrap().contains(&password);
                            if !ok {
                                s.stat(|st| st.broker_refused += 1);
                                let _ = socket.send(WsMessage::Binary(Packet::ConnAck { code: 5 }.encode().into())).await;
                                return;
                            }
                            connected = true;
                            s.stat(|st| st.broker_now += 1);
                            Some(Packet::ConnAck { code: 0 })
                        }
                        Packet::Subscribe { id, topics } => {
                            let codes = topics.iter().map(|_| 0u8).collect();
                            subs.extend(topics);
                            Some(Packet::SubAck { id, codes })
                        }
                        Packet::PingReq => Some(Packet::PingResp),
                        Packet::Disconnect => None,
                        _ => None,
                    };
                    if let Some(r) = reply && socket.send(WsMessage::Binary(r.encode().into())).await.is_err() {
                        break;
                    }
                }
            }
            msg = bus.recv() => {
                let Ok((topic, payload)) = msg else { continue };
                if connected && subs.iter().any(|f| matches(f, &topic)) {
                    let p = Packet::Publish { topic, payload, id: None };
                    if socket.send(WsMessage::Binary(p.encode().into())).await.is_err() {
                        break;
                    }
                }
            }
            _ = kick.recv() => break,
        }
    }
    if connected {
        s.stat(|st| st.broker_now = st.broker_now.saturating_sub(1));
    }
}

#[derive(serde::Deserialize)]
struct MotionQuery {
    #[serde(default)]
    on: Option<u8>,
    #[serde(default)]
    person: Option<u8>,
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(id): Path<String>, Query(q): Query<MotionQuery>) -> StatusCode {
    motion(&s, &id, q.on.unwrap_or(1) == 1, q.person == Some(1));
    StatusCode::NO_CONTENT
}

async fn fake_ding(State(s): State<Arc<Shared>>, Path(id): Path<String>) -> StatusCode {
    publish_state(&s, &id, json!({ "buttonPressed": true }));
    StatusCode::NO_CONTENT
}

async fn fake_expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.tokens.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_revoke(State(s): State<Arc<Shared>>) -> StatusCode {
    s.tokens.lock().unwrap().clear();
    *s.trust.lock().unwrap() = None;
    let _ = s.kick.send(());
    StatusCode::NO_CONTENT
}

async fn fake_down(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(true, Ordering::SeqCst);
    let _ = s.kick.send(());
    StatusCode::NO_CONTENT
}

async fn fake_up(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(false, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_offline(State(s): State<Arc<Shared>>, Path((id, on)): Path<(String, u8)>) -> StatusCode {
    let mut o = s.offline.lock().unwrap();
    if on == 1 {
        o.insert(id);
    } else {
        o.remove(&id);
    }
    StatusCode::NO_CONTENT
}

async fn fake_mfa(State(s): State<Arc<Shared>>, Path(on): Path<u8>) -> StatusCode {
    s.mfa.store(on == 1, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Json<Stats> {
    Json(stats(&s))
}
