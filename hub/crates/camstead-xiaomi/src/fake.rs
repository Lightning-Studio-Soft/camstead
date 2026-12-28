//! A fake Xiaomi cloud and a fake miss camera (the `fake` feature), for the
//! driver's tests and the QA script (`examples/fake_xiaomi.rs`). Both speak
//! the real shapes as go2rtc's code writes them: the account server's
//! `&&&START&&&` JSON, its redirects and cookies, a code check; the API's
//! RC4 and SHA-1 signatures, checked; CS2's search, punch and data channels
//! with acknowledgements (UDP) or its TCP framing; miss's login, which the
//! camera checks against the fake cloud's signature, and ChaCha20 media
//! with the box key. Video is ffmpeg's `testsrc2` pattern, sound a tone as
//! G.711 or Opus. Every id, token, key and name here is made up.
//!
//! The cloud has test switches: an outage (`POST /_qa/outage?mode=error|hang|off`),
//! counters (`GET /_qa/counts`), the vendor it answers.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes as Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::sound::alaw;
use camstead_cloudkeys::testing::{FPS, pattern, tone};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::cs2::{self, Channel};
use crate::{crypto, miss};

// ------------------------------------------------------------------ cloud

/// A Mi account the fake cloud knows.
#[derive(Clone)]
pub struct FakeAccount {
    pub user: String,
    pub password: String,
    /// Logins need this code (sent "by email").
    pub code: Option<String>,
}

/// A camera in the fake cloud's account, and what its fake camera holds.
#[derive(Clone)]
pub struct FakeDevice {
    pub did: String,
    pub name: String,
    pub model: String,
    pub local_ip: String,
    pub region: String,
    /// The camera's X25519 private key: the cloud hands out its public half.
    pub private: [u8; 32],
}

impl FakeDevice {
    pub fn public_hex(&self) -> String {
        let k = crypto::private_key(&self.private).expect("a key");
        hex::encode(k.compute_public_key().expect("its public key").as_ref())
    }
}

/// How the fake cloud fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outage {
    Off,
    /// Every request answers 502.
    Error,
    /// Every request waits a minute.
    Hang,
}

/// The cloud's signature over an app's public key, as its fake camera
/// checks it (the real one is Xiaomi's, checked with Xiaomi's key).
pub fn sign(secret: &str, app_public_hex: &str) -> String {
    hex::encode(crypto::signed_nonce(secret.as_bytes(), app_public_hex.as_bytes()))
}

#[derive(Default)]
pub struct Counts {
    /// Every request the cloud got.
    pub requests: AtomicUsize,
    /// `serviceLoginAuth2`: the password sent.
    pub password_logins: AtomicUsize,
    /// `miss_get_vendor`: a key per connection.
    pub keys: AtomicUsize,
}

pub struct CloudState {
    base: Mutex<String>,
    pub accounts: Mutex<Vec<FakeAccount>>,
    pub devices: Mutex<Vec<FakeDevice>>,
    pub counts: Counts,
    pub outage: Mutex<Outage>,
    /// The vendor `miss_get_vendor` answers (4 CS2; 1 TUTK…).
    pub vendor: AtomicU8,
    /// What the fake camera checks the login's `sign` with.
    pub sign_secret: String,
    /// Logins on their way through /sts: id → (user, ssecurity).
    pending: Mutex<HashMap<String, (String, Vec<u8>)>>,
    /// serviceToken → ssecurity.
    sessions: Mutex<HashMap<String, Vec<u8>>>,
    /// passToken → user.
    pass_tokens: Mutex<HashMap<String, String>>,
    /// identity_session → user.
    codes: Mutex<HashMap<String, String>>,
}

fn token(prefix: &str) -> String {
    format!("{prefix}{}", hex::encode(rand::random::<[u8; 12]>()))
}

fn login_body(v: Value) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], format!("&&&START&&&{v}")).into_response()
}

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

fn parse_form(body: &[u8]) -> HashMap<String, String> {
    url::form_urlencoded::parse(body).into_owned().collect()
}

impl CloudState {
    fn base(&self) -> String {
        self.base.lock().expect("poisoned").clone()
    }

    /// A finished login: where its /sts redirect chain starts.
    fn start_session(&self, user: &str) -> (String, Vec<u8>) {
        let id = token("sts");
        let ssecurity = rand::random::<[u8; 16]>().to_vec();
        self.pending
            .lock()
            .expect("poisoned")
            .insert(id.clone(), (user.to_string(), ssecurity.clone()));
        (format!("{}/sts?t={id}", self.base()), ssecurity)
    }
}

async fn outage(state: &CloudState) -> Option<Response> {
    state.counts.requests.fetch_add(1, Ordering::SeqCst);
    let mode = *state.outage.lock().expect("poisoned");
    match mode {
        Outage::Off => None,
        Outage::Error => Some(StatusCode::BAD_GATEWAY.into_response()),
        Outage::Hang => {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Some(StatusCode::GATEWAY_TIMEOUT.into_response())
        }
    }
}

async fn service_login(State(s): State<Arc<CloudState>>, headers: HeaderMap) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    // With a pass token: a session again, without the password.
    if let Some(pt) = cookie(&headers, "passToken") {
        let user = s.pass_tokens.lock().expect("poisoned").get(&pt).cloned();
        if let Some(user) = user {
            let (location, ssecurity) = s.start_session(&user);
            return login_body(json!({"code": 0, "ssecurity": STANDARD.encode(ssecurity), "passToken": pt, "location": location}));
        }
    }
    login_body(json!({
        "code": 70016,
        "qs": "%3Fsid%3Dxiaomiio%26_json%3Dtrue",
        "_sign": "fakeSign0000000000000000000=",
        "sid": "xiaomiio",
        "callback": format!("{}/sts", s.base()),
    }))
}

async fn login_auth2(State(s): State<Arc<CloudState>>, headers: HeaderMap, body: Body) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    s.counts.password_logins.fetch_add(1, Ordering::SeqCst);
    let form = parse_form(&body);
    let user = form.get("user").cloned().unwrap_or_default();
    let ok_form = form.get("_sign").is_some_and(|v| v.starts_with("fakeSign")) && form.get("sid").is_some_and(|v| v == "xiaomiio");
    let device_id = cookie(&headers, "deviceId").unwrap_or_default();
    let account = s.accounts.lock().expect("poisoned").iter().find(|a| a.user == user).cloned();
    let Some(account) =
        account.filter(|a| ok_form && device_id.len() == 16 && form.get("hash") == Some(&crypto::password_hash(&a.password)))
    else {
        return login_body(json!({"code": 70016, "desc": "login failed", "location": ""}));
    };
    if account.code.is_some() {
        return login_body(json!({
            "code": 0,
            "notificationUrl": format!("{}/fe/service/identity/authStart?sid=xiaomiio", s.base()),
        }));
    }
    let (location, ssecurity) = s.start_session(&user);
    let pass_token = token("V1:pt");
    s.pass_tokens.lock().expect("poisoned").insert(pass_token.clone(), user);
    login_body(json!({"code": 0, "ssecurity": STANDARD.encode(ssecurity), "passToken": pass_token, "location": location}))
}

async fn identity_list(State(s): State<Arc<CloudState>>) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    let session = token("ids");
    // The code check is the only account with a code: the fake keeps one.
    let user = s
        .accounts
        .lock()
        .expect("poisoned")
        .iter()
        .find(|a| a.code.is_some())
        .map(|a| a.user.clone());
    s.codes.lock().expect("poisoned").insert(session.clone(), user.unwrap_or_default());
    let mut r = login_body(json!({"code": 0, "flag": 8}));
    r.headers_mut().insert(
        header::SET_COOKIE,
        format!("identity_session={session}; Path=/").parse().expect("a header"),
    );
    r
}

async fn verify_email_get(State(s): State<Arc<CloudState>>, headers: HeaderMap) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    if cookie(&headers, "identity_session").is_none() {
        return login_body(json!({"code": 70014}));
    }
    login_body(json!({"code": 0, "maskedEmail": "q***@example.com"}))
}

async fn send_ticket(State(s): State<Arc<CloudState>>) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    login_body(json!({"code": 0}))
}

async fn verify_email_post(State(s): State<Arc<CloudState>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    let user = cookie(&headers, "identity_session").and_then(|id| s.codes.lock().expect("poisoned").get(&id).cloned());
    let account = user.and_then(|u| s.accounts.lock().expect("poisoned").iter().find(|a| a.user == u).cloned());
    match account {
        Some(a) if q.get("ticket") == a.code.as_ref() && q.get("_flag").is_some_and(|f| f == "8") => {
            let (location, _) = s.start_session(&a.user);
            login_body(json!({"code": 0, "location": location}))
        }
        _ => login_body(json!({"code": 70014, "desc": "wrong code"})),
    }
}

async fn sts(State(s): State<Arc<CloudState>>, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    let Some((user, ssecurity)) = q.get("t").and_then(|t| s.pending.lock().expect("poisoned").remove(t)) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let service_token = token("st");
    s.sessions
        .lock()
        .expect("poisoned")
        .insert(service_token.clone(), ssecurity.clone());
    let pass_token = token("V1:pt");
    s.pass_tokens.lock().expect("poisoned").insert(pass_token.clone(), user);
    let mut r = (StatusCode::FOUND, [(header::LOCATION, format!("/sts2?p={pass_token}"))]).into_response();
    let h = r.headers_mut();
    for c in [
        "userId=1000000001",
        &format!("serviceToken={service_token}"),
        "cUserId=fakeCUserId0001",
    ] {
        h.append(header::SET_COOKIE, format!("{c}; Path=/").parse().expect("a header"));
    }
    h.insert(
        "Extension-Pragma",
        json!({"ssecurity": STANDARD.encode(&ssecurity)})
            .to_string()
            .parse()
            .expect("a header"),
    );
    r
}

async fn sts2(State(s): State<Arc<CloudState>>, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    let mut r = "ok".into_response();
    if let Some(p) = q.get("p") {
        r.headers_mut()
            .insert(header::SET_COOKIE, format!("passToken={p}; Path=/").parse().expect("a header"));
    }
    r
}

async fn api(State(s): State<Arc<CloudState>>, Path((region, path)): Path<(String, String)>, headers: HeaderMap, body: Body) -> Response {
    if let Some(r) = outage(&s).await {
        return r;
    }
    let Some(ssecurity) = cookie(&headers, "serviceToken").and_then(|t| s.sessions.lock().expect("poisoned").get(&t).cloned()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if cookie(&headers, "userId").is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let path = format!("/{path}");
    let form = parse_form(&body);
    let (Some(data), Some(hash), Some(signature), Some(nonce)) =
        (form.get("data"), form.get("rc4_hash__"), form.get("signature"), form.get("_nonce"))
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(nonce) = STANDARD.decode(nonce) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let signed = crypto::signed_nonce(&ssecurity, &nonce);
    if crypto::signature("POST", &path, data, Some(hash), &signed) != *signature {
        return StatusCode::FORBIDDEN.into_response();
    }
    let open = |v: &str| STANDARD.decode(v).ok().map(|c| crypto::rc4_drop1024(&signed, &c));
    let (Some(params), Some(plain_hash)) = (open(data), open(hash)) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let params_text = String::from_utf8_lossy(&params).to_string();
    if crypto::signature("POST", &path, &params_text, None, &signed).as_bytes() != plain_hash.as_slice() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let params: Value = serde_json::from_str(&params_text).unwrap_or(Value::Null);
    let answer = match path.as_str() {
        "/v2/home/device_list_page" => {
            let list: Vec<Value> = s
                .devices
                .lock()
                .expect("poisoned")
                .iter()
                .filter(|d| d.region == region)
                .map(|d| json!({"did": d.did, "name": d.name, "model": d.model, "localip": d.local_ip, "mac": "02:00:00:00:00:01"}))
                .collect();
            json!({"code": 0, "message": "ok", "result": {"list": list, "has_more": false}})
        }
        "/v2/device/miss_get_vendor" => {
            s.counts.keys.fetch_add(1, Ordering::SeqCst);
            let did = params.get("did").and_then(Value::as_str).unwrap_or_default();
            let app = params.get("app_pubkey").and_then(Value::as_str).unwrap_or_default();
            let device = s
                .devices
                .lock()
                .expect("poisoned")
                .iter()
                .find(|d| d.did == did && d.region == region)
                .cloned();
            match device {
                Some(d) if app.len() == 64 && params.get("support_vendors").is_some() => json!({
                    "code": 0,
                    "message": "ok",
                    "result": {
                        "vendor": {"vendor": s.vendor.load(Ordering::SeqCst), "vendor_params": {"p2p_id": TUTK_UID}},
                        "public_key": d.public_hex(),
                        "sign": sign(&s.sign_secret, app),
                    }
                }),
                _ => json!({"code": -2, "message": "device not found"}),
            }
        }
        p if p.starts_with("/home/rpc/") => json!({"code": 0, "message": "ok", "result": {"id": 1}}),
        _ => json!({"code": -1, "message": "unknown api"}),
    };
    STANDARD
        .encode(crypto::rc4_drop1024(&signed, answer.to_string().as_bytes()))
        .into_response()
}

async fn set_outage(State(s): State<Arc<CloudState>>, Query(q): Query<HashMap<String, String>>) -> Response {
    let mode = match q.get("mode").map(String::as_str) {
        Some("error") => Outage::Error,
        Some("hang") => Outage::Hang,
        _ => Outage::Off,
    };
    *s.outage.lock().expect("poisoned") = mode;
    format!("{mode:?}").into_response()
}

async fn counts(State(s): State<Arc<CloudState>>) -> Response {
    let c = &s.counts;
    axum::Json(json!({
        "requests": c.requests.load(Ordering::SeqCst),
        "passwordLogins": c.password_logins.load(Ordering::SeqCst),
        "keys": c.keys.load(Ordering::SeqCst),
    }))
    .into_response()
}

/// The fake Xiaomi cloud, at `url` (`Endpoints::at(url, cs2_port)`).
pub struct FakeCloud {
    pub url: String,
    pub state: Arc<CloudState>,
    task: JoinHandle<()>,
}

impl Drop for FakeCloud {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeCloud {
    pub async fn start(bind: SocketAddr, accounts: Vec<FakeAccount>, devices: Vec<FakeDevice>) -> std::io::Result<Self> {
        let listener = TcpListener::bind(bind).await?;
        let url = format!("http://{}", listener.local_addr()?);
        let state = Arc::new(CloudState {
            base: Mutex::new(url.clone()),
            accounts: Mutex::new(accounts),
            devices: Mutex::new(devices),
            counts: Counts::default(),
            outage: Mutex::new(Outage::Off),
            vendor: AtomicU8::new(4),
            sign_secret: hex::encode(rand::random::<[u8; 16]>()),
            pending: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            pass_tokens: Mutex::new(HashMap::new()),
            codes: Mutex::new(HashMap::new()),
        });
        let app = Router::new()
            .route("/pass/serviceLogin", get(service_login))
            .route("/pass/serviceLoginAuth2", post(login_auth2))
            .route("/identity/list", get(identity_list))
            .route("/identity/auth/verifyEmail", get(verify_email_get).post(verify_email_post))
            .route("/identity/auth/sendEmailTicket", post(send_ticket))
            .route("/sts", get(sts))
            .route("/sts2", get(sts2))
            .route("/{region}/app/{*path}", post(api))
            .route("/_qa/outage", post(set_outage))
            .route("/_qa/counts", get(counts))
            .with_state(Arc::clone(&state));
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self { url, state, task })
    }

    pub fn set_outage(&self, mode: Outage) {
        *self.state.outage.lock().expect("poisoned") = mode;
    }

    pub fn password_logins(&self) -> usize {
        self.state.counts.password_logins.load(Ordering::SeqCst)
    }

    pub fn requests(&self) -> usize {
        self.state.counts.requests.load(Ordering::SeqCst)
    }

    pub fn keys(&self) -> usize {
        self.state.counts.keys.load(Ordering::SeqCst)
    }
}

// ----------------------------------------------------------------- camera

/// The fake camera's sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    None,
    /// G.711 A-law at 8 kHz, 40 ms packets.
    Pcma,
    /// Opus at 48 kHz, stereo, 40 ms packets (newer cameras).
    Opus,
}

#[derive(Debug, Clone)]
pub struct CameraConfig {
    pub codec: VideoCodec,
    pub sound: Sound,
    /// Answer `P2PRdy` for TCP instead of UDP.
    pub tcp: bool,
    pub private: [u8; 32],
    pub sign_secret: String,
}

#[derive(Default)]
pub struct CameraCounts {
    /// Sessions that logged in.
    pub logins: AtomicUsize,
    /// Logins refused (a signature that didn't check).
    pub refused: AtomicUsize,
    /// Streams started, and the last quality asked for.
    pub starts: AtomicUsize,
    pub quality: AtomicU8,
    /// Sessions running now.
    pub live: AtomicUsize,
}

/// A fake miss camera answering CS2's LAN search at `addr`.
pub struct FakeCamera {
    pub addr: SocketAddr,
    pub counts: Arc<CameraCounts>,
    task: JoinHandle<()>,
}

impl Drop for FakeCamera {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeCamera {
    pub async fn start(bind: SocketAddr, config: CameraConfig) -> std::io::Result<Self> {
        let search = camstead_udp::bind(bind).await?;
        let addr = search.local_addr()?;
        let counts = Arc::new(CameraCounts::default());
        let (config, c) = (Arc::new(config), Arc::clone(&counts));
        let task = tokio::spawn(async move {
            let mut sessions = tokio::task::JoinSet::new();
            let mut buf = [0u8; 1500];
            loop {
                while sessions.try_join_next().is_some() {}
                let Ok((n, from)) = search.recv_from(&mut buf).await else { return };
                if n == 4 && buf[..4] == [cs2::MAGIC, cs2::LAN_SEARCH, 0, 0] {
                    let (config, c) = (Arc::clone(&config), Arc::clone(&c));
                    let ip = addr.ip();
                    sessions.spawn(async move {
                        let _ = session(ip, from, config, c).await;
                    });
                }
            }
        });
        Ok(Self { addr, counts, task })
    }
}

/// A message `F1 <kind>` with 20 bytes of made-up identity.
fn hello(kind: u8) -> Vec<u8> {
    let mut m = vec![cs2::MAGIC, kind, 0, 20];
    m.extend_from_slice(b"FAKE\0\0\0\x01ABCDE\0\0\0\0\0\0\0\0\0");
    m
}

enum Wire {
    Udp(Arc<UdpSocket>, SocketAddr),
    Tcp(tokio::net::tcp::OwnedWriteHalf),
}

impl Wire {
    async fn send(&mut self, msg: &[u8]) -> std::io::Result<()> {
        match self {
            Wire::Udp(s, to) => s.send_to(msg, *to).await.map(|_| ()),
            Wire::Tcp(w) => w.write_all(&cs2::tcp_frame(msg)).await,
        }
    }
}

/// A free port for both UDP and TCP. TCP's is picked first: Windows reserves
/// whole blocks of TCP ports, and a free UDP port is often inside one.
async fn same_port(ip: IpAddr) -> std::io::Result<(UdpSocket, TcpListener)> {
    // Kept until the end, so the same port isn't picked twice.
    let mut taken = Vec::new();
    loop {
        let listener = TcpListener::bind(SocketAddr::new(ip, 0)).await?;
        match camstead_udp::bind(listener.local_addr()?).await {
            Ok(sock) => return Ok((sock, listener)),
            Err(e) if taken.len() >= 20 => return Err(e),
            Err(_) => taken.push(listener),
        }
    }
}

/// One client's session: punch, ready, then commands and media.
async fn session(ip: IpAddr, client: SocketAddr, config: Arc<CameraConfig>, counts: Arc<CameraCounts>) -> std::io::Result<()> {
    // The camera answers from another port (go2rtc: "a random high port").
    let (sock, tcp) = if config.tcp {
        let (sock, listener) = same_port(ip).await?;
        (Arc::new(sock), Some(listener))
    } else {
        (Arc::new(camstead_udp::bind(SocketAddr::new(ip, 0)).await?), None)
    };
    let punch = hello(cs2::PUNCH);
    let mut buf = vec![0u8; 2048];
    // Punch until the client echoes it, for 5 s at most.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        sock.send_to(&punch, client).await?;
        match tokio::time::timeout(Duration::from_millis(300), sock.recv_from(&mut buf)).await {
            Ok(Ok((n, from))) if from == client && n >= 4 && buf[1] == cs2::PUNCH => break,
            _ if tokio::time::Instant::now() > deadline => return Ok(()),
            _ => {}
        }
    }
    sock.send_to(&hello(if config.tcp { cs2::READY_TCP } else { cs2::READY_UDP }), client)
        .await?;
    counts.live.fetch_add(1, Ordering::SeqCst);
    struct Live(Arc<CameraCounts>);
    impl Drop for Live {
        fn drop(&mut self) {
            self.0.live.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let _live = Live(Arc::clone(&counts));
    // Messages in, from either transport.
    let (in_tx, mut inbox) = mpsc::channel::<Vec<u8>>(256);
    let mut wire = match tcp {
        Some(listener) => {
            let (stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
                .await
                .map_err(|_| std::io::Error::other("no TCP connection"))??;
            let (mut r, w) = stream.into_split();
            tokio::spawn(async move {
                while let Ok(m) = cs2::read_tcp_frame(&mut r).await {
                    if in_tx.send(m).await.is_err() {
                        return;
                    }
                }
            });
            Wire::Tcp(w)
        }
        None => {
            let s = Arc::clone(&sock);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 2048];
                while let Ok((n, from)) = s.recv_from(&mut buf).await {
                    if from == client && in_tx.send(buf[..n].to_vec()).await.is_err() {
                        return;
                    }
                }
            });
            Wire::Udp(Arc::clone(&sock), client)
        }
    };
    let udp = !config.tcp;
    let (cmd_tx, mut commands) = mpsc::channel(16);
    let mut ch0 = Channel::new(10, cmd_tx);
    let mut key: Option<[u8; 32]> = None;
    let mut streaming: Option<Stream> = None;
    let (mut seq0, mut seq2) = (0u16, 0u16);
    let mut last_heard = Instant::now();
    let mut ping = tokio::time::interval(Duration::from_secs(2));
    let mut frame = tokio::time::interval(Duration::from_millis(1000 / u64::from(FPS) / 2));
    loop {
        tokio::select! {
            msg = inbox.recv() => {
                let Some(m) = msg else { return Ok(()) };
                last_heard = Instant::now();
                if m.len() < 4 || m[0] != cs2::MAGIC {
                    continue;
                }
                match m[1] {
                    cs2::DRW if m.len() >= 8 && m[5] == 0 => {
                        let seq = u16::from_be_bytes([m[6], m[7]]);
                        let take = if udp { ch0.push_seq(seq, &m[8..]).unwrap_or(false) } else { ch0.push(&m[8..]).is_ok() };
                        if udp && take {
                            wire.send(&cs2::ack(0, seq)).await?;
                        }
                    }
                    cs2::PING => wire.send(&[cs2::MAGIC, cs2::PONG, 0, 0]).await?,
                    cs2::CLOSE => return Ok(()),
                    _ => {}
                }
            }
            item = commands.recv() => {
                let Some(item) = item else { return Ok(()) };
                if item.len() < 4 {
                    continue;
                }
                let cmd = u32::from_be_bytes([item[0], item[1], item[2], item[3]]);
                let data = &item[4..];
                match cmd {
                    miss::CMD_AUTH => {
                        let v: Value = serde_json::from_slice(data).unwrap_or(Value::Null);
                        let public = v.get("public_key").and_then(Value::as_str).unwrap_or_default();
                        let signed = v.get("sign").and_then(Value::as_str).unwrap_or_default();
                        let ok = !public.is_empty() && signed == sign(&config.sign_secret, public);
                        let answer = if ok {
                            counts.logins.fetch_add(1, Ordering::SeqCst);
                            let private = crypto::private_key(&config.private).map_err(std::io::Error::other)?;
                            key = hex::decode(public).ok().and_then(|p| crypto::shared_key(&private, &p).ok());
                            r#"{"result":"success"}"#
                        } else {
                            counts.refused.fetch_add(1, Ordering::SeqCst);
                            r#"{"result":"fail","reason":"sign"}"#
                        };
                        // The camera's command word comes little-endian.
                        let mut reply = (answer.len() as u32 + 4).to_be_bytes().to_vec();
                        reply.extend_from_slice(&miss::CMD_AUTH_RES.to_le_bytes());
                        reply.extend_from_slice(answer.as_bytes());
                        wire.send(&cs2::drw(0, seq0, &reply)).await?;
                        seq0 = seq0.wrapping_add(1);
                    }
                    miss::CMD_ENCODED => {
                        let Some(k) = key else { continue };
                        let Some(plain) = crypto::open(&k, data) else { continue };
                        if plain.len() < 4 {
                            continue;
                        }
                        match u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]]) {
                            miss::CMD_VIDEO_START => {
                                let v: Value = serde_json::from_slice(&plain[4..]).unwrap_or(Value::Null);
                                let q = v.get("videoquality").and_then(Value::as_u64).unwrap_or(0) as u8;
                                counts.starts.fetch_add(1, Ordering::SeqCst);
                                counts.quality.store(q, Ordering::SeqCst);
                                streaming = Some(Stream::new(&config, k));
                            }
                            miss::CMD_VIDEO_STOP => streaming = None,
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            _ = frame.tick() => {
                let Some(s) = &mut streaming else { continue };
                for item in s.due() {
                    let mut bytes = (item.len() as u32).to_be_bytes().to_vec();
                    bytes.extend_from_slice(&item);
                    for chunk in bytes.chunks(1024) {
                        wire.send(&cs2::drw(2, seq2, chunk)).await?;
                        seq2 = seq2.wrapping_add(1);
                    }
                }
            }
            _ = ping.tick() => {
                if udp {
                    wire.send(&[cs2::MAGIC, cs2::PING, 0, 0]).await?;
                }
                if last_heard.elapsed() > Duration::from_secs(10) {
                    return Ok(());
                }
            }
        }
    }
}

/// The pattern and tone, as media items on the camera's clock.
struct Stream {
    key: [u8; 32],
    codec: VideoCodec,
    units: Vec<bytes::Bytes>,
    sound: Sound,
    opus: Option<opus::Encoder>,
    started: Instant,
    clock_base: u64,
    video_n: u64,
    audio_ms: u64,
    sample: u64,
    seq: u32,
}

impl Stream {
    fn new(config: &CameraConfig, key: [u8; 32]) -> Self {
        let opus = (config.sound == Sound::Opus)
            .then(|| opus::Encoder::new(48_000, opus::Channels::Stereo, opus::Application::Voip).ok())
            .flatten();
        Self {
            key,
            codec: config.codec,
            units: pattern(config.codec),
            sound: config.sound,
            opus,
            started: Instant::now(),
            // The camera's clock: some time since it started, in ms.
            clock_base: 3_600_000,
            video_n: 0,
            audio_ms: 0,
            sample: 0,
            seq: 0,
        }
    }

    /// The items whose time has come.
    fn due(&mut self) -> Vec<Vec<u8>> {
        let now = self.started.elapsed().as_millis() as u64;
        let mut out = Vec::new();
        while self.video_n * 1000 / u64::from(FPS) <= now {
            let at = self.video_n * 1000 / u64::from(FPS);
            let unit = &self.units[(self.video_n % self.units.len() as u64) as usize];
            let codec = if self.codec == VideoCodec::H264 {
                miss::CODEC_H264
            } else {
                miss::CODEC_H265
            };
            out.push(miss::media_item(
                codec,
                self.seq,
                0,
                self.clock_base + at,
                &crypto::seal(&self.key, unit),
            ));
            self.seq += 1;
            self.video_n += 1;
        }
        while self.sound != Sound::None && self.audio_ms <= now {
            let at = self.audio_ms;
            let item = match self.sound {
                Sound::Pcma => {
                    let pcm = tone(8000, 40, self.sample);
                    self.sample += pcm.len() as u64;
                    let g711: Vec<u8> = pcm.into_iter().map(alaw).collect();
                    miss::media_item(miss::CODEC_PCMA, self.seq, 0, self.clock_base + at, &crypto::seal(&self.key, &g711))
                }
                Sound::Opus => {
                    let mono = tone(48_000, 40, self.sample);
                    self.sample += mono.len() as u64;
                    let stereo: Vec<i16> = mono.iter().flat_map(|s| [*s, *s]).collect();
                    let mut packet = vec![0u8; 4000];
                    let Some(n) = self.opus.as_mut().and_then(|e| e.encode(&stereo, &mut packet).ok()) else {
                        break;
                    };
                    miss::media_item(
                        miss::CODEC_OPUS,
                        self.seq,
                        0,
                        self.clock_base + at,
                        &crypto::seal(&self.key, &packet[..n]),
                    )
                }
                Sound::None => break,
            };
            out.push(item);
            self.seq += 1;
            self.audio_ms += 40;
        }
        out
    }
}

// ------------------------------------------------------- miss over TUTK

/// The UID the fake cloud names when its vendor is TUTK (1), made up.
pub const TUTK_UID: &str = "FAKEXIAOMIUID0000001";

/// miss on the fake camera's older TUTK session (ADR 0082): the same login
/// check against the cloud's signature, the same sealed commands and media
/// as the CS2 camera's, over `camstead-tutk`'s fake device (sessions 16 or
/// 25).
struct MissOverTutk {
    config: CameraConfig,
    counts: Arc<CameraCounts>,
}

#[async_trait::async_trait]
impl camstead_tutk::fake::legacy::Firmware for MissOverTutk {
    async fn run(self: Arc<Self>, mut link: camstead_tutk::fake::legacy::LegacyLink) {
        let mut key: Option<[u8; 32]> = None;
        let mut streaming: Option<Stream> = None;
        let mut frame = tokio::time::interval(Duration::from_millis(1000 / u64::from(FPS) / 2));
        self.counts.live.fetch_add(1, Ordering::SeqCst);
        loop {
            tokio::select! {
                c = link.next_command() => {
                    let Some((cmd, data)) = c else { break };
                    match cmd {
                        miss::CMD_AUTH => {
                            let v: Value = serde_json::from_slice(&data).unwrap_or(Value::Null);
                            let public = v.get("public_key").and_then(Value::as_str).unwrap_or_default();
                            let signed = v.get("sign").and_then(Value::as_str).unwrap_or_default();
                            let ok = !public.is_empty() && signed == sign(&self.config.sign_secret, public);
                            let answer = if ok {
                                self.counts.logins.fetch_add(1, Ordering::SeqCst);
                                let private = crypto::private_key(&self.config.private).ok();
                                key = private.and_then(|p| hex::decode(public).ok().and_then(|pk| crypto::shared_key(&p, &pk).ok()));
                                r#"{"result":"success"}"#
                            } else {
                                self.counts.refused.fetch_add(1, Ordering::SeqCst);
                                r#"{"result":"fail","reason":"sign"}"#
                            };
                            link.answer(miss::CMD_AUTH_RES, answer.as_bytes()).await;
                        }
                        miss::CMD_ENCODED => {
                            let Some(k) = key else { continue };
                            let Some(plain) = crypto::open(&k, &data) else { continue };
                            if plain.len() < 4 {
                                continue;
                            }
                            match u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]]) {
                                miss::CMD_VIDEO_START => {
                                    let v: Value = serde_json::from_slice(&plain[4..]).unwrap_or(Value::Null);
                                    let q = v.get("videoquality").and_then(Value::as_u64).unwrap_or(0) as u8;
                                    self.counts.starts.fetch_add(1, Ordering::SeqCst);
                                    self.counts.quality.store(q, Ordering::SeqCst);
                                    streaming = Some(Stream::new(&self.config, k));
                                }
                                miss::CMD_VIDEO_STOP => streaming = None,
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                _ = frame.tick() => {
                    let Some(s) = &mut streaming else { continue };
                    for item in s.due() {
                        link.media(&item[..miss::HEADER], &item[miss::HEADER..]).await;
                    }
                }
            }
        }
        self.counts.live.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A fake miss camera on TUTK at `bind`: the UID [`TUTK_UID`], miss's own
/// login (`Miss`, `client`), session 16 or 25.
pub struct FakeTutkCamera {
    pub camera: camstead_tutk::fake::legacy::FakeLegacyCamera,
    pub counts: Arc<CameraCounts>,
}

impl FakeTutkCamera {
    pub async fn start(bind: SocketAddr, config: CameraConfig, version: camstead_tutk::legacy::Version) -> std::io::Result<Self> {
        let counts = Arc::new(CameraCounts::default());
        let fw = Arc::new(MissOverTutk {
            config,
            counts: Arc::clone(&counts),
        });
        let cfg = camstead_tutk::fake::legacy::LegacyConfig {
            uid: TUTK_UID.into(),
            username: miss::TUTK_USER.into(),
            password: miss::TUTK_PASSWORD.into(),
            version,
        };
        Ok(Self {
            camera: camstead_tutk::fake::legacy::FakeLegacyCamera::start(bind, cfg, fw).await?,
            counts,
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.camera.addr()
    }
}

/// A made-up camera for the fakes: `did`, a fresh key, at `local_ip`.
pub fn device(did: &str, model: &str, local_ip: &str, region: &str) -> FakeDevice {
    FakeDevice {
        did: did.into(),
        name: "Fake hall camera".into(),
        model: model.into(),
        local_ip: local_ip.into(),
        region: region.into(),
        private: rand::random(),
    }
}
