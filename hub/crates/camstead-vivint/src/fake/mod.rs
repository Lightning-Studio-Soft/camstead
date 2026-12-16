//! A fake Vivint cloud (feature `fake`) for tests, the example and QA,
//! shaped from vivintpy (MIT) and PubNub's public REST documentation, at
//! one address:
//!
//! - the sign-in (`/oauth2/auth` with its cookie, `/idp/api/submit`,
//!   `/idp/api/validate`, `/oauth2/continue` redirecting to the app with a
//!   code, `/oauth2/token` with PKCE checked and refresh tokens turned
//!   over), its code sent by text (`validate`) or asked of an authenticator
//!   (`mfa`), or none;
//! - the API's reads (`/api/authuser`, `/api/systems/{panid}`,
//!   `/api/panel-login/{panid}`, a thumbnail's redirect), the bearer token
//!   checked on each;
//! - PubNub's subscribe (`/pubnub/v2/subscribe/{key}/{channel}/0`), its key
//!   and the account's channel checked, held until a message comes;
//! - two RTSP servers on loopback ([`rtsp`]): the panel's proxy and the
//!   front door camera's own stream, with logins it can turn over.
//!
//! The account (`owner@example.com` / `Fake-vivint-pass-1`, code `246810`)
//! has two systems: "Home" (panel 1234) with a doorbell that has its own
//! stream (28) and a camera reached through the panel only (29), and a door
//! lock; "Cabin" (panel 5678) with a camera (41). **It has no alarm**: no
//! arming, disarming or sounding; any request whose path names one is
//! counted (`alarmRequests`, always 0 from the hub) and refused, as is any
//! write to the API. Every value is made up.
//!
//! Controls: `POST /_fake/motion/{id}?person=1`, `/_fake/ding/{id}`,
//! `/_fake/privacy/{id}/{0|1}`, `/_fake/thumbnail/{id}`, `/_fake/rotate`
//! (the RTSP logins turned over; `?notify=1` tells PubNub), `/_fake/drop`
//! (every RTSP session dropped, the panel rebooting), `/_fake/expire`
//! (access tokens stop working), `/_fake/revoke` (every token, refresh
//! tokens too), `/_fake/down`, `/_fake/up` (the cloud; RTSP stays: it's
//! the LAN), `/_fake/offline/{id}/{0|1}`, `/_fake/mfa/{none|sent|app}`;
//! `GET /_fake/state`.

pub mod rtsp;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Form, OriginalUri, Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::events::SUBSCRIBE_KEY;
use rtsp::{Logins, RtspStats, Server};

pub const EMAIL: &str = "owner@example.com";
pub const PASSWORD: &str = "Fake-vivint-pass-1";
pub const CODE: &str = "246810";
/// The account's user id (made up).
pub const USER_ID: &str = "5f0a1b2c3d4e5f6a7b8c9d0e";
/// The panel's RTSP user and the camera's own.
pub const PANEL_USER: &str = "vivint-panel";
pub const CAMERA_USER: &str = "vivint-cam";

/// Which code the sign-in asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mfa {
    None,
    /// Texted or emailed (`validate`).
    Sent,
    /// An authenticator's (`mfa`).
    App,
}

/// One camera of the account.
#[derive(Debug, Clone)]
pub struct FakeCamera {
    pub id: u64,
    pub panid: u64,
    pub name: String,
    /// Its type (`act`).
    pub kind: String,
    /// It has a stream of its own on the LAN (the camera's server).
    pub own_stream: bool,
    pub doorbell: bool,
}

impl FakeCamera {
    pub fn new(id: u64, panid: u64, name: &str, kind: &str, own_stream: bool, doorbell: bool) -> Self {
        Self {
            id,
            panid,
            name: name.into(),
            kind: kind.into(),
            own_stream,
            doorbell,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub email: String,
    pub password: String,
    pub code: String,
    pub mfa: Mfa,
    /// Access tokens' lifetime, seconds.
    pub expires_in: u64,
    /// Each refresh gives a new refresh token (and the old one stops).
    pub rotate_refresh: bool,
    /// How long a PubNub subscribe is held with nothing to say.
    pub hold: Duration,
    pub systems: Vec<(u64, String)>,
    pub cameras: Vec<FakeCamera>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            code: CODE.into(),
            mfa: Mfa::Sent,
            expires_in: 3600,
            rotate_refresh: true,
            hold: Duration::from_secs(20),
            systems: vec![(1234, "Home".into()), (5678, "Cabin".into())],
            cameras: vec![
                FakeCamera::new(28, 1234, "Front Door", "vivint_dbc350_camera_device", true, true),
                FakeCamera::new(29, 1234, "Backyard", "vivint_odc350_camera_device", false, false),
                FakeCamera::new(41, 5678, "Garage", "vivint_odc300_camera_device", false, false),
            ],
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Passwords taken at `submit`.
    pub sign_ins: u32,
    pub refused_logins: u32,
    pub codes_sent: u32,
    pub codes_refused: u32,
    /// Tokens issued for a code.
    pub exchanges: u32,
    pub refreshes: u32,
    pub refresh_refused: u32,
    /// API calls with a token that doesn't work (any more).
    pub stale_tokens: u32,
    pub api_calls: u32,
    pub systems_read: u32,
    pub panel_logins: u32,
    pub thumbnails: u32,
    pub pubnub_subscribes: u32,
    pub pubnub_refused: u32,
    pub published: u32,
    /// Requests naming the alarm (arming, disarming, sounding): never.
    pub alarm_requests: u32,
    /// Any other write to the API (PUT, POST, DELETE): never.
    pub writes: u32,
    /// The RTSP logins turned over so far.
    pub rotations: u32,
    #[serde(skip)]
    pub panel: RtspStats,
    #[serde(skip)]
    pub camera: RtspStats,
}

/// The RTSP logins of the moment, shared with the servers.
#[derive(Default)]
struct Creds {
    panel: Mutex<HashMap<u64, String>>,
    camera: Mutex<HashMap<u64, String>>,
}

/// A sign-in in progress (its cookie).
#[derive(Debug, Clone)]
struct Flow {
    challenge: String,
    state: String,
    verified: bool,
}

struct Shared {
    opts: Options,
    stats: Mutex<Stats>,
    mfa: Mutex<Mfa>,
    flows: Mutex<HashMap<String, Flow>>,
    /// Authorization codes and the challenge each must match.
    codes: Mutex<HashMap<String, String>>,
    access: Mutex<HashSet<String>>,
    refresh: Mutex<HashSet<String>>,
    creds: Arc<Creds>,
    offline: Mutex<HashSet<u64>>,
    privacy: Mutex<HashSet<u64>>,
    thumbnails: Mutex<HashMap<u64, String>>,
    down: AtomicBool,
    counter: AtomicU64,
    mbc: String,
    /// PubNub's messages, by timetoken.
    messages: Mutex<Vec<(u64, Value)>>,
    notify: tokio::sync::Notify,
    panel_port: u16,
    camera_port: u16,
    panel: Arc<Server>,
    camera: Arc<Server>,
}

impl Shared {
    fn stat(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.stats.lock().unwrap());
    }

    fn token(&self, prefix: &str) -> String {
        format!(
            "{prefix}{}{}",
            self.counter.fetch_add(1, Ordering::SeqCst),
            hex::encode(rand::random::<[u8; 10]>())
        )
    }

    fn camera(&self, id: u64) -> Option<&FakeCamera> {
        self.opts.cameras.iter().find(|c| c.id == id)
    }

    fn timetoken(&self) -> u64 {
        // PubNub's are 17 digits of 100 ns ticks; any rising count serves.
        17_000_000_000_000_000 + self.counter.fetch_add(1, Ordering::SeqCst)
    }

    fn publish(&self, panid: u64, device: Value) {
        let msg = json!({
            "t": "account_partition",
            "op": "u",
            "panid": panid,
            "parid": 1,
            "da": { "d": [device] },
        });
        let tt = self.timetoken();
        self.messages.lock().unwrap().push((tt, msg));
        self.stat(|s| s.published += 1);
        self.notify.notify_waiters();
    }
}

/// A running fake cloud; stops when dropped.
pub struct FakeVivint {
    addr: SocketAddr,
    shared: Arc<Shared>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakeVivint {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

fn password() -> String {
    format!("rtsp-{}", hex::encode(rand::random::<[u8; 8]>()))
}

impl FakeVivint {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0, 0, 0).await
    }

    /// On given ports (0: any): the cloud's, the panel's RTSP and the
    /// camera's own.
    pub async fn start_on(opts: Options, port: u16, panel_port: u16, camera_port: u16) -> Self {
        let bind = |p: u16| async move {
            tokio::net::TcpListener::bind(("127.0.0.1", p))
                .await
                .expect("a port for the fake Vivint")
        };
        let listener = bind(port).await;
        let addr = listener.local_addr().unwrap();
        let panel_listener = bind(panel_port).await;
        let panel_port = panel_listener.local_addr().unwrap().port();
        let camera_listener = bind(camera_port).await;
        let camera_port = camera_listener.local_addr().unwrap().port();
        let creds = Arc::new(Creds::default());
        for (panid, _) in &opts.systems {
            creds.panel.lock().unwrap().insert(*panid, password());
        }
        for c in opts.cameras.iter().filter(|c| c.own_stream) {
            creds.camera.lock().unwrap().insert(c.id, password());
        }
        let cams: Vec<(u64, u64, bool)> = opts.cameras.iter().map(|c| (c.id, c.panid, c.own_stream)).collect();
        let panel_logins: Logins = {
            let (creds, cams) = (Arc::clone(&creds), cams.clone());
            Arc::new(move |path: &str| {
                let id: u64 = path.strip_prefix("/Video-")?.trim_end_matches("_SD").parse().ok()?;
                let (_, panid, _) = cams.iter().find(|c| c.0 == id)?;
                Some((PANEL_USER.to_string(), creds.panel.lock().unwrap().get(panid)?.clone()))
            })
        };
        // The front door's own stream: one camera per server.
        let own = cams.iter().find(|c| c.2).map(|c| c.0);
        let camera_logins: Logins = {
            let creds = Arc::clone(&creds);
            Arc::new(move |path: &str| {
                if !matches!(path, "/stream1" | "/stream2") {
                    return None;
                }
                Some((CAMERA_USER.to_string(), creds.camera.lock().unwrap().get(&own?)?.clone()))
            })
        };
        let panel = Server::new(panel_logins);
        let camera = Server::new(camera_logins);
        let shared = Arc::new(Shared {
            mfa: Mutex::new(opts.mfa),
            opts,
            stats: Mutex::new(Stats::default()),
            flows: Mutex::new(HashMap::new()),
            codes: Mutex::new(HashMap::new()),
            access: Mutex::new(HashSet::new()),
            refresh: Mutex::new(HashSet::new()),
            creds,
            offline: Mutex::new(HashSet::new()),
            privacy: Mutex::new(HashSet::new()),
            thumbnails: Mutex::new(HashMap::new()),
            down: AtomicBool::new(false),
            counter: AtomicU64::new(1),
            mbc: format!("fake-mbc-{}", hex::encode(rand::random::<[u8; 8]>())),
            messages: Mutex::new(Vec::new()),
            notify: tokio::sync::Notify::new(),
            panel_port,
            camera_port,
            panel: Arc::clone(&panel),
            camera: Arc::clone(&camera),
        });
        for c in &shared.opts.cameras {
            shared.thumbnails.lock().unwrap().insert(c.id, "2026-10-23T09:30:00.000Z".into());
        }
        let app = Router::new()
            .route("/oauth2/auth", get(authorize))
            .route("/idp/api/submit", post(submit))
            .route("/idp/api/validate", post(validate))
            .route("/oauth2/continue", get(continue_flow))
            .route("/oauth2/token", post(token))
            .route("/api/authuser", get(authuser))
            .route("/api/systems/{panid}", get(system))
            .route("/api/panel-login/{panid}", get(panel_login))
            .route("/api/{panid}/{parid}/{id}/camera-thumbnail", get(thumbnail))
            .route("/_fake/picture/{id}", get(picture))
            .route("/pubnub/v2/subscribe/{key}/{channel}/{callback}", get(subscribe))
            .route("/_fake/motion/{id}", post(fake_motion))
            .route("/_fake/ding/{id}", post(fake_ding))
            .route("/_fake/privacy/{id}/{on}", post(fake_privacy))
            .route("/_fake/thumbnail/{id}", post(fake_thumbnail))
            .route("/_fake/rotate", post(fake_rotate))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/offline/{id}/{on}", post(fake_offline))
            .route("/_fake/mfa/{kind}", post(fake_mfa))
            .route("/_fake/drop", post(fake_drop))
            .route("/_fake/state", get(fake_state))
            .fallback(fallback)
            .with_state(Arc::clone(&shared));
        let web = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let p = tokio::spawn(rtsp::serve(panel_listener, panel));
        let c = tokio::spawn(rtsp::serve(camera_listener, camera));
        Self {
            addr,
            shared,
            tasks: vec![web, p, c],
        }
    }

    /// `http://127.0.0.1:<port>/`, for `Endpoints::at`.
    pub fn url(&self) -> url::Url {
        url::Url::parse(&format!("http://{}/", self.addr)).unwrap()
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn panel_port(&self) -> u16 {
        self.shared.panel_port
    }

    pub fn camera_port(&self) -> u16 {
        self.shared.camera_port
    }

    pub fn options(&self) -> &Options {
        &self.shared.opts
    }

    /// The driver's options for this fake.
    pub fn driver_options(&self) -> crate::driver::Options {
        crate::driver::Options::at(&self.url())
    }

    pub fn stats(&self) -> Stats {
        stats(&self.shared)
    }

    /// The account's PubNub channel (`mbc`): a secret the hub never logs.
    pub fn mbc(&self) -> &str {
        &self.shared.mbc
    }

    /// The RTSP passwords of the moment (the panels' and the camera's).
    pub fn rtsp_passwords(&self) -> Vec<String> {
        let mut v: Vec<String> = self.shared.creds.panel.lock().unwrap().values().cloned().collect();
        v.extend(self.shared.creds.camera.lock().unwrap().values().cloned());
        v
    }

    pub fn motion(&self, id: u64, person: bool) {
        motion(&self.shared, id, person);
    }

    pub fn ding(&self, id: u64) {
        ding(&self.shared, id);
    }

    pub fn set_privacy(&self, id: u64, on: bool) {
        privacy(&self.shared, id, on);
    }

    pub fn rotate(&self, notify: bool) {
        rotate(&self.shared, notify);
    }

    pub fn expire(&self) {
        self.shared.access.lock().unwrap().clear();
    }

    pub fn revoke(&self) {
        self.shared.access.lock().unwrap().clear();
        self.shared.refresh.lock().unwrap().clear();
    }

    pub fn set_down(&self, down: bool) {
        self.shared.down.store(down, Ordering::SeqCst);
        self.shared.notify.notify_waiters();
    }

    pub fn set_offline(&self, id: u64, offline: bool) {
        set_offline(&self.shared, id, offline);
    }

    pub fn set_mfa(&self, mfa: Mfa) {
        *self.shared.mfa.lock().unwrap() = mfa;
    }

    /// Drops every RTSP session (the panel rebooting).
    pub fn drop_streams(&self) {
        self.shared.panel.generation.fetch_add(1, Ordering::SeqCst);
        self.shared.camera.generation.fetch_add(1, Ordering::SeqCst);
    }
}

fn stats(s: &Shared) -> Stats {
    let mut st = s.stats.lock().unwrap().clone();
    st.panel = s.panel.stats.lock().unwrap().clone();
    st.camera = s.camera.stats.lock().unwrap().clone();
    st
}

fn json_reply(status: StatusCode, v: Value) -> Response {
    (status, [("content-type", "application/json")], v.to_string()).into_response()
}

fn down(s: &Shared) -> Option<Response> {
    s.down
        .load(Ordering::SeqCst)
        .then(|| json_reply(StatusCode::SERVICE_UNAVAILABLE, json!({"message": "down"})))
}

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

const CSRF: &str = "oauth2_authentication_csrf";

async fn authorize(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let ok = q.get("client_id").map(String::as_str) == Some("ios")
        && q.get("redirect_uri").map(String::as_str) == Some(crate::auth::REDIRECT)
        && q.get("code_challenge_method").map(String::as_str) == Some("S256")
        && q.get("response_type").map(String::as_str) == Some("code");
    let (Some(challenge), Some(state), true) = (q.get("code_challenge"), q.get("state"), ok) else {
        return json_reply(StatusCode::BAD_REQUEST, json!({"error": "invalid_request"}));
    };
    let csrf = hex::encode(rand::random::<[u8; 16]>());
    s.flows.lock().unwrap().insert(
        csrf.clone(),
        Flow {
            challenge: challenge.clone(),
            state: state.clone(),
            verified: false,
        },
    );
    (
        StatusCode::OK,
        [
            ("set-cookie", format!("{CSRF}={csrf}; Path=/; HttpOnly")),
            ("content-type", "text/html".to_string()),
        ],
        "<html><body>Vivint sign-in (fake)</body></html>",
    )
        .into_response()
}

fn next_url(csrf: &str) -> Value {
    json!({ "url": format!("/oauth2/continue?flow={csrf}") })
}

async fn submit(State(s): State<Arc<Shared>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let Some(csrf) = cookie(&headers, CSRF).filter(|c| s.flows.lock().unwrap().contains_key(c)) else {
        return json_reply(StatusCode::BAD_REQUEST, json!({"msg": "The sign-in expired"}));
    };
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let right = v["username"].as_str().is_some_and(|u| u.eq_ignore_ascii_case(&s.opts.email))
        && v["password"].as_str() == Some(s.opts.password.as_str());
    if !right {
        s.stat(|st| st.refused_logins += 1);
        return json_reply(StatusCode::UNAUTHORIZED, json!({"msg": "Invalid username and/or password"}));
    }
    // An authenticator's code comes back to `submit`.
    if let Some(code) = v["mfa"].as_str() {
        if code != s.opts.code {
            s.stat(|st| st.codes_refused += 1);
            return json_reply(StatusCode::BAD_REQUEST, json!({"message": "Invalid code"}));
        }
        if let Some(f) = s.flows.lock().unwrap().get_mut(&csrf) {
            f.verified = true;
        }
        return json_reply(StatusCode::OK, next_url(&csrf));
    }
    s.stat(|st| st.sign_ins += 1);
    let mfa = *s.mfa.lock().unwrap();
    match mfa {
        Mfa::None => {
            if let Some(f) = s.flows.lock().unwrap().get_mut(&csrf) {
                f.verified = true;
            }
            json_reply(StatusCode::OK, next_url(&csrf))
        }
        Mfa::Sent => {
            s.stat(|st| st.codes_sent += 1);
            json_reply(StatusCode::OK, json!({"validate": true}))
        }
        Mfa::App => json_reply(StatusCode::OK, json!({"mfa": true})),
    }
}

async fn validate(State(s): State<Arc<Shared>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let Some(csrf) = cookie(&headers, CSRF).filter(|c| s.flows.lock().unwrap().contains_key(c)) else {
        return json_reply(StatusCode::BAD_REQUEST, json!({"message": "The sign-in expired"}));
    };
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let right = v["username"].as_str().is_some_and(|u| u.eq_ignore_ascii_case(&s.opts.email))
        && v["password"].as_str() == Some(s.opts.password.as_str());
    if !right || v["code"].as_str() != Some(s.opts.code.as_str()) {
        s.stat(|st| st.codes_refused += 1);
        return json_reply(StatusCode::BAD_REQUEST, json!({"message": "Invalid code"}));
    }
    if let Some(f) = s.flows.lock().unwrap().get_mut(&csrf) {
        f.verified = true;
    }
    json_reply(StatusCode::OK, next_url(&csrf))
}

async fn continue_flow(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let csrf = q.get("flow").cloned().unwrap_or_default();
    let flow = s.flows.lock().unwrap().get(&csrf).cloned();
    match (flow, cookie(&headers, CSRF)) {
        (Some(f), Some(c)) if c == csrf && f.verified => {
            s.flows.lock().unwrap().remove(&csrf);
            let code = hex::encode(rand::random::<[u8; 16]>());
            s.codes.lock().unwrap().insert(code.clone(), f.challenge);
            let location = format!("{}?code={code}&scope=openid&state={}", crate::auth::REDIRECT, f.state);
            (StatusCode::FOUND, [("location", location)]).into_response()
        }
        _ => json_reply(StatusCode::BAD_REQUEST, json!({"error": "invalid_request"})),
    }
}

fn tokens(s: &Shared) -> Value {
    let access = s.token("vvtok-");
    let refresh = s.token("vvrfr-");
    s.access.lock().unwrap().insert(access.clone());
    s.refresh.lock().unwrap().insert(refresh.clone());
    let id = format!(
        "{}.{}.fake",
        B64URL.encode(br#"{"alg":"none"}"#),
        B64URL.encode(json!({"email": s.opts.email, "sub": USER_ID}).to_string())
    );
    json!({
        "access_token": access,
        "expires_in": s.opts.expires_in,
        "refresh_token": refresh,
        "id_token": id,
        "token_type": "bearer",
        "scope": "openid email devices email_verified",
    })
}

async fn token(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>, Form(f): Form<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let refused = |s: &Shared, refreshing: bool| {
        if refreshing {
            s.stat(|st| st.refresh_refused += 1);
        }
        json_reply(StatusCode::BAD_REQUEST, json!({"error": "invalid_grant"}))
    };
    match f.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let challenge = f.get("code").and_then(|c| s.codes.lock().unwrap().remove(c));
            let verifier = f.get("code_verifier").cloned().unwrap_or_default();
            let ok = f.get("client_id").map(String::as_str) == Some("ios")
                && f.get("redirect_uri").map(String::as_str) == Some(crate::auth::REDIRECT)
                && challenge.is_some_and(|c| c == B64URL.encode(Sha256::digest(verifier.as_bytes())));
            if !ok {
                return refused(&s, false);
            }
            s.stat(|st| st.exchanges += 1);
            json_reply(StatusCode::OK, tokens(&s))
        }
        Some("refresh_token") => {
            let rt = f.get("refresh_token").cloned().unwrap_or_default();
            if q.get("client_id").map(String::as_str) != Some("ios") || !s.refresh.lock().unwrap().contains(&rt) {
                return refused(&s, true);
            }
            s.stat(|st| st.refreshes += 1);
            let mut v = tokens(&s);
            if s.opts.rotate_refresh {
                s.refresh.lock().unwrap().remove(&rt);
            } else {
                // The same refresh token goes on.
                let new = v["refresh_token"].as_str().unwrap_or_default().to_string();
                s.refresh.lock().unwrap().remove(&new);
                v["refresh_token"] = json!(rt);
            }
            json_reply(StatusCode::OK, v)
        }
        _ => refused(&s, false),
    }
}

/// The bearer token checked: `None` when it works.
fn unauthorized(s: &Shared, headers: &HeaderMap) -> Option<Response> {
    if let Some(r) = down(s) {
        return Some(r);
    }
    s.stat(|st| st.api_calls += 1);
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if s.access.lock().unwrap().contains(token) {
        return None;
    }
    s.stat(|st| st.stale_tokens += 1);
    Some(json_reply(StatusCode::UNAUTHORIZED, json!({"message": "unauthorized"})))
}

async fn authuser(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = unauthorized(&s, &headers) {
        return r;
    }
    let systems: Vec<Value> = s
        .opts
        .systems
        .iter()
        .map(|(panid, name)| json!({"panid": panid, "sn": name, "ad": true}))
        .collect();
    json_reply(
        StatusCode::OK,
        json!({
            "u": {"_id": USER_ID, "n": "Fake Owner", "e": s.opts.email, "mbc": s.mbc, "system": systems},
            "is_read_only": false,
            "keep_signed_in": true,
        }),
    )
}

fn device(s: &Shared, c: &FakeCamera) -> Value {
    let panel = |sd: &str| format!("rtsp://127.0.0.1:{}/Video-{}{sd},audio=opus", s.panel_port, c.id);
    let mut d = json!({
        "_id": c.id,
        "t": "camera_device",
        "n": c.name,
        "act": c.kind,
        "ol": !s.offline.lock().unwrap().contains(&c.id),
        "panid": c.panid,
        "cda": c.own_stream,
        "ciu": [panel("")],
        "cius": [panel("_SD")],
        // Vivint's relay: never used by the hub.
        "ceu": [format!("rtsp://livevid.vivint.test:443/fake/8554/Video-{}", c.id)],
        "cpri": s.privacy.lock().unwrap().contains(&c.id),
        "ctd": s.thumbnails.lock().unwrap().get(&c.id).cloned(),
        "sv": "1.0.42",
        "deter_on_duty": false,
    });
    if c.own_stream {
        d["caip"] = json!("127.0.0.1");
        d["cap"] = json!(s.camera_port);
        d["cdp"] = json!("stream1,audio=opus");
        d["cdps"] = json!("stream2,audio=opus");
        d["un"] = json!(CAMERA_USER);
        d["pswd"] = json!(s.creds.camera.lock().unwrap().get(&c.id).cloned());
    }
    if c.doorbell {
        d["caca"] = json!([{"t": 2, "ca": [1]}]);
    }
    d
}

async fn system(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(panid): Path<u64>) -> Response {
    if let Some(r) = unauthorized(&s, &headers) {
        return r;
    }
    if !s.opts.systems.iter().any(|(p, _)| *p == panid) {
        return json_reply(StatusCode::NOT_FOUND, json!({"message": "no such system"}));
    }
    s.stat(|st| st.systems_read += 1);
    let mut d: Vec<Value> = s.opts.cameras.iter().filter(|c| c.panid == panid).map(|c| device(&s, c)).collect();
    // The panel itself and a lock: not cameras.
    d.push(json!({"_id": 1, "t": "primary_touch_link_device", "n": "Panel", "pant": 1}));
    d.push(json!({"_id": 90 + panid % 10, "t": "door_lock_device", "n": "Front Lock", "s": true}));
    json_reply(
        StatusCode::OK,
        json!({"system": {"panid": panid, "par": [{"panid": panid, "parid": 1, "s": 0, "d": d}], "u": []}}),
    )
}

async fn panel_login(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(panid): Path<u64>) -> Response {
    if let Some(r) = unauthorized(&s, &headers) {
        return r;
    }
    let Some(pw) = s.creds.panel.lock().unwrap().get(&panid).cloned() else {
        return json_reply(StatusCode::NOT_FOUND, json!({"message": "no such panel"}));
    };
    s.stat(|st| st.panel_logins += 1);
    json_reply(StatusCode::OK, json!({"n": PANEL_USER, "pswd": pw}))
}

async fn thumbnail(State(s): State<Arc<Shared>>, headers: HeaderMap, Path((_panid, _parid, id)): Path<(u64, u64, u64)>) -> Response {
    if let Some(r) = unauthorized(&s, &headers) {
        return r;
    }
    if s.camera(id).is_none() {
        return json_reply(StatusCode::NOT_FOUND, json!({}));
    }
    (StatusCode::FOUND, [("location", format!("/_fake/picture/{id}"))]).into_response()
}

/// A tiny JPEG (never a camera's picture).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x0d]);
    v.extend_from_slice(b"fake vivint");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

async fn picture(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    // A signed link stands alone: the account's token isn't sent here.
    if headers.contains_key("authorization") {
        return json_reply(StatusCode::BAD_REQUEST, json!({"message": "a token where none belongs"}));
    }
    s.stat(|st| st.thumbnails += 1);
    ([("content-type", "image/jpeg")], test_jpeg()).into_response()
}

async fn subscribe(
    State(s): State<Arc<Shared>>,
    Path((key, channel, _callback)): Path<(String, String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let want = format!("PlatformChannel#{}", s.mbc);
    let uuid_ok = q.get("uuid").is_some_and(|u| *u == format!("pn-{}", USER_ID.to_uppercase()));
    if key != SUBSCRIBE_KEY || channel != want || !uuid_ok {
        s.stat(|st| st.pubnub_refused += 1);
        return json_reply(StatusCode::FORBIDDEN, json!({"status": 403, "error": true, "message": "Forbidden"}));
    }
    s.stat(|st| st.pubnub_subscribes += 1);
    let tt: u64 = q.get("tt").and_then(|t| t.parse().ok()).unwrap_or(0);
    let latest = || s.messages.lock().unwrap().last().map_or(17_000_000_000_000_000, |(t, _)| *t);
    if tt == 0 {
        return json_reply(StatusCode::OK, json!({"t": {"t": latest().to_string(), "r": 1}, "m": []}));
    }
    let deadline = tokio::time::Instant::now() + s.opts.hold;
    loop {
        let notified = s.notify.notified();
        let fresh: Vec<(u64, Value)> = s.messages.lock().unwrap().iter().filter(|(t, _)| *t > tt).cloned().collect();
        if s.down.load(Ordering::SeqCst) {
            return json_reply(StatusCode::SERVICE_UNAVAILABLE, json!({"message": "down"}));
        }
        if !fresh.is_empty() {
            let last = fresh.last().map_or(tt, |(t, _)| *t);
            let m: Vec<Value> = fresh
                .into_iter()
                .map(|(t, d)| json!({"a": "1", "f": 0, "i": "vivint", "p": {"t": t.to_string(), "r": 1}, "k": SUBSCRIBE_KEY, "c": want, "d": d}))
                .collect();
            return json_reply(StatusCode::OK, json!({"t": {"t": last.to_string(), "r": 1}, "m": m}));
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            return json_reply(StatusCode::OK, json!({"t": {"t": tt.to_string(), "r": 1}, "m": []}));
        }
    }
}

/// Anything else: the alarm's and every write are counted and refused.
async fn fallback(State(s): State<Arc<Shared>>, method: Method, uri: OriginalUri) -> Response {
    let path = uri.0.path().to_ascii_lowercase();
    if path.contains("armedstate") || path.contains("alarm") || path.contains("arm") {
        s.stat(|st| st.alarm_requests += 1);
    } else if path.starts_with("/api/") && method != Method::GET {
        s.stat(|st| st.writes += 1);
    }
    json_reply(StatusCode::NOT_FOUND, json!({"message": "the fake has nothing here"}))
}

fn motion(s: &Shared, id: u64, person: bool) {
    let Some(c) = s.camera(id) else { return };
    let mut d = json!({"_id": id, "vdt": true});
    if person {
        d["piv"] = json!(true);
    }
    s.publish(c.panid, d);
}

fn ding(s: &Shared, id: u64) {
    let Some(c) = s.camera(id) else { return };
    s.publish(c.panid, json!({"_id": id, "dng": true}));
}

fn privacy(s: &Shared, id: u64, on: bool) {
    let Some(c) = s.camera(id) else { return };
    if on {
        s.privacy.lock().unwrap().insert(id);
    } else {
        s.privacy.lock().unwrap().remove(&id);
    }
    s.publish(c.panid, json!({"_id": id, "cpri": on}));
}

fn rotate(s: &Shared, notify: bool) {
    for pw in s.creds.panel.lock().unwrap().values_mut() {
        *pw = password();
    }
    for pw in s.creds.camera.lock().unwrap().values_mut() {
        *pw = password();
    }
    s.stat(|st| st.rotations += 1);
    if notify {
        for c in &s.opts.cameras {
            let mut d = json!({"_id": c.id, "ciu": [format!("rtsp://127.0.0.1:{}/Video-{},audio=opus", s.panel_port, c.id)]});
            if c.own_stream {
                d["un"] = json!(CAMERA_USER);
            }
            s.publish(c.panid, d);
        }
    }
}

fn set_offline(s: &Shared, id: u64, offline: bool) {
    let Some(c) = s.camera(id) else { return };
    if offline {
        s.offline.lock().unwrap().insert(id);
    } else {
        s.offline.lock().unwrap().remove(&id);
    }
    s.publish(c.panid, json!({"_id": id, "ol": !offline}));
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(id): Path<u64>, Query(q): Query<HashMap<String, String>>) -> StatusCode {
    motion(&s, id, q.get("person").is_some_and(|p| p == "1"));
    StatusCode::NO_CONTENT
}

async fn fake_ding(State(s): State<Arc<Shared>>, Path(id): Path<u64>) -> StatusCode {
    ding(&s, id);
    StatusCode::NO_CONTENT
}

async fn fake_privacy(State(s): State<Arc<Shared>>, Path((id, on)): Path<(u64, u8)>) -> StatusCode {
    privacy(&s, id, on != 0);
    StatusCode::NO_CONTENT
}

async fn fake_thumbnail(State(s): State<Arc<Shared>>, Path(id): Path<u64>) -> StatusCode {
    let Some(c) = s.camera(id) else { return StatusCode::NOT_FOUND };
    let at = "2026-10-23T09:31:00.000Z".to_string();
    s.thumbnails.lock().unwrap().insert(id, at.clone());
    s.publish(c.panid, json!({"_id": id, "act": c.kind, "ctd": at}));
    StatusCode::NO_CONTENT
}

async fn fake_rotate(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>) -> StatusCode {
    rotate(&s, q.get("notify").is_some_and(|n| n == "1"));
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
    s.notify.notify_waiters();
    StatusCode::NO_CONTENT
}

async fn fake_up(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(false, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_offline(State(s): State<Arc<Shared>>, Path((id, on)): Path<(u64, u8)>) -> StatusCode {
    set_offline(&s, id, on != 0);
    StatusCode::NO_CONTENT
}

async fn fake_mfa(State(s): State<Arc<Shared>>, Path(kind): Path<String>) -> StatusCode {
    let mfa = match kind.as_str() {
        "none" => Mfa::None,
        "sent" => Mfa::Sent,
        "app" => Mfa::App,
        _ => return StatusCode::BAD_REQUEST,
    };
    *s.mfa.lock().unwrap() = mfa;
    StatusCode::NO_CONTENT
}

async fn fake_drop(State(s): State<Arc<Shared>>) -> StatusCode {
    s.panel.generation.fetch_add(1, Ordering::SeqCst);
    s.camera.generation.fetch_add(1, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Response {
    let st = stats(&s);
    let mut v = serde_json::to_value(&st).unwrap_or(Value::Null);
    let r = |x: &RtspStats| {
        json!({
            "playing": x.playing, "plays": x.plays, "refused": x.refused, "notFound": x.not_found,
            "teardowns": x.teardowns, "framesSent": x.frames_sent, "audioFramesSent": x.audio_frames_sent,
        })
    };
    v["panel"] = r(&st.panel);
    v["camera"] = r(&st.camera);
    json_reply(StatusCode::OK, v)
}
