//! A fake Tuya cloud (feature `fake`) for tests, the example and QA,
//! shaped from Tuya's documentation and SDKs (tuya-connector-python,
//! tuya-pulsar-sdk-java, tinytuya; MIT): one data center at one address
//! with
//!
//! - the token API (`GET /v1.0/token?grant_type=1`, `GET /v1.0/token/{refresh}`)
//!   and the business calls (the linked accounts' devices, a page at a
//!   time; the stream allocation), **every request's signature checked** as
//!   Tuya's documentation has it (HMAC-SHA256 under the project's secret),
//!   and its time against the fake's clock;
//! - the message service: Pulsar's WebSocket consumer at
//!   `/ws/v2/consumer/persistent/{id}/out/event/{id}-sub`, its `username`
//!   and `password` headers checked, AES-GCM messages, acknowledgements
//!   counted;
//! - an RTSPS media server ([`media`]) behind its own authority: a link per
//!   allocation, played within 30 s, with a Digest login of its own in the
//!   link (`echo:<password>`), a test pattern and a G.711 tone.
//!
//! The project: Access ID `fakeaccessid00000001`, secret
//! `not-a-real-tuya-secret-000000001` (the one after a reset:
//! `…000000002`), all made up; a linked account with a wired camera, a
//! battery doorbell and a plug. Controls: `POST /_fake/motion/{id}?person=1`,
//! `/_fake/ding/{id}`, `/_fake/expire` (tokens stop working), `/_fake/revoke`
//! (the secret reset on the platform), `/_fake/down`, `/_fake/up`,
//! `/_fake/offline/{id}/{0|1}`, `/_fake/unlink/{0|1}`, `/_fake/plan/{0|1}`
//! (the trial expired); `GET /_fake/state`.

pub mod media;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{OriginalUri, Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::sign;
use media::{Media, MediaStats};

/// The domain the fake media server's certificate names.
pub const DOMAIN: &str = "tuya.test";

/// One of the linked account's devices.
#[derive(Debug, Clone)]
pub struct FakeDevice {
    pub id: String,
    pub name: String,
    pub category: String,
    pub product_name: String,
    pub doorbell: bool,
    pub battery: bool,
}

impl FakeDevice {
    pub fn new(id: &str, name: &str, category: &str, product: &str, doorbell: bool, battery: bool) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            category: category.into(),
            product_name: product.into(),
            doorbell,
            battery,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub access_id: String,
    pub secret: String,
    /// The secret after `/_fake/revoke` (a reset on Tuya's platform).
    pub next_secret: String,
    pub devices: Vec<FakeDevice>,
    /// Tokens' lifetime, seconds.
    pub expire_time: u64,
    /// Devices per page of the list (small, so the paging runs).
    pub page_size: usize,
    /// How long an allocated link may wait for its first play.
    pub link_wait: Duration,
    /// Messages sealed with AES-GCM (else ECB).
    pub gcm: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            access_id: "fakeaccessid00000001".into(),
            secret: "not-a-real-tuya-secret-000000001".into(),
            next_secret: "not-a-real-tuya-secret-000000002".into(),
            devices: vec![
                FakeDevice::new("fakevdevo0000000cam1", "Garage", "sp", "Smart Camera", false, false),
                FakeDevice::new("fakevdevo0000000door", "Front Door", "dghsxj", "Video Doorbell", true, true),
                FakeDevice::new("fakevdevo00000000plg", "Lamp", "cz", "Smart Plug", false, false),
            ],
            expire_time: 7200,
            page_size: 2,
            link_wait: Duration::from_secs(30),
            gcm: true,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Tokens granted (`grant_type=1`).
    pub grants: u32,
    pub refreshes: u32,
    /// Requests whose signature didn't check out (a wrong or old secret).
    pub bad_signatures: u32,
    /// Business calls with a token that doesn't work (any more).
    pub stale_tokens: u32,
    pub device_lists: u32,
    pub device_pages: u32,
    /// Links handed out, per device.
    pub allocations: HashMap<String, u32>,
    pub allocations_offline: u32,
    pub mq_now: u32,
    pub mq_connections: u32,
    pub mq_refused: u32,
    pub published: u32,
    pub acked: u32,
    pub plan_refusals: u32,
    /// The media server.
    pub playing: u32,
    pub plays: u32,
    pub media_refused: u32,
    pub digest_refused: u32,
    pub links_lapsed: u32,
    pub teardowns: u32,
    pub frames_sent: u64,
    pub audio_frames_sent: u64,
}

struct Shared {
    opts: Options,
    media_port: u16,
    secret: Mutex<String>,
    stats: Mutex<Stats>,
    /// Access tokens that work, until when.
    tokens: Mutex<HashMap<String, Instant>>,
    refresh_tokens: Mutex<HashSet<String>>,
    offline: Mutex<HashSet<String>>,
    unlinked: AtomicBool,
    plan_expired: AtomicBool,
    down: AtomicBool,
    counter: Mutex<u64>,
    /// Frames for the consumers (already sealed).
    bus: broadcast::Sender<String>,
    /// Drops every consumer (the cloud down, the secret reset).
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
        format!("{prefix}{}{}", self.next(), hex::encode(rand::random::<[u8; 8]>()))
    }

    fn stat(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.stats.lock().unwrap());
    }

    fn device(&self, id: &str) -> Option<&FakeDevice> {
        self.opts.devices.iter().find(|d| d.id == id)
    }

    fn secret(&self) -> String {
        self.secret.lock().unwrap().clone()
    }
}

/// A running fake cloud; stops when dropped.
pub struct FakeTuya {
    addr: SocketAddr,
    shared: Arc<Shared>,
    authority: Arc<camstead_cloudkeys::testing::Authority>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakeTuya {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl FakeTuya {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0, 0).await
    }

    /// On given ports (0: any): the cloud's and the media server's.
    pub async fn start_on(opts: Options, port: u16, media_port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake Tuya cloud");
        let addr = listener.local_addr().unwrap();
        let media_listener = tokio::net::TcpListener::bind(("127.0.0.1", media_port))
            .await
            .expect("a port for the fake media server");
        let media_port = media_listener.local_addr().unwrap().port();
        let authority = Arc::new(camstead_cloudkeys::testing::Authority::new(DOMAIN));
        let media = Arc::new(Media::new(opts.link_wait));
        let shared = Arc::new(Shared {
            secret: Mutex::new(opts.secret.clone()),
            opts,
            media_port,
            stats: Mutex::new(Stats::default()),
            tokens: Mutex::new(HashMap::new()),
            refresh_tokens: Mutex::new(HashSet::new()),
            offline: Mutex::new(HashSet::new()),
            unlinked: AtomicBool::new(false),
            plan_expired: AtomicBool::new(false),
            down: AtomicBool::new(false),
            counter: Mutex::new(0),
            bus: broadcast::channel(256).0,
            kick: broadcast::channel(4).0,
            media: Arc::clone(&media),
        });
        let app = Router::new()
            .route("/v1.0/token", get(token))
            .route("/v1.0/token/{refresh}", get(refresh))
            .route("/v1.0/iot-01/associated-users/devices", get(devices))
            .route("/v1.0/devices/{id}/stream/actions/allocate", post(allocate))
            .route("/ws/v2/consumer/persistent/{id}/out/{env}/{sub}", get(consumer))
            .route("/_fake/motion/{id}", post(fake_motion))
            .route("/_fake/ding/{id}", post(fake_ding))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/offline/{id}/{on}", post(fake_offline))
            .route("/_fake/unlink/{on}", post(fake_unlink))
            .route("/_fake/plan/{expired}", post(fake_plan))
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

    /// `http://127.0.0.1:<port>/`, for `Cloud::At`.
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

    /// The secret that works now.
    pub fn secret(&self) -> String {
        self.shared.secret()
    }

    pub fn motion(&self, id: &str, person: bool) {
        motion(&self.shared, id, person);
    }

    pub fn ding(&self, id: &str) {
        ding(&self.shared, id);
    }

    pub fn expire(&self) {
        self.shared.tokens.lock().unwrap().clear();
    }

    pub fn revoke(&self) {
        revoke(&self.shared);
    }

    pub fn set_down(&self, down: bool) {
        set_down(&self.shared, down);
    }

    pub fn set_offline(&self, id: &str, offline: bool) {
        set_offline(&self.shared, id, offline);
    }

    pub fn set_unlinked(&self, on: bool) {
        self.shared.unlinked.store(on, Ordering::SeqCst);
    }

    pub fn set_plan_expired(&self, on: bool) {
        self.shared.plan_expired.store(on, Ordering::SeqCst);
    }

    /// Every access and refresh token handed out and still working.
    pub fn tokens(&self) -> Vec<String> {
        let mut v: Vec<String> = self.shared.tokens.lock().unwrap().keys().cloned().collect();
        v.extend(self.shared.refresh_tokens.lock().unwrap().iter().cloned());
        v
    }
}

fn stats(s: &Shared) -> Stats {
    let mut st = s.stats.lock().unwrap().clone();
    let m: MediaStats = s.media.stats.lock().unwrap().clone();
    st.playing = m.playing;
    st.plays = m.plays;
    st.media_refused = m.refused;
    st.digest_refused = m.digest_refused;
    st.links_lapsed = m.lapsed;
    st.teardowns = m.teardowns;
    st.frames_sent = m.frames_sent;
    st.audio_frames_sent = m.audio_frames_sent;
    st
}

/// The fake's own wall clock, ms (Tuya's `t`).
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn ok(result: Value) -> Response {
    Json(json!({ "success": true, "result": result, "t": now_ms(), "tid": format!("fake-tid-{}", now_ms()) })).into_response()
}

fn fail(code: i64, msg: &str) -> Response {
    Json(json!({ "success": false, "code": code, "msg": msg, "t": now_ms(), "tid": format!("fake-tid-{}", now_ms()) })).into_response()
}

fn down(s: &Shared) -> Option<Response> {
    s.down
        .load(Ordering::SeqCst)
        .then(|| StatusCode::SERVICE_UNAVAILABLE.into_response())
}

fn header<'a>(h: &'a HeaderMap, name: &str) -> &'a str {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default()
}

/// Checks a request's signature (and its token, for a business call):
/// the token it used, or Tuya's answer.
fn check(
    s: &Shared,
    method: &Method,
    uri: &axum::http::Uri,
    headers: &HeaderMap,
    body: &[u8],
    business: bool,
) -> Result<Option<String>, Box<Response>> {
    if let Some(r) = down(s) {
        return Err(Box::new(r));
    }
    if header(headers, "client_id") != s.opts.access_id {
        s.stat(|st| st.bad_signatures += 1);
        return Err(Box::new(fail(1005, "clientId is invalid")));
    }
    let t = header(headers, "t");
    let Ok(t_ms) = t.parse::<i64>() else {
        return Err(Box::new(fail(1105, "missing the header t")));
    };
    if (now_ms() - t_ms).abs() > 15 * 60 * 1000 {
        return Err(Box::new(fail(1013, "request time is invalid")));
    }
    if header(headers, "sign_method") != "HMAC-SHA256" {
        return Err(Box::new(fail(1105, "missing the header sign_method")));
    }
    let query: Vec<(String, String)> = uri
        .query()
        .map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let url = sign::url_to_sign(uri.path(), &query);
    let sts = sign::string_to_sign(method.as_str(), body, &[], &url);
    let token = header(headers, "access_token");
    let token = (business && !token.is_empty()).then(|| token.to_string());
    let given = header(headers, "sign");
    if !sign::verify(
        &s.opts.access_id,
        token.as_deref(),
        t,
        header(headers, "nonce"),
        &sts,
        &s.secret(),
        given,
    ) {
        s.stat(|st| st.bad_signatures += 1);
        return Err(Box::new(fail(1004, "sign invalid")));
    }
    if s.plan_expired.load(Ordering::SeqCst) {
        s.stat(|st| st.plan_refusals += 1);
        return Err(Box::new(fail(
            28_841_002,
            "No permissions. Your subscription to cloud development plan has expired.",
        )));
    }
    if business {
        let works = token
            .as_ref()
            .is_some_and(|t| s.tokens.lock().unwrap().get(t).is_some_and(|until| Instant::now() < *until));
        if !works {
            s.stat(|st| st.stale_tokens += 1);
            return Err(Box::new(fail(1010, "token invalid")));
        }
    }
    Ok(token)
}

fn issue(s: &Shared) -> Value {
    let access = s.token("faketok");
    let refresh = s.token("fakerfr");
    s.tokens
        .lock()
        .unwrap()
        .insert(access.clone(), Instant::now() + Duration::from_secs(s.opts.expire_time));
    s.refresh_tokens.lock().unwrap().insert(refresh.clone());
    json!({ "access_token": access, "refresh_token": refresh, "expire_time": s.opts.expire_time, "uid": "fake-developer-uid" })
}

async fn token(State(s): State<Arc<Shared>>, method: Method, OriginalUri(uri): OriginalUri, headers: HeaderMap) -> Response {
    if let Err(r) = check(&s, &method, &uri, &headers, b"", false) {
        return *r;
    }
    if !uri.query().unwrap_or_default().contains("grant_type=1") {
        return fail(1109, "param is illegal, please check it");
    }
    s.stat(|st| st.grants += 1);
    ok(issue(&s))
}

async fn refresh(
    State(s): State<Arc<Shared>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    Path(rt): Path<String>,
) -> Response {
    if let Err(r) = check(&s, &method, &uri, &headers, b"", false) {
        return *r;
    }
    if !s.refresh_tokens.lock().unwrap().remove(&rt) {
        return fail(1012, "token status is invalid");
    }
    s.stat(|st| st.refreshes += 1);
    ok(issue(&s))
}

fn device_json(s: &Shared, d: &FakeDevice) -> Value {
    let online = !s.offline.lock().unwrap().contains(&d.id);
    let mut status = vec![
        json!({"code": "basic_flip", "value": false}),
        json!({"code": "motion_switch", "value": true}),
    ];
    if d.doorbell {
        status.push(json!({"code": "doorbell_pic", "value": ""}));
        status.push(json!({"code": "doorbell_ring_exist", "value": "1"}));
    }
    if d.battery {
        status.push(json!({"code": "wireless_electricity", "value": 87}));
        status.push(json!({"code": "wireless_awake", "value": false}));
    }
    if d.category != "sp" && d.category != "dghsxj" {
        status = vec![json!({"code": "switch_1", "value": true})];
    }
    json!({
        "id": d.id, "name": d.name, "category": d.category, "online": online,
        "product_id": format!("fakepid{}", &d.id[d.id.len() - 4..]), "product_name": d.product_name, "model": "",
        "uid": "fake-app-user-uid", "uuid": format!("fakeuuid{}", &d.id[d.id.len() - 4..]), "owner_id": "fake-home-1",
        "ip": "203.0.113.7", "local_key": "fake-local-key-0", "sub": false, "time_zone": "+00:00",
        "create_time": 1_760_000_000, "active_time": 1_760_000_000, "update_time": 1_761_000_000,
        "icon": "smart/icon/fake.png", "status": status,
    })
}

async fn devices(State(s): State<Arc<Shared>>, method: Method, OriginalUri(uri): OriginalUri, headers: HeaderMap) -> Response {
    if let Err(r) = check(&s, &method, &uri, &headers, b"", true) {
        return *r;
    }
    let all: Vec<&FakeDevice> = if s.unlinked.load(Ordering::SeqCst) {
        Vec::new()
    } else {
        s.opts.devices.iter().collect()
    };
    let query: HashMap<String, String> = uri
        .query()
        .map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let start = query
        .get("last_row_key")
        .and_then(|k| k.strip_prefix("fakerow"))
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0);
    let size = s.opts.page_size.max(1);
    let page: Vec<Value> = all.iter().skip(start).take(size).map(|d| device_json(&s, d)).collect();
    let more = start + size < all.len();
    s.stat(|st| {
        st.device_pages += 1;
        if start == 0 {
            st.device_lists += 1;
        }
    });
    ok(json!({
        "devices": page, "has_more": more, "total": all.len(),
        "last_row_key": if more { format!("fakerow{}", start + size) } else { String::new() },
    }))
}

async fn allocate(
    State(s): State<Arc<Shared>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(r) = check(&s, &method, &uri, &headers, &body, true) {
        return *r;
    }
    let b: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if !b["type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("rtsp")) {
        return fail(1109, "param is illegal, please check it");
    }
    let Some(d) = s.device(&id).cloned() else {
        return fail(40_000_901, "device not exist");
    };
    if s.unlinked.load(Ordering::SeqCst) {
        return fail(1106, "permission deny");
    }
    if s.offline.lock().unwrap().contains(&d.id) {
        s.stat(|st| st.allocations_offline += 1);
        return fail(2001, "device is offline");
    }
    *s.stats.lock().unwrap().allocations.entry(d.id.clone()).or_default() += 1;
    let token = s.token("fakelink");
    let password = s.token("fakepw");
    let sig = format!("{}%2F%2B{}", s.token("fakesig"), s.next());
    s.media.allow(&token, &d.id, &password, &sig);
    ok(json!({
        "url": format!("rtsps://echo:{password}@127.0.0.1:{}/v1/proxy/echo/{}/{token}?signInfo={sig}", s.media_port, d.id),
    }))
}

async fn consumer(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path((id, env, sub)): Path<(String, String, String)>,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let want = crate::mq::password(&s.opts.access_id, &s.secret());
    if id != s.opts.access_id
        || sub != format!("{id}-sub")
        || header(&headers, "username") != s.opts.access_id
        || header(&headers, "password") != want
    {
        s.stat(|st| st.mq_refused += 1);
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if env != "event" {
        return StatusCode::NOT_FOUND.into_response();
    }
    ws.on_upgrade(move |socket| consumer_session(s, socket))
}

async fn consumer_session(s: Arc<Shared>, mut socket: WebSocket) {
    let mut bus = s.bus.subscribe();
    let mut kick = s.kick.subscribe();
    s.stat(|st| {
        st.mq_now += 1;
        st.mq_connections += 1;
    });
    loop {
        tokio::select! {
            m = socket.recv() => {
                let Some(Ok(m)) = m else { break };
                if let WsMessage::Text(t) = m
                    && serde_json::from_str::<Value>(t.as_str()).ok().is_some_and(|v| v["messageId"].is_string())
                {
                    s.stat(|st| st.acked += 1);
                }
            }
            msg = bus.recv() => {
                let Ok(frame) = msg else { continue };
                if socket.send(WsMessage::Text(frame.into())).await.is_err() {
                    break;
                }
            }
            _ = kick.recv() => break,
        }
    }
    s.stat(|st| st.mq_now = st.mq_now.saturating_sub(1));
}

/// A device's data points (protocol 4), sealed for the consumers.
fn publish(s: &Shared, id: &str, status: Vec<Value>) {
    let data = json!({ "dataId": format!("fake-data-{}", s.next()), "devId": id, "productKey": "fakepid", "status": status });
    publish_raw(s, &data, 4);
}

fn publish_raw(s: &Shared, data: &Value, protocol: i64) {
    let id = B64.encode(format!("fake-msg-{}", s.next()));
    let Ok(frame) = crate::mq::frame(&id, data, protocol, now_ms(), &s.secret(), s.opts.gcm) else {
        return;
    };
    s.stat(|st| st.published += 1);
    let _ = s.bus.send(frame);
}

fn alert(cmd: &str, id: &str) -> Value {
    json!(B64.encode(
        json!({ "v": "3.0", "bucket": "fake-storage-pic", "cmd": cmd, "type": "image", "files": [[format!("/{id}/detect/fake.jpeg"), "fakekey"]] }).to_string()
    ))
}

fn motion(s: &Shared, id: &str, person: bool) {
    let t = now_ms();
    publish(
        s,
        id,
        vec![
            json!({ "code": "movement_detect_pic", "value": B64.encode(format!("fake-storage-pic;/{id}/motion.jpeg;fakekey")), "t": t }),
            json!({ "code": "alarm_message", "value": alert(if person { "ipc_human" } else { "ipc_motion" }, id), "t": t }),
        ],
    );
}

fn ding(s: &Shared, id: &str) {
    let t = now_ms();
    publish(
        s,
        id,
        vec![
            json!({ "code": "doorbell_pic", "value": B64.encode(format!("fake-storage-pic;/{id}/press.jpeg;fakekey")), "t": t }),
            json!({ "code": "alarm_message", "value": alert("ipc_doorbell", id), "t": t }),
        ],
    );
}

fn revoke(s: &Shared) {
    *s.secret.lock().unwrap() = s.opts.next_secret.clone();
    s.tokens.lock().unwrap().clear();
    s.refresh_tokens.lock().unwrap().clear();
    let _ = s.kick.send(());
}

fn set_down(s: &Shared, down: bool) {
    s.down.store(down, Ordering::SeqCst);
    if down {
        let _ = s.kick.send(());
        s.media.drop_all();
    }
}

fn set_offline(s: &Shared, id: &str, offline: bool) {
    {
        let mut o = s.offline.lock().unwrap();
        if offline {
            o.insert(id.to_string());
        } else {
            o.remove(id);
        }
    }
    let biz = if offline { "offline" } else { "online" };
    publish_raw(
        s,
        &json!({ "bizCode": biz, "bizData": { "time": now_ms() / 1000 }, "devId": id, "productKey": "fakepid", "ts": now_ms() }),
        20,
    );
}

#[derive(serde::Deserialize)]
struct MotionQuery {
    #[serde(default)]
    person: Option<u8>,
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(id): Path<String>, Query(q): Query<MotionQuery>) -> StatusCode {
    motion(&s, &id, q.person == Some(1));
    StatusCode::NO_CONTENT
}

async fn fake_ding(State(s): State<Arc<Shared>>, Path(id): Path<String>) -> StatusCode {
    ding(&s, &id);
    StatusCode::NO_CONTENT
}

async fn fake_expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.tokens.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_revoke(State(s): State<Arc<Shared>>) -> StatusCode {
    revoke(&s);
    StatusCode::NO_CONTENT
}

async fn fake_down(State(s): State<Arc<Shared>>) -> StatusCode {
    set_down(&s, true);
    StatusCode::NO_CONTENT
}

async fn fake_up(State(s): State<Arc<Shared>>) -> StatusCode {
    set_down(&s, false);
    StatusCode::NO_CONTENT
}

async fn fake_offline(State(s): State<Arc<Shared>>, Path((id, on)): Path<(String, u8)>) -> StatusCode {
    set_offline(&s, &id, on == 1);
    StatusCode::NO_CONTENT
}

async fn fake_unlink(State(s): State<Arc<Shared>>, Path(on): Path<u8>) -> StatusCode {
    s.unlinked.store(on == 1, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_plan(State(s): State<Arc<Shared>>, Path(expired): Path<u8>) -> StatusCode {
    s.plan_expired.store(expired == 1, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Json<Stats> {
    Json(stats(&s))
}
