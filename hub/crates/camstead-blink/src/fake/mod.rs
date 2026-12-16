//! A fake Blink cloud (feature `fake`) for tests, the example and QA,
//! shaped from blinkpy's code (MIT): the OAuth pages (`authorize` with
//! PKCE, the sign-in page's CSRF token, the sign-in that asks for the PIN,
//! `2fa/verify`, the redirect with the code) and the token endpoint
//! (`authorization_code` checked against the challenge, refresh tokens that
//! turn over), `tier_info`, the homescreen (a network with a Sync Module and
//! two cameras, a Mini, a doorbell), thumbnails, clips changed since a
//! time, the live-view commands, their status and done; and an immis
//! server ([`immis`]) behind its own certificate authority.
//!
//! The account: `owner@example.com`, `Fake-blink-pass-1`, PIN `135790`
//! (all made up). No real token, id, serial or address.
//!
//! Controls: `POST /_fake/motion/{id}`, `/_fake/ding/{id}`, `/_fake/expire`
//! (access tokens stop working), `/_fake/revoke` (every token),
//! `/_fake/down`, `/_fake/up`, `/_fake/offline/{id}/{0|1}`; `GET
//! /_fake/state`.

pub mod immis;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::Router;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The domain the fake live-view server's certificate names.
pub const DOMAIN: &str = "blink.test";
const ACCOUNT_ID: u64 = 424_242;
const NETWORK_ID: u64 = 7;

/// One of the fake account's devices.
#[derive(Debug, Clone)]
pub struct FakeDevice {
    pub id: u64,
    pub name: String,
    /// `cameras`, `owls` or `doorbells`.
    pub list: &'static str,
    /// `sedona`, `white`, `owl`, `lotus`…
    pub kind: String,
    pub serial: String,
}

impl FakeDevice {
    fn new(id: u64, name: &str, list: &'static str, kind: &str) -> Self {
        Self {
            id,
            name: name.into(),
            list,
            kind: kind.into(),
            serial: format!("FAKEG8T{id:07}"),
        }
    }

    fn media_device(&self) -> &str {
        match self.list {
            "owls" => "owl",
            "doorbells" => "doorbell",
            _ => "camera",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub email: String,
    pub password: String,
    pub pin: String,
    /// Whether Blink asks for its PIN.
    pub pin_needed: bool,
    pub devices: Vec<FakeDevice>,
    pub expires_in: u64,
    /// How long a live view lasts (Blink's `duration`, 300 s without a plan).
    pub duration: u64,
    pub polling_interval: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            email: "owner@example.com".into(),
            password: "Fake-blink-pass-1".into(),
            pin: "135790".into(),
            pin_needed: true,
            devices: vec![
                FakeDevice::new(101, "Back Yard", "cameras", "sedona"),
                FakeDevice::new(102, "Driveway", "cameras", "white"),
                FakeDevice::new(201, "Hallway", "owls", "owl"),
                FakeDevice::new(301, "Front Door", "doorbells", "lotus"),
            ],
            expires_in: 3600,
            duration: 300,
            polling_interval: 15,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub pins_sent: u32,
    pub wrong_pins: u32,
    pub refused_sign_ins: u32,
    pub sign_ins: u32,
    pub refreshes: u32,
    pub refused_refreshes: u32,
    /// `hardware_id`s that weren't UUIDs (Blink answers 406).
    pub bad_hardware_ids: u32,
    pub homescreens: u32,
    pub media_reads: u32,
    pub thumbnails: u32,
    /// Thumbnails asked to be taken anew (never wanted: they wake cameras).
    pub new_thumbnails: u32,
    /// Live views asked for: none before the owner's yes.
    pub live_views: u32,
    pub command_reads: u32,
    pub commands_done: u32,
    pub unauthorized: u32,
    /// The immis server.
    pub immis_logins: u32,
    pub immis_refused: u32,
    pub immis_now: u32,
    pub immis_ended_by_client: u32,
    pub immis_ended_by_server: u32,
    pub keepalives: u32,
    pub latency_reports: u32,
    pub pongs: u32,
    pub frames_sent: u64,
    pub audio_frames_sent: u64,
}

/// An OAuth session (the cookie the pages set).
#[derive(Default, Clone)]
struct OauthSession {
    challenge: String,
    hardware_id: String,
    csrf: String,
    password_ok: bool,
    pin_ok: bool,
}

/// A live view handed out.
#[derive(Clone)]
pub(crate) struct LiveView {
    pub device: u64,
    pub serial: String,
    pub client_id: u32,
    pub running: bool,
}

pub(crate) struct Shared {
    pub opts: Options,
    pub immis_port: u16,
    pub stats: Mutex<Stats>,
    sessions: Mutex<HashMap<String, OauthSession>>,
    /// Authorization codes: code → (challenge, hardware id).
    codes: Mutex<HashMap<String, (String, String)>>,
    refresh_tokens: Mutex<HashSet<String>>,
    access_tokens: Mutex<HashSet<String>>,
    /// Clips, newest last: (created_at, json).
    media: Mutex<Vec<Value>>,
    offline: Mutex<HashSet<u64>>,
    /// Commands: id → its live view, by connection id too.
    pub commands: Mutex<HashMap<u64, LiveView>>,
    pub connections: Mutex<HashMap<String, u64>>,
    down: AtomicBool,
    counter: Mutex<u64>,
}

impl Shared {
    pub fn next(&self) -> u64 {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        *c
    }

    fn token(&self, prefix: &str) -> String {
        format!("{prefix}-{}-{}", self.next(), hex::encode(rand::random::<[u8; 8]>()))
    }

    pub fn stat(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.stats.lock().unwrap());
    }

    fn device(&self, id: u64) -> Option<&FakeDevice> {
        self.opts.devices.iter().find(|d| d.id == id)
    }
}

/// A running fake cloud; stops when dropped.
pub struct FakeBlink {
    addr: SocketAddr,
    shared: Arc<Shared>,
    authority: Arc<camstead_cloudkeys::testing::Authority>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakeBlink {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl FakeBlink {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0, 0).await
    }

    /// On given ports (0: any): the cloud's and the live-view server's.
    pub async fn start_on(opts: Options, port: u16, immis_port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake Blink cloud");
        let addr = listener.local_addr().unwrap();
        let immis_listener = tokio::net::TcpListener::bind(("127.0.0.1", immis_port))
            .await
            .expect("a port for the fake live-view server");
        let immis_port = immis_listener.local_addr().unwrap().port();
        let authority = Arc::new(camstead_cloudkeys::testing::Authority::new(DOMAIN));
        let shared = Arc::new(Shared {
            opts,
            immis_port,
            stats: Mutex::new(Stats::default()),
            sessions: Mutex::new(HashMap::new()),
            codes: Mutex::new(HashMap::new()),
            refresh_tokens: Mutex::new(HashSet::new()),
            access_tokens: Mutex::new(HashSet::new()),
            media: Mutex::new(Vec::new()),
            offline: Mutex::new(HashSet::new()),
            commands: Mutex::new(HashMap::new()),
            connections: Mutex::new(HashMap::new()),
            down: AtomicBool::new(false),
            counter: Mutex::new(0),
        });
        let app = Router::new()
            .route("/oauth/v2/authorize", get(authorize))
            .route("/oauth/v2/signin", get(signin_page).post(signin))
            .route("/oauth/v2/2fa/verify", post(verify_pin))
            .route("/oauth/token", post(token))
            .route("/api/v1/users/tier_info", get(tier_info))
            .route("/api/v3/accounts/{account}/homescreen", get(homescreen))
            .route("/api/v1/accounts/{account}/media/changed", get(media_changed))
            .route(
                "/api/v3/media/accounts/{account}/networks/{network}/{kind}/{id}/thumbnail/thumbnail.jpg",
                get(thumbnail),
            )
            .route("/network/{network}/camera/{id}/thumbnail", post(new_thumbnail))
            .route(
                "/api/v6/accounts/{account}/networks/{network}/cameras/{id}/liveview",
                post(liveview),
            )
            .route("/api/v2/accounts/{account}/networks/{network}/owls/{id}/liveview", post(liveview))
            .route(
                "/api/v2/accounts/{account}/networks/{network}/doorbells/{id}/liveview",
                post(liveview),
            )
            .route("/network/{network}/command/{id}", get(command))
            .route("/network/{network}/command/{id}/done/", post(command_done))
            .route("/_fake/motion/{id}", post(fake_motion))
            .route("/_fake/ding/{id}", post(fake_ding))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/offline/{id}/{on}", post(fake_offline))
            .route("/_fake/state", get(fake_state))
            .with_state(Arc::clone(&shared));
        let web = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let immis_task = tokio::spawn(immis::serve(immis_listener, authority.server_config(), Arc::clone(&shared)));
        Self {
            addr,
            shared,
            authority,
            tasks: vec![web, immis_task],
        }
    }

    pub fn url(&self) -> url::Url {
        url::Url::parse(&format!("http://{}/", self.addr)).unwrap()
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn immis_port(&self) -> u16 {
        self.shared.immis_port
    }

    pub fn options(&self) -> &Options {
        &self.shared.opts
    }

    pub fn authority(&self) -> &camstead_cloudkeys::testing::Authority {
        &self.authority
    }

    /// The driver's options for this fake.
    pub fn driver_options(&self) -> crate::driver::Options {
        crate::driver::Options::at(&self.url(), self.authority.ca.clone(), DOMAIN)
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().unwrap().clone()
    }

    pub fn motion(&self, id: u64) {
        add_clip(&self.shared, id, "pir");
    }

    pub fn ding(&self, id: u64) {
        add_clip(&self.shared, id, "button_press");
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

    pub fn set_offline(&self, id: u64, offline: bool) {
        let mut o = self.shared.offline.lock().unwrap();
        if offline {
            o.insert(id);
        } else {
            o.remove(&id);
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

fn session_of(headers: &HeaderMap) -> Option<String> {
    headers
        .get("cookie")?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|c| c.trim().strip_prefix("_oauth_session=").map(str::to_string))
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

async fn authorize(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    // The first visit: a session for this sign-in.
    if let Some(challenge) = q.get("code_challenge") {
        let hid = q.get("hardware_id").cloned().unwrap_or_default();
        if !is_uuid(&hid) {
            s.stat(|st| st.bad_hardware_ids += 1);
            return StatusCode::NOT_ACCEPTABLE.into_response();
        }
        if q.get("client_id").map(String::as_str) != Some("ios") || q.get("code_challenge_method").map(String::as_str) != Some("S256") {
            return StatusCode::BAD_REQUEST.into_response();
        }
        let sid = s.token("fake-oauth-session");
        s.sessions.lock().unwrap().insert(
            sid.clone(),
            OauthSession {
                challenge: challenge.clone(),
                hardware_id: hid,
                ..OauthSession::default()
            },
        );
        let mut r = (StatusCode::OK, "<html>Blink</html>").into_response();
        r.headers_mut().append(
            "set-cookie",
            HeaderValue::from_str(&format!("_oauth_session={sid}; Path=/; HttpOnly")).unwrap(),
        );
        return r;
    }
    // Again, signed in: the redirect with the code.
    let Some(session) = session_of(&headers).and_then(|sid| s.sessions.lock().unwrap().get(&sid).cloned()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !session.password_ok || (s.opts.pin_needed && !session.pin_ok) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let code = s.token("fake-blink-code");
    s.codes
        .lock()
        .unwrap()
        .insert(code.clone(), (session.challenge.clone(), session.hardware_id.clone()));
    let mut r = StatusCode::FOUND.into_response();
    r.headers_mut().insert(
        "location",
        HeaderValue::from_str(&format!("immedia-blink://applinks.blink.com/signin/callback?code={code}&state=x")).unwrap(),
    );
    r
}

async fn signin_page(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let Some(sid) = session_of(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let csrf = s.token("fake-csrf");
    let mut sessions = s.sessions.lock().unwrap();
    let Some(session) = sessions.get_mut(&sid) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    session.csrf = csrf.clone();
    let html = format!(
        "<html><head><script id=\"oauth-args\" type=\"application/json\">{}</script></head><body>Sign in</body></html>",
        json!({ "csrf-token": csrf, "app_brand": "blink" })
    );
    (StatusCode::OK, [("content-type", "text/html")], html).into_response()
}

#[derive(Deserialize)]
struct SigninForm {
    username: String,
    password: String,
    #[serde(rename = "csrf-token")]
    csrf: String,
}

async fn signin(State(s): State<Arc<Shared>>, headers: HeaderMap, Form(f): Form<SigninForm>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let Some(sid) = session_of(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let mut sessions = s.sessions.lock().unwrap();
    let Some(session) = sessions.get_mut(&sid).filter(|x| !x.csrf.is_empty() && x.csrf == f.csrf) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if f.username.trim().to_lowercase() != s.opts.email || f.password != s.opts.password {
        s.stat(|st| st.refused_sign_ins += 1);
        return (StatusCode::UNAUTHORIZED, Json(json!({"message": "Invalid credentials"}))).into_response();
    }
    session.password_ok = true;
    if s.opts.pin_needed {
        s.stat(|st| st.pins_sent += 1);
        return (
            StatusCode::PRECONDITION_FAILED,
            Json(json!({"tsv_state": "required", "tsv_methods": ["sms"], "next_time_in_secs": 30})),
        )
            .into_response();
    }
    let mut r = StatusCode::FOUND.into_response();
    r.headers_mut().insert("location", HeaderValue::from_static("/oauth/v2/authorize"));
    r
}

#[derive(Deserialize)]
struct PinForm {
    #[serde(rename = "2fa_code")]
    code: String,
    #[serde(rename = "csrf-token")]
    csrf: String,
}

async fn verify_pin(State(s): State<Arc<Shared>>, headers: HeaderMap, Form(f): Form<PinForm>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let Some(sid) = session_of(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let mut sessions = s.sessions.lock().unwrap();
    let Some(session) = sessions.get_mut(&sid).filter(|x| x.password_ok && x.csrf == f.csrf) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if f.code != s.opts.pin {
        s.stat(|st| st.wrong_pins += 1);
        return (StatusCode::BAD_REQUEST, Json(json!({"status": "invalid-code"}))).into_response();
    }
    session.pin_ok = true;
    (StatusCode::CREATED, Json(json!({"status": "auth-completed"}))).into_response()
}

fn issue(s: &Shared) -> Response {
    let rt = s.token("fake-blink-rt");
    let at = s.token("fake-blink-at");
    s.refresh_tokens.lock().unwrap().insert(rt.clone());
    s.access_tokens.lock().unwrap().insert(at.clone());
    Json(json!({ "access_token": at, "refresh_token": rt, "token_type": "Bearer", "expires_in": s.opts.expires_in, "scope": "client" }))
        .into_response()
}

async fn token(State(s): State<Arc<Shared>>, Form(f): Form<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if f.get("client_id").map(String::as_str) != Some("ios") {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_client"}))).into_response();
    }
    let hid = f.get("hardware_id").cloned().unwrap_or_default();
    if !is_uuid(&hid) {
        s.stat(|st| st.bad_hardware_ids += 1);
        return StatusCode::NOT_ACCEPTABLE.into_response();
    }
    match f.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let code = f.get("code").cloned().unwrap_or_default();
            let Some((challenge, code_hid)) = s.codes.lock().unwrap().remove(&code) else {
                return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response();
            };
            let verifier = f.get("code_verifier").cloned().unwrap_or_default();
            if B64URL.encode(Sha256::digest(verifier.as_bytes())) != challenge || code_hid != hid {
                return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))).into_response();
            }
            s.stat(|st| st.sign_ins += 1);
            issue(&s)
        }
        Some("refresh_token") => {
            let rt = f.get("refresh_token").cloned().unwrap_or_default();
            if !s.refresh_tokens.lock().unwrap().remove(&rt) {
                s.stat(|st| st.refused_refreshes += 1);
                return (StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid_grant"}))).into_response();
            }
            s.stat(|st| st.refreshes += 1);
            issue(&s)
        }
        _ => (StatusCode::BAD_REQUEST, Json(json!({"error": "unsupported_grant_type"}))).into_response(),
    }
}

fn authorized(s: &Shared, headers: &HeaderMap) -> bool {
    let ok = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| s.access_tokens.lock().unwrap().contains(t));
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
            return StatusCode::UNAUTHORIZED.into_response();
        }
    };
}

async fn tier_info(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    guard!(s, headers);
    Json(json!({ "tier": "fake1", "account_id": ACCOUNT_ID })).into_response()
}

fn device_json(s: &Shared, d: &FakeDevice) -> Value {
    let online = !s.offline.lock().unwrap().contains(&d.id);
    json!({
        "id": d.id, "name": d.name, "network_id": NETWORK_ID, "type": d.kind, "serial": d.serial,
        "fw_version": "10.62", "status": if online { "online" } else { "offline" }, "enabled": true,
        "battery": if d.list == "owls" { Value::Null } else { json!("ok") },
        "thumbnail": 1_761_152_000u64 + d.id, "issues": [],
    })
}

async fn homescreen(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(account): Path<u64>) -> Response {
    guard!(s, headers);
    if account != ACCOUNT_ID {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.homescreens += 1);
    let list = |name: &str| -> Vec<Value> {
        s.opts
            .devices
            .iter()
            .filter(|d| d.list == name)
            .map(|d| device_json(&s, d))
            .collect()
    };
    Json(json!({
        "account": { "id": ACCOUNT_ID },
        "networks": [{ "id": NETWORK_ID, "name": "Home", "armed": true, "time_zone": "America/New_York" }],
        "sync_modules": [{ "id": 70, "name": "Home", "network_id": NETWORK_ID, "type": "sm2", "status": "online", "serial": "FAKESM0000070" }],
        "cameras": list("cameras"), "owls": list("owls"), "doorbells": list("doorbells"),
        "chimes": [], "sirens": [],
    }))
    .into_response()
}

fn add_clip(s: &Shared, id: u64, source: &str) {
    let Some(d) = s.device(id).cloned() else { return };
    let n = s.next();
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S+00:00").to_string();
    s.media.lock().unwrap().push(json!({
        "id": 900_000 + n, "created_at": now, "updated_at": now, "deleted": false,
        "device": d.media_device(), "device_id": d.id, "device_name": d.name,
        "network_id": NETWORK_ID, "network_name": "Home", "type": "video", "source": source,
        "watched": false, "partial": false, "thumbnail": format!("/api/v2/accounts/{ACCOUNT_ID}/media/thumb/{}", 900_000 + n),
        "media": format!("/api/v2/accounts/{ACCOUNT_ID}/media/clip/{}.mp4", 900_000 + n),
    }));
}

async fn media_changed(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path(account): Path<u64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    guard!(s, headers);
    if account != ACCOUNT_ID {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.media_reads += 1);
    // `since` as Blink writes it (+0000); clips at or after it.
    let since = q
        .get("since")
        .and_then(|v| chrono::DateTime::parse_from_str(v, "%Y-%m-%dT%H:%M:%S%z").ok())
        .map(|t| t.to_utc());
    let media: Vec<Value> = s
        .media
        .lock()
        .unwrap()
        .iter()
        .filter(|m| {
            let at = m["created_at"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
            match (since, at) {
                (Some(since), Some(at)) => at.to_utc() >= since,
                _ => true,
            }
        })
        .rev()
        .cloned()
        .collect();
    Json(json!({ "limit": 25, "purge_id": 0, "refresh_count": 0, "media": media })).into_response()
}

/// A small JPEG (markers only).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x0c]);
    v.extend_from_slice(b"fake blink");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

async fn thumbnail(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path((_account, _network, _kind, id)): Path<(u64, u64, String, u64)>,
) -> Response {
    guard!(s, headers);
    if s.device(id).is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.thumbnails += 1);
    ([("content-type", "image/jpeg")], test_jpeg()).into_response()
}

async fn new_thumbnail(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    guard!(s, headers);
    s.stat(|st| st.new_thumbnails += 1);
    Json(json!({"id": s.next(), "command": "thumbnail", "state_condition": "new"})).into_response()
}

async fn liveview(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path((account, network, id)): Path<(u64, u64, u64)>,
    Json(b): Json<Value>,
) -> Response {
    guard!(s, headers);
    if account != ACCOUNT_ID || network != NETWORK_ID || b["intent"] != "liveview" {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(d) = s.device(id).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if s.offline.lock().unwrap().contains(&id) {
        return (StatusCode::CONFLICT, Json(json!({"message": "Camera is offline", "code": 307}))).into_response();
    }
    s.stat(|st| st.live_views += 1);
    let command = 800_000 + s.next();
    let connection = format!("FAKECONN{:08}", s.next());
    let client_id = 4000 + u32::try_from(s.next()).unwrap_or(0);
    s.commands.lock().unwrap().insert(
        command,
        LiveView {
            device: id,
            serial: d.serial.clone(),
            client_id,
            running: true,
        },
    );
    s.connections.lock().unwrap().insert(connection.clone(), command);
    Json(json!({
        "command_id": command, "join_available": true, "join_state": "available",
        "server": format!("immis://127.0.0.1:{}/{connection}__IMDS_{}?client_id={client_id}", s.immis_port, d.serial),
        "duration": s.opts.duration, "extended_duration": 5400, "continue_interval": s.opts.duration,
        "continue_warning": 0, "polling_interval": s.opts.polling_interval, "submit_logs": true, "new_command": true,
        "media_id": null, "options": { "poor_connection": false },
    }))
    .into_response()
}

async fn command(State(s): State<Arc<Shared>>, headers: HeaderMap, Path((_network, id)): Path<(u64, u64)>) -> Response {
    guard!(s, headers);
    s.stat(|st| st.command_reads += 1);
    let Some(lv) = s.commands.lock().unwrap().get(&id).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Json(json!({
        "status_code": 908, "complete": !lv.running,
        "commands": [{ "id": id, "command": "lv_relay", "device_id": lv.device, "state_condition": if lv.running { "running" } else { "done" } }],
    }))
    .into_response()
}

async fn command_done(State(s): State<Arc<Shared>>, headers: HeaderMap, Path((_network, id)): Path<(u64, u64)>) -> Response {
    guard!(s, headers);
    if let Some(lv) = s.commands.lock().unwrap().get_mut(&id) {
        lv.running = false;
    }
    s.stat(|st| st.commands_done += 1);
    Json(json!({ "message": format!("Command {id} set to :done"), "code": 902 })).into_response()
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(id): Path<u64>) -> StatusCode {
    add_clip(&s, id, "pir");
    StatusCode::NO_CONTENT
}

async fn fake_ding(State(s): State<Arc<Shared>>, Path(id): Path<u64>) -> StatusCode {
    add_clip(&s, id, "button_press");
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

async fn fake_offline(State(s): State<Arc<Shared>>, Path((id, on)): Path<(u64, u8)>) -> StatusCode {
    let mut o = s.offline.lock().unwrap();
    if on == 1 {
        o.insert(id);
    } else {
        o.remove(&id);
    }
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Json<Stats> {
    Json(s.stats.lock().unwrap().clone())
}
