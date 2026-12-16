//! A fake XProtect API Gateway (feature `fake`) for tests, the example and
//! QA, as Milestone's MIP VMS API reference describes it:
//!
//! - the identity provider: its OpenID configuration; a basic user's token
//!   by password through the gateway (`/API/IDP/connect/token`, `400
//!   invalid_grant` and a count for a wrong one); a Windows user's by NTLM
//!   at `/IDP/connect/token` (the NTLMv2 response and MIC checked); tokens
//!   that run out after `token_secs`;
//! - the configuration API behind the token: cameras (one disabled),
//!   their streams, hardware models, event types, `JpegGetLive`;
//! - WebRTC sessions (REST signalling): the gateway offers
//!   (`camstead_cloudkeys::webrtc::sender`: the test pattern at 10 a second
//!   and a 440 Hz Opus tone when the camera has a microphone and the
//!   session asked by `deviceId`), the answer and the token by `PATCH`,
//!   candidates both ways; a session ends when the hub's media stops;
//!   `deviceId` refused when it plays an older server;
//! - the Events and State WebSocket: the token in the upgrade,
//!   `startSession` (resumed within 30 s, missed events replayed),
//!   `addSubscription`, events pushed from `/_fake/event`.
//!
//! Controls: `POST /_fake/event` with `{"camera": <id>, "type": <event type
//! id>}`, `POST /_fake/drop` (closes every WebSocket), `GET /_fake/state`.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use camstead_cloudkeys::webrtc::sender::{self, Counter, FromClient, Media, Side, ToClient};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::api::{candidate_of, sdp_of};
use crate::events::{MOTION_STARTED, MOTION_STOPPED};
use crate::ntlm;

pub const USER: &str = "camstead-viewer";
pub const PASSWORD: &str = "fake-xprotect-0001";
pub const WINDOWS_USER: &str = r"CORP\anna";
pub const WINDOWS_PASSWORD: &str = "fake-windows-0002";

/// Made-up event types beside XProtect's own motion ones.
pub const PERSON_STARTED: &str = "0192a8f0-0000-7000-8000-0000000e0001";
pub const PERSON_STOPPED: &str = "0192a8f0-0000-7000-8000-0000000e0002";
pub const VEHICLE_DETECTED: &str = "0192a8f0-0000-7000-8000-0000000e0003";
pub const RECORDING_STARTED: &str = "4577f552-765a-438c-bc7d-e5ff1f754bc3";

/// The first two of XProtect's fixed stream ids.
pub const STREAM_1: &str = "28dc44c3-079e-4c94-8ec9-60363451eb40";
pub const STREAM_2: &str = "28dc44c3-079e-4c94-8ec9-60363451eb41";

pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

#[derive(Debug, Clone)]
pub struct FakeCamera {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// A related microphone: sessions by `deviceId` carry its sound.
    pub microphone: bool,
    /// One stream or two.
    pub streams: usize,
    pub hardware: String,
    pub model: String,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub user: String,
    pub password: String,
    pub windows_user: String,
    pub windows_password: String,
    pub cameras: Vec<FakeCamera>,
    pub tls: bool,
    /// 2025 R2 and later: sessions by `deviceId`; older refuse it.
    pub device_id: bool,
    pub token_secs: u64,
}

impl Default for Options {
    fn default() -> Self {
        let cam = |n: u8, name: &str, enabled, microphone, streams, model: &str| FakeCamera {
            id: format!("0192a8f0-0000-7000-8000-00000000c{n:03}"),
            name: name.into(),
            enabled,
            microphone,
            streams,
            hardware: format!("0192a8f0-0000-7000-8000-00000000a{n:03}"),
            model: model.into(),
        };
        Self {
            user: USER.into(),
            password: PASSWORD.into(),
            windows_user: WINDOWS_USER.into(),
            windows_password: WINDOWS_PASSWORD.into(),
            cameras: vec![
                cam(1, "Front door", true, true, 2, "AXIS P3245-LVE"),
                cam(2, "Driveway", true, false, 1, "Hanwha XNO-6080R"),
                cam(3, "Back yard", false, false, 1, "Bosch FLEXIDOME"),
            ],
            tls: false,
            device_id: true,
            token_secs: 3600,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub tokens: u32,
    pub refused: u32,
    pub windows_tokens: u32,
    pub windows_refused: u32,
    pub challenges: u32,
    pub unauthorized: u32,
    pub sessions_started: u32,
    pub sessions_now: u32,
    pub device_sessions: u32,
    pub camera_sessions: u32,
    pub sound_sessions: u32,
    pub device_refused: u32,
    pub answers: u32,
    pub token_patches: u32,
    pub candidates_in: u32,
    pub candidate_reads: u32,
    pub frames: u64,
    pub sound: u64,
    pub ws_connections: u32,
    pub ws_refused: u32,
    pub subscriptions: u32,
    pub resumed: u32,
    pub events_sent: u32,
    pub snapshots: u32,
}

struct Session {
    to_sender: mpsc::Sender<FromClient>,
    candidates: Arc<Mutex<Vec<String>>>,
    _stop: oneshot::Sender<()>,
}

/// An events session: its subscription and the events it had, kept for a
/// resume (`base` is the absolute index of `queue[0]`).
struct EssSession {
    camera_filter: Vec<String>,
    queue: VecDeque<Value>,
    base: u64,
}

/// A challenge given: the NEGOTIATE it answered, the CHALLENGE, its nonce.
type Issued = (Vec<u8>, Vec<u8>, [u8; 8]);

struct St {
    opts: Options,
    stats: Mutex<Stats>,
    tokens: Mutex<HashMap<String, tokio::time::Instant>>,
    challenges: Mutex<VecDeque<Issued>>,
    sessions: Mutex<HashMap<String, Session>>,
    ess: Mutex<HashMap<String, EssSession>>,
    /// Wakes the connections when a session gets an event.
    events: broadcast::Sender<()>,
    drop: broadcast::Sender<()>,
}

pub struct FakeXprotect {
    addr: SocketAddr,
    pub fingerprint: Option<String>,
    st: Arc<St>,
}

struct Count(Arc<St>);

impl Counter for Count {
    fn frames(&self, n: u64) {
        self.0.stats.lock().expect("poisoned").frames += n;
    }

    fn sound(&self, n: u64) {
        self.0.stats.lock().expect("poisoned").sound += n;
    }
}

impl FakeXprotect {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address"), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let tls = opts.tls;
        let st = Arc::new(St {
            opts,
            stats: Mutex::default(),
            tokens: Mutex::default(),
            challenges: Mutex::default(),
            sessions: Mutex::default(),
            ess: Mutex::default(),
            events: broadcast::channel(64).0,
            drop: broadcast::channel(4).0,
        });
        let app = Router::new()
            .route("/API/IDP/.well-known/openid-configuration", get(openid))
            .route("/API/IDP/connect/token", post(basic_token))
            .route("/IDP/connect/token", post(windows_token))
            .route("/API/rest/v1/cameras", get(cameras))
            .route("/API/rest/v1/cameras/{id}", post(camera_task))
            .route("/API/rest/v1/cameras/{id}/streams", get(streams))
            .route("/API/rest/v1/hardware/{id}", get(hardware))
            .route("/API/rest/v1/eventTypes", get(event_types))
            .route("/API/rest/v1/webRTC/session", post(start_session))
            .route("/API/rest/v1/webRTC/session/{id}", axum::routing::patch(patch_session))
            .route("/API/rest/v1/webRTC/iceCandidates/{id}", get(get_candidates).post(post_candidates))
            .route("/api/ws/events/v1", get(events_ws))
            .route("/_fake/event", post(fake_event))
            .route("/_fake/drop", post(fake_drop))
            .route("/_fake/state", get(fake_state))
            .with_state(Arc::clone(&st));
        let (addr, fingerprint) = camstead_bridge::testing::serve(app, bind, tls).await;
        Self { addr, fingerprint, st }
    }

    pub fn host(&self) -> String {
        format!("{}:{}", self.addr.ip(), self.addr.port())
    }

    pub fn stats(&self) -> Stats {
        self.st.stats.lock().expect("poisoned").clone()
    }

    pub fn camera(&self, index: usize) -> FakeCamera {
        self.st.opts.cameras[index].clone()
    }

    /// An event of `type_id` from `camera`.
    pub fn event(&self, camera: &str, type_id: &str) {
        push_event(&self.st, camera, type_id);
    }

    /// Closes every events WebSocket (the gateway restarting).
    pub fn drop_sockets(&self) {
        let _ = self.st.drop.send(());
    }
}

fn push_event(st: &St, camera: &str, type_id: &str) {
    let e = json!({
        "specversion": "1.0",
        "type": type_id,
        "source": format!("cameras/{camera}"),
        "id": uuid_like(),
        "time": chrono::Utc::now().to_rfc3339(),
        "datatype": "",
        "data": {},
    });
    let source = format!("cameras/{}", camera.to_ascii_lowercase());
    for s in st.ess.lock().expect("poisoned").values_mut() {
        if s.camera_filter.iter().any(|c| c == "*" || source == format!("cameras/{c}")) {
            s.queue.push_back(e.clone());
            while s.queue.len() > 100 {
                s.queue.pop_front();
                s.base += 1;
            }
        }
    }
    let _ = st.events.send(());
}

fn uuid_like() -> String {
    let b: [u8; 16] = rand::random();
    let h = hex::encode(b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn unauthorized(st: &St) -> Response {
    st.stats.lock().expect("poisoned").unauthorized += 1;
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(json!({ "httpCode": 401, "details": [{ "errorText": "Unauthorized" }] })),
    )
        .into_response()
}

/// The bearer token, if it's one the fake gave and it hasn't run out.
fn authed(st: &St, headers: &HeaderMap) -> bool {
    let Some(token) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return false;
    };
    st.tokens
        .lock()
        .expect("poisoned")
        .get(token)
        .is_some_and(|until| tokio::time::Instant::now() < *until)
}

fn issue(st: &St) -> Value {
    let token = format!("fake-token-{}", hex::encode(rand::random::<[u8; 16]>()));
    st.tokens
        .lock()
        .expect("poisoned")
        .insert(token.clone(), tokio::time::Instant::now() + Duration::from_secs(st.opts.token_secs));
    json!({ "access_token": token, "expires_in": st.opts.token_secs, "token_type": "Bearer", "scope": "managementserver" })
}

fn form(body: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(body.as_bytes()).into_owned().collect()
}

async fn openid(headers: HeaderMap) -> axum::Json<Value> {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("localhost");
    axum::Json(json!({
        "issuer": format!("https://{host}/IDP"),
        "token_endpoint": format!("https://{host}/IDP/connect/token"),
        "grant_types_supported": ["password", "windows_credentials", "refresh_token"],
    }))
}

async fn basic_token(State(st): State<Arc<St>>, body: String) -> Response {
    let f = form(&body);
    let ok = f.get("grant_type").map(String::as_str) == Some("password")
        && f.get("client_id").map(String::as_str) == Some(crate::api::CLIENT_ID)
        && f.get("username") == Some(&st.opts.user)
        && f.get("password") == Some(&st.opts.password);
    if !ok {
        st.stats.lock().expect("poisoned").refused += 1;
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "invalid_grant", "error_description": "invalid_username_or_password" })),
        )
            .into_response();
    }
    st.stats.lock().expect("poisoned").tokens += 1;
    axum::Json(issue(&st)).into_response()
}

/// IIS's Windows authentication in front of the identity provider: NTLM's
/// three messages, then the token.
async fn windows_token(State(st): State<Arc<St>>, headers: HeaderMap, body: String) -> Response {
    let b64 = base64::engine::general_purpose::STANDARD;
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("NTLM "))
        .and_then(|t| b64.decode(t.trim()).ok());
    let ask = || {
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Negotiate"), (header::WWW_AUTHENTICATE, "NTLM")],
        )
            .into_response()
    };
    let Some(msg) = auth else { return ask() };
    if msg.get(8..12) == Some(&1u32.to_le_bytes()) {
        let server_challenge: [u8; 8] = rand::random();
        let challenge = ntlm::Challenge {
            flags: ntlm::NEGOTIATE_FLAGS,
            server_challenge,
            target_info: ntlm::target_info(&[
                (ntlm::av::NB_DOMAIN, "CORP".encode_utf16().flat_map(u16::to_le_bytes).collect()),
                (ntlm::av::NB_COMPUTER, "VMS".encode_utf16().flat_map(u16::to_le_bytes).collect()),
                (
                    ntlm::av::TIMESTAMP,
                    ntlm::filetime(chrono::Utc::now().timestamp_millis()).to_le_bytes().to_vec(),
                ),
            ]),
        };
        let bytes = challenge.to_bytes();
        {
            let mut c = st.challenges.lock().expect("poisoned");
            c.push_back((msg.clone(), bytes.clone(), server_challenge));
            while c.len() > 16 {
                c.pop_front();
            }
        }
        st.stats.lock().expect("poisoned").challenges += 1;
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, format!("NTLM {}", b64.encode(bytes)))],
        )
            .into_response();
    }
    let f = form(&body);
    let (domain, user) = ntlm::split_user(&st.opts.windows_user);
    let ok = ntlm::Authenticate::parse(&msg).is_some_and(|a| {
        a.user.eq_ignore_ascii_case(&user)
            && a.domain.eq_ignore_ascii_case(&domain)
            && st
                .challenges
                .lock()
                .expect("poisoned")
                .iter()
                .any(|(neg, ch, sc)| a.verify(&st.opts.windows_password, sc, neg, ch))
    }) && f.get("grant_type").map(String::as_str) == Some("windows_credentials");
    if !ok {
        st.stats.lock().expect("poisoned").windows_refused += 1;
        return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "NTLM")]).into_response();
    }
    st.stats.lock().expect("poisoned").windows_tokens += 1;
    axum::Json(issue(&st)).into_response()
}

fn camera_json(c: &FakeCamera) -> Value {
    json!({
        "id": c.id.to_uppercase(), "name": c.name, "displayName": c.name, "enabled": c.enabled, "channel": 0,
        "relations": { "self": { "type": "cameras", "id": c.id }, "parent": { "type": "hardware", "id": c.hardware } }
    })
}

fn find<'a>(st: &'a St, id: &str) -> Option<&'a FakeCamera> {
    st.opts.cameras.iter().find(|c| c.id.eq_ignore_ascii_case(id))
}

async fn cameras(State(st): State<Arc<St>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    let all = q.contains_key("disabled");
    let list: Vec<Value> = st.opts.cameras.iter().filter(|c| all || c.enabled).map(camera_json).collect();
    axum::Json(json!({ "array": list })).into_response()
}

async fn streams(State(st): State<Arc<St>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    let Some(c) = find(&st, &id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut list = vec![
        json!({ "name": "Video stream 1", "streamReferenceId": STREAM_1.to_uppercase(), "liveDefault": true, "liveMode": "WhenNeeded" }),
    ];
    if c.streams > 1 {
        list.push(
            json!({ "name": "Video stream 2", "streamReferenceId": STREAM_2.to_uppercase(), "liveDefault": false, "liveMode": "Always" }),
        );
    }
    axum::Json(json!({ "array": [{ "displayName": "Video stream 1", "stream": list,
        "relations": { "parent": { "type": "cameras", "id": c.id } } }] }))
    .into_response()
}

async fn hardware(State(st): State<Arc<St>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    match st.opts.cameras.iter().find(|c| c.hardware.eq_ignore_ascii_case(&id)) {
        Some(c) => axum::Json(json!({ "data": { "id": c.hardware, "name": c.model, "model": c.model, "address": "http://192.0.2.10/" } }))
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn event_types(State(st): State<Arc<St>>, headers: HeaderMap) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    let t = |id: &str, name: &str| json!({ "id": id.to_uppercase(), "name": name, "displayName": name });
    axum::Json(json!({ "array": [
        t(MOTION_STARTED, "Motion Started"),
        t(MOTION_STOPPED, "Motion Stopped"),
        t(PERSON_STARTED, "Person Detection Started"),
        t(PERSON_STOPPED, "Person Detection Stopped"),
        t(VEHICLE_DETECTED, "Vehicle detected"),
        t(RECORDING_STARTED, "Recording Started"),
    ] }))
    .into_response()
}

async fn camera_task(
    State(st): State<Arc<St>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    if find(&st, &id).is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    if q.get("task").map(String::as_str) != Some("JpegGetLive") {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "httpCode": 400, "details": [{ "errorText": "unknown task" }] })),
        )
            .into_response();
    }
    st.stats.lock().expect("poisoned").snapshots += 1;
    axum::Json(json!({ "result": {
        "frameDateTime": chrono::Utc::now().to_rfc3339(),
        "jpegDataAsBase64": base64::engine::general_purpose::STANDARD.encode(JPEG),
        "state": "Success",
    } }))
    .into_response()
}

fn bad(text: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(json!({ "httpCode": 400, "details": [{ "errorText": text }] })),
    )
        .into_response()
}

async fn start_session(State(st): State<Arc<St>>, headers: HeaderMap, axum::Json(body): axum::Json<Value>) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    let by_device = body["deviceId"].as_str();
    if by_device.is_some() && !st.opts.device_id {
        st.stats.lock().expect("poisoned").device_refused += 1;
        return bad("deviceId is not supported on this server");
    }
    let Some(cam) = by_device.or(body["cameraId"].as_str()).and_then(|id| find(&st, id)).cloned() else {
        return bad("No such camera found");
    };
    if !cam.enabled {
        return bad("The camera is disabled");
    }
    if let Some(s) = body["streamId"].as_str()
        && !(s.eq_ignore_ascii_case(STREAM_1) || (cam.streams > 1 && s.eq_ignore_ascii_case(STREAM_2)))
    {
        return bad("No such stream");
    }
    let sound = by_device.is_some() && cam.microphone && body["includeAudio"].as_bool().unwrap_or(true);
    let (to_sender, from_rx) = mpsc::channel::<FromClient>(32);
    let (to_tx, mut to_rx) = mpsc::channel::<ToClient>(32);
    let (stop_tx, stop_rx) = oneshot::channel();
    let counter: Arc<dyn Counter> = Arc::new(Count(Arc::clone(&st)));
    let media = Media {
        audio: sound,
        end_on_disconnect: true,
    };
    let id = uuid_like();
    {
        let mut s = st.stats.lock().expect("poisoned");
        s.sessions_started += 1;
        s.sessions_now += 1;
        if by_device.is_some() {
            s.device_sessions += 1;
        } else {
            s.camera_sessions += 1;
        }
        if sound {
            s.sound_sessions += 1;
        }
    }
    let ended_st = Arc::clone(&st);
    let ended_id = id.clone();
    tokio::spawn(async move {
        let _ = sender::sender_with(
            Side::Offerer,
            from_rx,
            to_tx,
            stop_rx,
            Duration::from_secs(30 * 60),
            None,
            counter,
            media,
        )
        .await;
        ended_st.stats.lock().expect("poisoned").sessions_now -= 1;
        ended_st.sessions.lock().expect("poisoned").remove(&ended_id);
    });
    let Ok(Some(ToClient::Offer(offer))) = tokio::time::timeout(Duration::from_secs(5), to_rx.recv()).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    // The gateway's candidates come only from its candidates' endpoint.
    let offer: String = offer
        .split("\r\n")
        .filter(|l| !l.starts_with("a=candidate") && !l.starts_with("a=end-of-candidates"))
        .map(|l| format!("{l}\r\n"))
        .collect::<String>()
        .trim_end_matches("\r\n")
        .to_string()
        + "\r\n";
    let candidates: Arc<Mutex<Vec<String>>> = Arc::default();
    let c = Arc::clone(&candidates);
    tokio::spawn(async move {
        while let Some(m) = to_rx.recv().await {
            if let ToClient::Candidate(line) = m {
                c.lock()
                    .expect("poisoned")
                    .push(json!({ "candidate": line, "sdpMid": "0", "sdpMLineIndex": 0 }).to_string());
            }
        }
    });
    st.sessions.lock().expect("poisoned").insert(
        id.clone(),
        Session {
            to_sender,
            candidates,
            _stop: stop_tx,
        },
    );
    axum::Json(json!({
        "sessionId": id,
        "deviceId": by_device,
        "offerSDP": json!({ "type": "offer", "sdp": offer }).to_string(),
        "answerSDP": Value::Null,
    }))
    .into_response()
}

async fn patch_session(
    State(st): State<Arc<St>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    let tx = match st.sessions.lock().expect("poisoned").get(&id) {
        Some(s) => s.to_sender.clone(),
        None => return bad("Unknown session"),
    };
    if let Some(answer) = body["answerSDP"].as_str() {
        let Some(sdp) = sdp_of(answer) else {
            return bad("The answer didn't read");
        };
        st.stats.lock().expect("poisoned").answers += 1;
        let _ = tx.send(FromClient::Answer(sdp)).await;
    }
    if let Some(token) = body["token"].as_str() {
        let valid = st
            .tokens
            .lock()
            .expect("poisoned")
            .get(token)
            .is_some_and(|u| tokio::time::Instant::now() < *u);
        if !valid {
            return bad("The token isn't valid");
        }
        st.stats.lock().expect("poisoned").token_patches += 1;
    }
    axum::Json(json!({ "sessionId": id })).into_response()
}

async fn get_candidates(State(st): State<Arc<St>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    let list = match st.sessions.lock().expect("poisoned").get(&id) {
        Some(s) => s.candidates.lock().expect("poisoned").clone(),
        None => return bad("Unable to get ICE candidates"),
    };
    st.stats.lock().expect("poisoned").candidate_reads += 1;
    axum::Json(json!({ "sessionId": id, "candidates": list })).into_response()
}

async fn post_candidates(
    State(st): State<Arc<St>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    if !authed(&st, &headers) {
        return unauthorized(&st);
    }
    let tx = match st.sessions.lock().expect("poisoned").get(&id) {
        Some(s) => s.to_sender.clone(),
        None => return bad("Unable to add the ICE candidates"),
    };
    for c in body["candidates"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if let Some(line) = candidate_of(c) {
            st.stats.lock().expect("poisoned").candidates_in += 1;
            let _ = tx.send(FromClient::Candidate(line)).await;
        }
    }
    axum::Json(json!({ "sessionId": id, "candidates": [] })).into_response()
}

async fn events_ws(State(st): State<Arc<St>>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if !authed(&st, &headers) {
        st.stats.lock().expect("poisoned").ws_refused += 1;
        return StatusCode::UNAUTHORIZED.into_response();
    }
    st.stats.lock().expect("poisoned").ws_connections += 1;
    ws.on_upgrade(move |socket| ess(st, socket))
}

/// One Events and State connection.
async fn ess(st: Arc<St>, mut socket: WebSocket) {
    let mut wake = st.events.subscribe();
    let mut drop = st.drop.subscribe();
    let mut session: Option<String> = None;
    // The absolute index of the session's next event to send.
    let mut next = 0u64;
    let send = |v: Value| Message::Text(v.to_string().into());
    loop {
        tokio::select! {
            _ = drop.recv() => {
                let _ = socket.send(Message::Close(None)).await;
                return;
            }
            w = wake.recv() => {
                if matches!(w, Err(broadcast::error::RecvError::Closed)) {
                    return;
                }
            }
            m = socket.recv() => {
                let Some(Ok(Message::Text(t))) = m else {
                    match m {
                        Some(Ok(_)) => continue,
                        _ => return,
                    }
                };
                let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                let cid = v["commandId"].clone();
                match v["command"].as_str() {
                    Some("startSession") => {
                        let asked = v["sessionId"].as_str().unwrap_or_default().to_string();
                        let last = v["eventId"].as_str().unwrap_or_default().to_string();
                        let resumed = st.ess.lock().expect("poisoned").get(&asked).map(|s| {
                            let after = s.queue.iter().position(|e| e["id"] == last.as_str()).map_or(0, |i| i + 1);
                            s.base + after as u64
                        });
                        match resumed {
                            Some(from) => {
                                st.stats.lock().expect("poisoned").resumed += 1;
                                session = Some(asked.clone());
                                next = from;
                                let _ = socket.send(send(json!({ "commandId": cid, "sessionId": asked, "inactiveTimeoutSeconds": 30, "status": 200 }))).await;
                            }
                            None => {
                                let id = uuid_like();
                                st.ess.lock().expect("poisoned").insert(
                                    id.clone(),
                                    EssSession { camera_filter: Vec::new(), queue: VecDeque::new(), base: 0 },
                                );
                                session = Some(id.clone());
                                next = 0;
                                let _ = socket.send(send(json!({ "commandId": cid, "sessionId": id, "inactiveTimeoutSeconds": 30, "status": 201 }))).await;
                            }
                        }
                    }
                    Some("addSubscription") => {
                        let Some(id) = session.clone() else {
                            let _ = socket.send(send(json!({ "commandId": cid, "status": 400, "error": { "errorText": "No session" } }))).await;
                            continue;
                        };
                        let mut filter = Vec::new();
                        for f in v["filters"].as_array().into_iter().flatten() {
                            if f["modifier"] == "include" {
                                filter.extend(f["sourceIds"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_ascii_lowercase));
                            }
                        }
                        if let Some(s) = st.ess.lock().expect("poisoned").get_mut(&id) {
                            s.camera_filter = filter;
                        }
                        st.stats.lock().expect("poisoned").subscriptions += 1;
                        let _ = socket.send(send(json!({ "commandId": cid, "subscriptionId": uuid_like(), "status": 200 }))).await;
                    }
                    _ => {
                        // A malformed command closes the connection.
                        let _ = socket.send(Message::Close(None)).await;
                        return;
                    }
                }
            }
        }
        // What the session has that this connection hasn't sent yet.
        let pending: Vec<Value> = {
            let ess = st.ess.lock().expect("poisoned");
            match session.as_ref().and_then(|id| ess.get(id)) {
                Some(s) => {
                    let skip = usize::try_from(next.saturating_sub(s.base)).unwrap_or(usize::MAX);
                    let out: Vec<Value> = s.queue.iter().skip(skip).cloned().collect();
                    next = s.base + s.queue.len() as u64;
                    out
                }
                None => Vec::new(),
            }
        };
        if !pending.is_empty() {
            st.stats.lock().expect("poisoned").events_sent += u32::try_from(pending.len()).unwrap_or(u32::MAX);
            if socket.send(send(json!({ "events": pending }))).await.is_err() {
                return;
            }
        }
    }
}

async fn fake_event(State(st): State<Arc<St>>, axum::Json(body): axum::Json<Value>) -> StatusCode {
    match (body["camera"].as_str(), body["type"].as_str()) {
        (Some(c), Some(t)) => {
            push_event(&st, c, t);
            StatusCode::NO_CONTENT
        }
        _ => StatusCode::BAD_REQUEST,
    }
}

async fn fake_drop(State(st): State<Arc<St>>) -> StatusCode {
    let _ = st.drop.send(());
    StatusCode::NO_CONTENT
}

async fn fake_state(State(st): State<Arc<St>>) -> axum::Json<Stats> {
    axum::Json(st.stats.lock().expect("poisoned").clone())
}
