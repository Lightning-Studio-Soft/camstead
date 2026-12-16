//! A fake Wyze cloud (feature `fake`) for tests, the example and QA,
//! shaped from the clients read for the driver (go2rtc's `pkg/wyze`,
//! wyze-api, wyze-node and wyze-snapshot, MIT; wyze-sdk, Unlicense;
//! docker-wyze-bridge, AGPL, for facts only; no code copied):
//!
//! - the sign-in (`/auth/api/user/login`): the developer key's `apikey`
//!   and `keyid` headers checked, the password hashed three times with
//!   MD5, then Wyze's second step: a text (`/auth/user/login/sendSmsCode`,
//!   its `session_id`), an email (`/auth/v2/user/login/sendEmailCode`) or
//!   an authenticator app's code, as [`Options::mfa`] says, checked on the
//!   second login (`mfa_type`, `verification_id`, `verification_code`);
//! - the app API (`/app/…`): `user/refresh_token` (a new access token and
//!   a new refresh token each time), `v2/home_page/get_object_list` (a Cam
//!   v3, a Video Doorbell v2, a Battery Cam Pro, a Cam Pan v4 and a plug)
//!   and `v2/device/get_event_list`; `2001` for an old access token, the
//!   rate headers on every answer;
//! - the web viewer's `get-streams` (`/web/app/v4/camera/get-streams`):
//!   its `signature2` checked against the body, a Kinesis signalling
//!   address signed for a viewer (the doorbell's encoded twice, as Wyze's
//!   Floodlight Pro sends it), single use;
//! - a Kinesis channel (`/kvs`): a str0m master
//!   (`camstead_cloudkeys::webrtc::sender`: ffmpeg's testsrc2 H.264 and an
//!   Opus tone) that answers the hub's receive-only offer `a=sendrecv`, as
//!   Wyze's cameras do;
//! - thumbnails (`/thumb/{mac}.jpg`, presigned-looking links).
//!
//! The account: `owner@example.com`, `Fake-wyze-pass-1`, the developer key
//! `fake-key-id-0001` / `not-a-real-wyze-api-key-0000000001`, code
//! `135790` (all made up). No real token, id, MAC or address.
//!
//! Controls: `POST /_fake/motion/{mac}?person=1`, `/_fake/ding/{mac}`,
//! `/_fake/expire` (access tokens refused with `2001`), `/_fake/revoke`
//! (refresh tokens refused too), `/_fake/down`, `/_fake/up`,
//! `/_fake/offline/{mac}/{0|1}`, `/_fake/remaining/{n}` (the rate headers'
//! requests left); `GET /_fake/state`.

pub mod camera;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camstead_cloudkeys::webrtc::sender::{self, Counter, Ended, FromClient, Side, ToClient};
use futures::SinkExt;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::auth::{hash_password, web_signature};

pub const EMAIL: &str = "owner@example.com";
pub const PASSWORD: &str = "Fake-wyze-pass-1";
pub const KEY_ID: &str = "fake-key-id-0001";
pub const API_KEY: &str = "not-a-real-wyze-api-key-0000000001";
pub const CODE: &str = "135790";
pub const USER_ID: &str = "fakeuser0001";
/// The cameras' made-up ids (Wyze's are MACs).
pub const CAM: &str = "FAKE0000CAM1";
pub const DOORBELL: &str = "FAKE0000DB02";
pub const BATTERY: &str = "FAKE0000BAT3";
pub const PAN4: &str = "FAKE0000PAN4";

/// How Wyze's second step goes for the fake account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mfa {
    None,
    Sms,
    Email,
    Totp,
}

/// One of the fake account's devices.
#[derive(Debug, Clone)]
pub struct FakeDevice {
    pub mac: String,
    pub name: String,
    pub model: String,
    /// `Camera`, `Doorbell` or another device (`Plug`).
    pub kind: String,
    /// Its TUTK keys at home (ADR 0082), when a fake TUTK camera stands in
    /// for it ([`camera`]); else the list gives made-up keys, a documentation
    /// address and no DTLS, so nothing local is tried.
    pub tutk: Option<FakeTutk>,
}

/// A device's TUTK keys and address, as the device list hands them out.
#[derive(Clone)]
pub struct FakeTutk {
    pub uid: String,
    pub enr: String,
    pub ip: String,
    pub dtls: bool,
}

impl std::fmt::Debug for FakeTutk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeTutk")
            .field("ip", &self.ip)
            .field("dtls", &self.dtls)
            .finish_non_exhaustive()
    }
}

impl FakeDevice {
    pub fn new(mac: &str, name: &str, model: &str, kind: &str) -> Self {
        Self {
            mac: mac.into(),
            name: name.into(),
            model: model.into(),
            kind: kind.into(),
            tutk: None,
        }
    }

    pub fn with_tutk(mut self, tutk: FakeTutk) -> Self {
        self.tutk = Some(tutk);
        self
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub mfa: Mfa,
    pub devices: Vec<FakeDevice>,
    /// Each refresh turns the refresh token over (Wyze's does).
    pub rotate: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mfa: Mfa::Sms,
            devices: vec![
                FakeDevice::new(CAM, "Front Porch", "WYZE_CAKP2JFUS", "Camera"),
                FakeDevice::new(DOORBELL, "Front Door", "HL_DB2", "Camera"),
                FakeDevice::new(BATTERY, "Back Yard", "AN_RSCW", "Camera"),
                FakeDevice::new(PAN4, "Nursery", "HL_PAN4", "Camera"),
                FakeDevice::new("FAKE0000PLG5", "Lamp", "WLPP1", "Plug"),
            ],
            rotate: true,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Logins with the right key and password (both steps).
    pub logins: u32,
    pub refused_logins: u32,
    /// Logins without the developer key, or with another.
    pub key_refused: u32,
    pub codes_sent: u32,
    pub wrong_codes: u32,
    /// Second steps that signed in.
    pub sign_ins: u32,
    pub refreshes: u32,
    pub refused_refreshes: u32,
    /// Calls with an access token the fake had stopped taking (`2001`).
    pub stale_tokens: u32,
    pub device_lists: u32,
    pub event_polls: u32,
    /// `get-streams` calls, by camera (each one is a live view asked for).
    pub streams: HashMap<String, u32>,
    /// `get-streams` calls whose `signature2` didn't match the body.
    pub bad_signatures: u32,
    pub kvs_viewers: u32,
    pub kvs_refused: u32,
    pub kvs_now: u32,
    pub kvs_ended: u32,
    pub pictures: u32,
    pub events_made: u32,
    pub frames_sent: u64,
    pub sound_sent: u64,
}

struct Pending {
    how: String,
    id: String,
}

pub(crate) struct Shared {
    pub opts: Options,
    pub stats: Mutex<Stats>,
    access: Mutex<HashSet<String>>,
    refresh: Mutex<HashSet<String>>,
    /// Second steps waiting: by user.
    pending: Mutex<Option<Pending>>,
    /// Kinesis signatures handed out: → camera.
    live: Mutex<HashMap<String, String>>,
    offline: Mutex<HashSet<String>>,
    events: Mutex<Vec<Value>>,
    remaining: Mutex<u32>,
    down: AtomicBool,
    counter: Mutex<u64>,
    addr: SocketAddr,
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

    fn device(&self, mac: &str) -> Option<FakeDevice> {
        self.opts.devices.iter().find(|d| d.mac == mac).cloned()
    }

    fn tokens(&self) -> Value {
        let access = self.token("faketok");
        let refresh = self.token("fakerfr");
        self.access.lock().unwrap().insert(access.clone());
        self.refresh.lock().unwrap().insert(refresh.clone());
        json!({ "access_token": access, "refresh_token": refresh, "user_id": USER_ID })
    }

    /// Wyze's rate headers.
    fn rate(&self) -> HeaderMap {
        let mut h = HeaderMap::new();
        let left = *self.remaining.lock().unwrap();
        h.insert("x-ratelimit-remaining", HeaderValue::from(left));
        let reset = chrono::Utc::now() + chrono::Duration::seconds(if left <= 10 { 6 } else { 300 });
        let text = reset.format("%a %b %d %H:%M:%S GMT %Y").to_string();
        h.insert("x-ratelimit-reset-by", HeaderValue::from_str(&text).unwrap());
        h
    }
}

impl Counter for Shared {
    fn frames(&self, n: u64) {
        self.stat(|s| s.frames_sent += n);
    }
    fn sound(&self, n: u64) {
        self.stat(|s| s.sound_sent += n);
    }
}

/// A running fake cloud; stops when dropped.
pub struct FakeWyze {
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeWyze {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeWyze {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0).await
    }

    /// On a given port (0: any).
    pub async fn start_on(opts: Options, port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake Wyze cloud");
        let addr = listener.local_addr().unwrap();
        let shared = Arc::new(Shared {
            opts,
            stats: Mutex::new(Stats::default()),
            access: Mutex::new(HashSet::new()),
            refresh: Mutex::new(HashSet::new()),
            pending: Mutex::new(None),
            live: Mutex::new(HashMap::new()),
            offline: Mutex::new(HashSet::new()),
            events: Mutex::new(Vec::new()),
            remaining: Mutex::new(290),
            down: AtomicBool::new(false),
            counter: Mutex::new(0),
            addr,
        });
        let app = Router::new()
            .route("/auth/api/user/login", post(login))
            .route("/auth/user/login/sendSmsCode", post(send_code))
            .route("/auth/v2/user/login/sendEmailCode", post(send_code))
            .route("/app/user/refresh_token", post(refresh))
            .route("/app/v2/home_page/get_object_list", post(object_list))
            .route("/app/v2/device/get_event_list", post(event_list))
            .route("/web/app/v4/camera/get-streams", post(get_streams))
            .route("/kvs", get(kvs_ws))
            .route("/thumb/{file}", get(thumbnail))
            .route("/_fake/motion/{mac}", post(fake_motion))
            .route("/_fake/ding/{mac}", post(fake_ding))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/offline/{mac}/{on}", post(fake_offline))
            .route("/_fake/remaining/{n}", post(fake_remaining))
            .route("/_fake/state", get(fake_state))
            .with_state(Arc::clone(&shared));
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { shared, task }
    }

    pub fn url(&self) -> url::Url {
        url::Url::parse(&format!("http://{}/", self.shared.addr)).unwrap()
    }

    pub fn port(&self) -> u16 {
        self.shared.addr.port()
    }

    pub fn options(&self) -> &Options {
        &self.shared.opts
    }

    /// The driver's options for this fake: its events read every second.
    pub fn driver_options(&self) -> crate::driver::Options {
        let mut o = crate::driver::Options::at(&self.url());
        o.poll_every = Duration::from_secs(1);
        o
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().unwrap().clone()
    }

    pub fn motion(&self, mac: &str, person: bool) {
        add_event(&self.shared, mac, "1", if person { vec![101] } else { vec![] });
    }

    pub fn ding(&self, mac: &str) {
        add_event(&self.shared, mac, "10", vec![]);
    }

    /// Access tokens stop working (`2001`): the next call refreshes.
    pub fn expire(&self) {
        self.shared.access.lock().unwrap().clear();
    }

    /// Every token stops working: the owner signs in again.
    pub fn revoke(&self) {
        self.shared.access.lock().unwrap().clear();
        self.shared.refresh.lock().unwrap().clear();
    }

    pub fn set_down(&self, down: bool) {
        self.shared.down.store(down, Ordering::SeqCst);
    }

    pub fn set_offline(&self, mac: &str, offline: bool) {
        let mut o = self.shared.offline.lock().unwrap();
        if offline {
            o.insert(mac.to_string());
        } else {
            o.remove(mac);
        }
    }

    pub fn set_remaining(&self, n: u32) {
        *self.shared.remaining.lock().unwrap() = n;
    }

    /// The refresh tokens the fake takes now.
    pub fn refresh_tokens(&self) -> Vec<String> {
        let mut v: Vec<String> = self.shared.refresh.lock().unwrap().iter().cloned().collect();
        v.sort();
        v
    }
}

fn add_event(s: &Shared, mac: &str, value: &str, tags: Vec<u64>) {
    let n = s.next();
    let ts = crate::auth::now_ms();
    let model = s.device(mac).map(|d| d.model).unwrap_or_default();
    let base = s.addr;
    s.events.lock().unwrap().push(json!({
        "event_id": format!("fakeevent{n:06}"),
        "device_mac": mac,
        "device_model": model,
        "event_category": 1,
        "event_value": value,
        "event_ts": ts,
        "tag_list": tags,
        "read_state": 0,
        "event_params": {},
        "file_list": [
            { "file_id": format!("fakefile{n}"), "type": 1, "status": 1, "url": format!("http://{base}/thumb/event-{n}.jpg?X-Amz-Signature=fakepicsig") },
            { "file_id": format!("fakeclip{n}"), "type": 2, "status": 1, "url": format!("http://{base}/thumb/event-{n}.mp4") },
        ],
    }));
    s.stat(|st| st.events_made += 1);
}

/// What every call answers while the fake is down.
fn down(s: &Shared) -> Option<Response> {
    s.down
        .load(Ordering::SeqCst)
        .then(|| (StatusCode::SERVICE_UNAVAILABLE, "down").into_response())
}

fn refused(code: &str, msg: &str) -> Value {
    json!({ "code": code, "msg": msg, "data": {} })
}

async fn login(State(s): State<Arc<Shared>>, headers: HeaderMap, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if h("apikey") != API_KEY || h("keyid") != KEY_ID {
        s.stat(|st| st.key_refused += 1);
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "errorCode": 1001, "description": "Invalid api key or key id" })),
        )
            .into_response();
    }
    if b["email"].as_str() != Some(EMAIL) || b["password"].as_str() != Some(hash_password(PASSWORD).as_str()) {
        s.stat(|st| st.refused_logins += 1);
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "errorCode": 1000, "description": "UserNameOrPasswordError" })),
        )
            .into_response();
    }
    s.stat(|st| st.logins += 1);
    if let Some(code) = b["verification_code"].as_str() {
        let ok = s
            .pending
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|p| b["mfa_type"].as_str() == Some(p.how.as_str()) && b["verification_id"].as_str() == Some(p.id.as_str()))
            && code == CODE;
        if !ok {
            s.stat(|st| st.wrong_codes += 1);
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "errorCode": 1001, "description": "Invalid verification code" })),
            )
                .into_response();
        }
        s.pending.lock().unwrap().take();
        s.stat(|st| st.sign_ins += 1);
        return Json(s.tokens()).into_response();
    }
    let (options, details) = match s.opts.mfa {
        Mfa::None => {
            s.stat(|st| st.sign_ins += 1);
            return Json(s.tokens()).into_response();
        }
        Mfa::Sms => (
            json!(["PrimaryPhone"]),
            json!({ "phone_numbers": ["+1 555 010 0189"], "primary_option": "PrimaryPhone" }),
        ),
        Mfa::Email => (json!(["Email"]), json!({ "email": "owner@example.com", "primary_option": "Email" })),
        Mfa::Totp => {
            *s.pending.lock().unwrap() = Some(Pending {
                how: "TotpVerificationCode".into(),
                id: "faketotpapp1".into(),
            });
            (
                json!(["TotpVerificationCode"]),
                json!({ "totp_apps": [{ "app_id": "faketotpapp1", "app_name": "Authenticator" }], "primary_option": "TotpVerificationCode" }),
            )
        }
    };
    Json(json!({
        "access_token": "",
        "refresh_token": "",
        "user_id": USER_ID,
        "mfa_options": options,
        "mfa_details": details,
        "sms_session_id": "fakesmssession",
        "email_session_id": "fakeemailsession",
    }))
    .into_response()
}

async fn send_code(State(s): State<Arc<Shared>>, headers: HeaderMap, uri: axum::http::Uri) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if h("apikey") != API_KEY {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let q = uri.query().unwrap_or_default();
    let (how, session) = if uri.path().ends_with("sendSmsCode") {
        ("PrimaryPhone", "fakesmssession")
    } else {
        ("Email", "fakeemailsession")
    };
    if !q.contains(&format!("sessionId={session}")) || !q.contains(&format!("userId={USER_ID}")) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "errorCode": 1001, "description": "bad session" })),
        )
            .into_response();
    }
    let id = s.token("fakecodesession");
    *s.pending.lock().unwrap() = Some(Pending {
        how: how.into(),
        id: id.clone(),
    });
    s.stat(|st| st.codes_sent += 1);
    Json(json!({ "session_id": id })).into_response()
}

/// Checks an app-API call's access token: `None` when it's taken.
fn stale(s: &Shared, b: &Value) -> Option<Response> {
    let ok = b["access_token"].as_str().is_some_and(|t| s.access.lock().unwrap().contains(t));
    if ok {
        return None;
    }
    s.stat(|st| st.stale_tokens += 1);
    Some((s.rate(), Json(refused("2001", "AccessTokenError"))).into_response())
}

async fn refresh(State(s): State<Arc<Shared>>, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let rt = b["refresh_token"].as_str().unwrap_or_default().to_string();
    if b["app_name"].as_str() != Some("com.hualai.WyzeCam") || !s.refresh.lock().unwrap().contains(&rt) {
        s.stat(|st| st.refused_refreshes += 1);
        return (s.rate(), Json(refused("2002", "RefreshTokenError"))).into_response();
    }
    let access = s.token("faketok");
    s.access.lock().unwrap().insert(access.clone());
    let refresh = if s.opts.rotate {
        let next = s.token("fakerfr");
        let mut set = s.refresh.lock().unwrap();
        set.remove(&rt);
        set.insert(next.clone());
        next
    } else {
        rt
    };
    s.stat(|st| st.refreshes += 1);
    (
        s.rate(),
        Json(json!({ "code": "1", "msg": "SUCCESS", "data": { "access_token": access, "refresh_token": refresh } })),
    )
        .into_response()
}

async fn object_list(State(s): State<Arc<Shared>>, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if let Some(r) = stale(&s, &b) {
        return r;
    }
    s.stat(|st| st.device_lists += 1);
    let base = s.addr;
    let offline = s.offline.lock().unwrap().clone();
    let devices: Vec<Value> = s
        .opts
        .devices
        .iter()
        .map(|d| {
            let t = d.tutk.as_ref();
            json!({
                "mac": d.mac,
                "enr": t.map_or("fakeenr", |t| t.enr.as_str()),
                "nickname": d.name,
                "product_model": d.model,
                "product_type": d.kind,
                "firmware_ver": "4.36.99.9999",
                "conn_state": if offline.contains(&d.mac) { 0 } else { 1 },
                "device_params": {
                    "p2p_id": t.map_or("FAKEP2PID", |t| t.uid.as_str()),
                    "ip": t.map_or("192.0.2.10", |t| t.ip.as_str()),
                    "dtls": i32::from(t.is_some_and(|t| t.dtls)),
                    "electricity": 87,
                    "camera_thumbnails": {
                        "thumbnails_url": format!("http://{base}/thumb/{}.jpg?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Signature=fakethumbsig", d.mac),
                        "thumbnails_ts": crate::auth::now_ms(),
                    },
                },
            })
        })
        .collect();
    (
        s.rate(),
        Json(json!({ "code": "1", "msg": "SUCCESS", "data": { "device_list": devices, "device_group_list": [] } })),
    )
        .into_response()
}

async fn event_list(State(s): State<Arc<Shared>>, Json(b): Json<Value>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if let Some(r) = stale(&s, &b) {
        return r;
    }
    s.stat(|st| st.event_polls += 1);
    let macs: HashSet<&str> = b["device_mac_list"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let begin = b["begin_time"].as_u64().unwrap_or(0);
    let end = b["end_time"].as_u64().unwrap_or(u64::MAX);
    let count = usize::try_from(b["count"].as_u64().unwrap_or(20).min(20)).unwrap_or(20);
    let mut list: Vec<Value> = s
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| {
            let ts = e["event_ts"].as_u64().unwrap_or(0);
            macs.contains(e["device_mac"].as_str().unwrap_or_default()) && ts >= begin && ts <= end
        })
        .cloned()
        .collect();
    list.sort_by_key(|e| std::cmp::Reverse(e["event_ts"].as_u64().unwrap_or(0)));
    list.truncate(count);
    (
        s.rate(),
        Json(json!({ "code": "1", "msg": "SUCCESS", "data": { "event_list": list } })),
    )
        .into_response()
}

async fn get_streams(State(s): State<Arc<Shared>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let access = h("access_token");
    if h("appid") != crate::auth::web::APP_ID || h("authorization") != access {
        return (StatusCode::BAD_REQUEST, Json(refused("1004", "bad app"))).into_response();
    }
    if !s.access.lock().unwrap().contains(&access) {
        s.stat(|st| st.stale_tokens += 1);
        return (s.rate(), Json(refused("2001", "AccessTokenError"))).into_response();
    }
    if h("signature2") != web_signature(&access, &body) {
        s.stat(|st| st.bad_signatures += 1);
        return (s.rate(), Json(refused("1004", "signature error"))).into_response();
    }
    let Ok(b) = serde_json::from_slice::<Value>(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let d = &b["device_list"][0];
    let mac = d["device_id"].as_str().unwrap_or_default().to_string();
    let Some(dev) = s.device(&mac).filter(|x| Some(x.model.as_str()) == d["device_model"].as_str()) else {
        return (s.rate(), Json(refused("1004", "no such device"))).into_response();
    };
    if d["provider"] != "webrtc" || d["parameters"]["use_trickle"] != true || b["nonce"].as_str().is_none() {
        return (s.rate(), Json(refused("1004", "bad parameters"))).into_response();
    }
    *s.stats.lock().unwrap().streams.entry(mac.clone()).or_default() += 1;
    let online = i32::from(!s.offline.lock().unwrap().contains(&mac));
    if dev.model == "HL_PAN4" {
        // Agora only: no Kinesis channel.
        return (
            s.rate(),
            Json(json!({ "code": "1", "data": [{ "device_id": mac, "provider": "lake", "property": { "iot-device::iot-state": online }, "params": {} }] })),
        )
            .into_response();
    }
    let sig = s.token("fakekvssig");
    s.live.lock().unwrap().insert(sig.clone(), mac.clone());
    // The channel's ARN with its colons and slashes encoded, as a signed
    // address has it; the doorbell's once more, as Wyze's Floodlight Pro
    // sends it.
    let arn = format!("arn%3Aaws%3Akinesisvideo%3Aus-west-2%3A000000000000%3Achannel%2Ffake-{mac}%2F1");
    let mut url = format!(
        "ws://{}/kvs?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-ChannelARN={arn}&X-Amz-ClientId=fake-viewer&X-Amz-Credential=FAKEKEY%2F20261023%2Fus-west-2%2Fkinesisvideo%2Faws4_request&X-Amz-Expires=300&X-Amz-Signature={sig}",
        s.addr
    );
    if dev.model == "HL_DB2" {
        url = url.replace('%', "%25");
    }
    (
        s.rate(),
        Json(json!({ "code": "1", "msg": "SUCCESS", "data": [{
            "device_id": mac,
            "provider": "webrtc",
            "property": { "iot-device::iot-state": online, "iot-device::iot-power": 1 },
            "params": {
                "signaling_url": url,
                "ice_servers": [{ "url": "stun:stun.kinesisvideo.us-west-2.amazonaws.com:443", "username": "", "credential": "" }],
                "auth_token": "",
            },
        }] })),
    )
        .into_response()
}

async fn kvs_ws(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>, up: WebSocketUpgrade) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let sig = q.get("X-Amz-Signature").cloned().unwrap_or_default();
    let mac = s.live.lock().unwrap().remove(&sig);
    // A signed address undone once too few times names its ARN with `%3A`
    // still in it: refused, as Kinesis does.
    let arn_ok = q.get("X-Amz-ChannelARN").is_some_and(|a| a.starts_with("arn:aws:kinesisvideo:"));
    let Some(mac) = mac.filter(|_| arn_ok && q.contains_key("X-Amz-ClientId")) else {
        s.stat(|st| st.kvs_refused += 1);
        return StatusCode::FORBIDDEN.into_response();
    };
    up.on_upgrade(move |socket| kvs_session(s, mac, socket))
}

fn master(kind: &str, payload: Value) -> String {
    json!({ "senderClientId": "", "messageType": kind, "messagePayload": B64.encode(payload.to_string()) }).to_string()
}

async fn kvs_session(s: Arc<Shared>, _mac: String, mut socket: WebSocket) {
    s.stat(|st| {
        st.kvs_viewers += 1;
        st.kvs_now += 1;
    });
    let (from_tx, from_rx) = mpsc::channel(64);
    let (to_tx, mut to_rx) = mpsc::channel(64);
    let (stop_tx, stop_rx) = oneshot::channel();
    let counter: Arc<dyn Counter> = Arc::clone(&s) as Arc<dyn Counter>;
    let mut sender = tokio::spawn(sender::sender(
        Side::Answerer,
        from_rx,
        to_tx,
        stop_rx,
        Duration::from_secs(3600),
        None,
        counter,
    ));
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
                    // Wyze's cameras answer a receive-only offer sendrecv.
                    Some(ToClient::Answer(sdp)) => master("SDP_ANSWER", json!({ "type": "answer", "sdp": sdp.replace("a=sendonly", "a=sendrecv") })),
                    Some(ToClient::Candidate(c)) => master("ICE_CANDIDATE", json!({ "candidate": c, "sdpMid": "0", "sdpMLineIndex": 0 })),
                    Some(ToClient::Offer(_)) | None => continue,
                };
                if socket.send(WsMessage::Text(text.into())).await.is_err() {
                    break;
                }
            }
            r = &mut sender => {
                let _: Ended = r.unwrap_or(Ended::Failed);
                break;
            }
        }
    }
    if let Some(t) = stop_tx.take() {
        let _ = t.send(());
    }
    let _ = socket.close().await;
    s.stat(|st| {
        st.kvs_now = st.kvs_now.saturating_sub(1);
        st.kvs_ended += 1;
    });
}

/// A small JPEG (markers only).
pub fn test_jpeg() -> Vec<u8> {
    vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
    ]
}

async fn thumbnail(State(s): State<Arc<Shared>>, Path(file): Path<String>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !file.ends_with(".jpg") {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.pictures += 1);
    ([("content-type", "image/jpeg")], test_jpeg()).into_response()
}

#[derive(serde::Deserialize)]
struct MotionQuery {
    #[serde(default)]
    person: u8,
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(mac): Path<String>, Query(q): Query<MotionQuery>) -> StatusCode {
    add_event(&s, &mac, "1", if q.person == 1 { vec![101] } else { vec![] });
    StatusCode::NO_CONTENT
}

async fn fake_ding(State(s): State<Arc<Shared>>, Path(mac): Path<String>) -> StatusCode {
    add_event(&s, &mac, "10", vec![]);
    StatusCode::NO_CONTENT
}

async fn fake_expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.access.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_revoke(State(s): State<Arc<Shared>>) -> StatusCode {
    s.access.lock().unwrap().clear();
    s.refresh.lock().unwrap().clear();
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

async fn fake_offline(State(s): State<Arc<Shared>>, Path((mac, on)): Path<(String, u8)>) -> StatusCode {
    let mut o = s.offline.lock().unwrap();
    if on == 1 {
        o.insert(mac);
    } else {
        o.remove(&mac);
    }
    StatusCode::NO_CONTENT
}

async fn fake_remaining(State(s): State<Arc<Shared>>, Path(n): Path<u32>) -> StatusCode {
    *s.remaining.lock().unwrap() = n;
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Json<Stats> {
    Json(s.stats.lock().unwrap().clone())
}
