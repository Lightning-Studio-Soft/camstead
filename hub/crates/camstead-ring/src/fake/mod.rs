//! A fake Ring cloud (feature `fake`) for tests, the example and QA,
//! shaped from ring-client-api's code and types: Ring's OAuth with the
//! two-step code (`412`, then `400 Verification Code…` for a wrong one),
//! refresh tokens that turn over on every refresh (the old one stops
//! working), the session, `ring_devices`, snapshots, a location's event
//! history, the live-view ticket, and the signalling WebSocket whose
//! `live_view` starts a str0m sender: a looped H.264 test pattern (made
//! with ffmpeg's testsrc2, `testsrc.h264`) and a 440 Hz tone (G.711, or
//! Opus when its answer has only Opus: [`FakeAudio`]).
//!
//! Two-way talk: the sender also hears the hub's audio on the session
//! (Opus or G.711 µ-law, decoded to 8 kHz PCM), and the signalling socket
//! takes `camera_options` with `stealth_mode` (false: the speaker on). The
//! camera "plays" only what comes while its speaker is on; packets that
//! come while it's off are counted apart.
//!
//! No real token, id or MAC: everything here is made up.
//!
//! Controls: `POST /_fake/ding/{id}`, `/_fake/motion/{id}?person=1`,
//! `/_fake/revoke` (every token stops working), `/_fake/expire` (access
//! tokens only), `/_fake/down` and `/_fake/up` (every answer `503`),
//! `/_fake/offline/{id}/{0|1}`, `/_fake/talk/clear`; `GET /_fake/state`,
//! `GET /_fake/talk.wav` (what the speaker played, 8 kHz mono).

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::Router;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use str0m::change::SdpOffer;
use str0m::format::Codec;
use str0m::media::{Frequency, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, RtcConfig};
use tokio::sync::{mpsc, oneshot};

/// ffmpeg's testsrc2, 480×270 at 15 fps, a keyframe a second, Constrained
/// Baseline, two seconds (looped).
pub const TEST_PATTERN: &[u8] = include_bytes!("testsrc.h264");

/// One of the fake account's devices.
#[derive(Debug, Clone)]
pub struct FakeDevice {
    pub id: u64,
    pub name: String,
    /// A Ring kind (`cocoa_doorbell_v2`, `hp_cam_v2`…).
    pub kind: String,
    pub doorbell: bool,
    pub battery: bool,
    pub light: bool,
    pub siren: bool,
    pub location: String,
}

impl FakeDevice {
    pub fn doorbell(id: u64, name: &str) -> Self {
        Self {
            id,
            name: name.into(),
            kind: "cocoa_doorbell_v2".into(),
            doorbell: true,
            battery: true,
            light: false,
            siren: false,
            location: "fake-location-1".into(),
        }
    }

    pub fn spotlight(id: u64, name: &str) -> Self {
        Self {
            id,
            name: name.into(),
            kind: "hp_cam_v2".into(),
            doorbell: false,
            battery: false,
            light: true,
            siren: true,
            location: "fake-location-1".into(),
        }
    }

    /// A third-party camera Ring shows through Ring Edge: no speaker.
    pub fn third_party(id: u64, name: &str) -> Self {
        Self {
            id,
            name: name.into(),
            kind: "onvif_camera".into(),
            doorbell: false,
            battery: false,
            light: false,
            siren: false,
            location: "fake-location-1".into(),
        }
    }
}

/// The audio codecs the fake's answer keeps. Ring answers with "either
/// opus or pcmu" (ring-client-api's `streaming-session.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FakeAudio {
    /// Both as offered (str0m's answer): the tone in G.711.
    #[default]
    Both,
    /// Opus alone: the tone in Opus.
    Opus,
    /// G.711 µ-law alone.
    Pcmu,
}

impl std::str::FromStr for FakeAudio {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "both" => Ok(Self::Both),
            "opus" => Ok(Self::Opus),
            "pcmu" => Ok(Self::Pcmu),
            _ => Err(format!("{s}: both, opus or pcmu")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub email: String,
    pub password: String,
    pub code: String,
    /// How Ring says it sent the code: `sms`, `email`, `totp`.
    pub tsv_state: String,
    pub devices: Vec<FakeDevice>,
    /// Annex B H.264 to loop.
    pub h264: Vec<u8>,
    pub fps: u32,
    /// Access tokens' lifetime (`expires_in`).
    pub expires_in: u64,
    /// The audio codecs its answer keeps.
    pub audio: FakeAudio,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            email: "owner@example.com".into(),
            password: "Fake-ring-pass-1".into(),
            code: "123456".into(),
            tsv_state: "sms".into(),
            devices: vec![FakeDevice::doorbell(30, "Front Door"), FakeDevice::spotlight(12, "Driveway")],
            h264: TEST_PATTERN.to_vec(),
            fps: 15,
            expires_in: 3600,
            audio: FakeAudio::Both,
        }
    }
}

/// The longest talk the fake keeps: 60 s at 8 kHz.
const TALK_KEPT: usize = 60 * 8000;

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Password grants without a code (each "sends" one).
    pub codes_sent: u32,
    pub wrong_codes: u32,
    pub sign_ins: u32,
    pub refreshes: u32,
    /// Refresh grants with a token that no longer works.
    pub refused_refreshes: u32,
    pub sessions: u32,
    pub device_lists: u32,
    pub snapshots: u32,
    pub event_reads: u32,
    /// Live-view tickets handed out: none before the owner turns video on.
    pub tickets: u32,
    /// `live_view` offers taken (Ring sessions started).
    pub live_views: u32,
    /// Sessions running now.
    pub live_now: u32,
    /// Sessions ended (a `close` or the socket closing).
    pub live_ended: u32,
    /// `activate_session` seen.
    pub activated: u32,
    pub frames_sent: u64,
    pub sirens: Vec<(u64, bool)>,
    pub lights: Vec<(u64, bool)>,
    /// Requests refused for a missing or old access token.
    pub unauthorized: u32,
    /// `camera_options` seen, in order: `true` for `stealth_mode: false`
    /// (the speaker on), `false` for `stealth_mode: true`.
    pub speaker_changes: Vec<bool>,
    /// The speaker of the last session told, now.
    pub speaker_on: bool,
    /// `camera_options` naming another session or none.
    pub camera_options_refused: u32,
    /// Audio packets the hub sent on a session (talk).
    pub talk_packets: u64,
    /// Of them, those that came while the speaker was off (not played).
    pub talk_packets_muted: u64,
    /// The codec they came in: `opus` or `pcmu`.
    pub talk_codec: Option<String>,
    /// Samples the speaker played (8 kHz), decoded.
    pub talk_samples: u64,
}

struct Shared {
    opts: Options,
    stats: Mutex<Stats>,
    refresh_tokens: Mutex<HashSet<String>>,
    access_tokens: Mutex<HashSet<String>>,
    tickets: Mutex<HashSet<String>>,
    /// Newest first, per location: `(location, event)`.
    events: Mutex<Vec<(String, Value)>>,
    offline: Mutex<HashSet<u64>>,
    down: AtomicBool,
    counter: Mutex<u64>,
    aus: Vec<(Vec<u8>, bool)>,
    /// Each session's speaker, as `camera_options` left it.
    speakers: Mutex<HashMap<String, bool>>,
    /// What the speakers played, 8 kHz mono (at most [`TALK_KEPT`]).
    talk_pcm: Mutex<Vec<i16>>,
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
}

/// A running fake cloud; stops when dropped.
pub struct FakeRing {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeRing {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeRing {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0).await
    }

    pub async fn start_on(opts: Options, port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake Ring cloud");
        let addr = listener.local_addr().unwrap();
        let aus = access_units(&opts.h264);
        let shared = Arc::new(Shared {
            opts,
            stats: Mutex::new(Stats::default()),
            refresh_tokens: Mutex::new(HashSet::new()),
            access_tokens: Mutex::new(HashSet::new()),
            tickets: Mutex::new(HashSet::new()),
            events: Mutex::new(Vec::new()),
            offline: Mutex::new(HashSet::new()),
            down: AtomicBool::new(false),
            counter: Mutex::new(0),
            aus,
            speakers: Mutex::new(HashMap::new()),
            talk_pcm: Mutex::new(Vec::new()),
        });
        let app = Router::new()
            .route("/oauth/token", post(oauth))
            .route("/clients_api/session", post(session))
            .route("/clients_api/ring_devices", get(devices))
            .route("/clients_api/locations/{loc}/events", get(events))
            .route("/clients_api/doorbots/{id}/{action}", put(doorbot_action))
            .route("/snapshots/next/{id}", get(snapshot))
            .route("/api/v1/clap/ticket/request/signalsocket", post(ticket))
            .route("/ws", get(ws))
            .route("/_fake/ding/{id}", post(fake_ding))
            .route("/_fake/motion/{id}", post(fake_motion))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/offline/{id}/{on}", post(fake_offline))
            .route("/_fake/state", get(fake_state))
            .route("/_fake/talk.wav", get(fake_talk_wav))
            .route("/_fake/talk/clear", post(fake_talk_clear))
            .with_state(Arc::clone(&shared));
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, shared, task }
    }

    /// `http://127.0.0.1:<port>/`, for `Endpoints::at`.
    pub fn url(&self) -> url::Url {
        url::Url::parse(&format!("http://{}/", self.addr)).unwrap()
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn options(&self) -> &Options {
        &self.shared.opts
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().unwrap().clone()
    }

    pub fn ding(&self, id: u64) {
        add_event(&self.shared, id, "ding", false);
    }

    pub fn motion(&self, id: u64, person: bool) {
        add_event(&self.shared, id, "motion", person);
    }

    /// Every token stops working (signed out in Ring's Control Center).
    pub fn revoke(&self) {
        self.shared.refresh_tokens.lock().unwrap().clear();
        self.shared.access_tokens.lock().unwrap().clear();
    }

    /// Access tokens stop working (the client refreshes, and Ring turns
    /// the refresh token over).
    pub fn expire(&self) {
        self.shared.access_tokens.lock().unwrap().clear();
    }

    /// Every answer `503` while down.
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

    /// Refresh tokens that work now.
    pub fn refresh_tokens(&self) -> Vec<String> {
        self.shared.refresh_tokens.lock().unwrap().iter().cloned().collect()
    }

    /// What the speakers played so far: 8 kHz mono PCM.
    pub fn talk_pcm(&self) -> Vec<i16> {
        self.shared.talk_pcm.lock().unwrap().clone()
    }

    /// Forgets what the speakers played and the talk counts.
    pub fn clear_talk(&self) {
        clear_talk(&self.shared);
    }
}

fn clear_talk(s: &Shared) {
    s.talk_pcm.lock().unwrap().clear();
    s.stat(|st| {
        st.talk_packets = 0;
        st.talk_packets_muted = 0;
        st.talk_samples = 0;
        st.talk_codec = None;
        st.speaker_changes.clear();
    });
}

fn add_event(s: &Shared, id: u64, kind: &str, person: bool) {
    let Some(d) = s.opts.devices.iter().find(|d| d.id == id) else {
        return;
    };
    let n = s.next();
    let e = json!({
        "ding_id": 7_000_000 + n,
        "ding_id_str": format!("{}", 7_000_000_000u64 + n),
        "doorbot_id": id,
        "kind": kind,
        "created_at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "favorite": false,
        "recorded": false,
        "recording_status": "ready",
        "state": "completed",
        "cv_properties": { "detection_type": if person { json!("human") } else { Value::Null }, "person_detected": if person { json!(true) } else { Value::Null }, "stream_broken": null },
    });
    s.events.lock().unwrap().insert(0, (d.location.clone(), e));
}

fn down(s: &Shared) -> Option<Response> {
    s.down
        .load(Ordering::SeqCst)
        .then(|| StatusCode::SERVICE_UNAVAILABLE.into_response())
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

#[derive(Deserialize)]
struct Grant {
    grant_type: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    client_id: String,
}

async fn oauth(State(s): State<Arc<Shared>>, headers: HeaderMap, Json(g): Json<Grant>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if g.client_id != "ring_official_android" || headers.get("hardware_id").is_none() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_client"}))).into_response();
    }
    let issue = |s: &Shared| {
        let rt = s.token("fake-rt");
        let at = s.token("fake-at");
        s.refresh_tokens.lock().unwrap().insert(rt.clone());
        s.access_tokens.lock().unwrap().insert(at.clone());
        Json(json!({
            "access_token": at, "expires_in": s.opts.expires_in, "refresh_token": rt,
            "scope": "client", "token_type": "Bearer"
        }))
        .into_response()
    };
    match g.grant_type.as_str() {
        "password" => {
            if g.username.trim().to_lowercase() != s.opts.email || g.password != s.opts.password {
                return (StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid_grant"}))).into_response();
            }
            let code = headers.get("2fa-code").and_then(|v| v.to_str().ok()).unwrap_or_default();
            if code.is_empty() {
                s.stat(|st| st.codes_sent += 1);
                return (
                    StatusCode::PRECONDITION_FAILED,
                    Json(json!({"next_time_in_secs": 60, "phone": "+1xxxxxxxx00", "tsv_state": s.opts.tsv_state})),
                )
                    .into_response();
            }
            if code != s.opts.code {
                s.stat(|st| st.wrong_codes += 1);
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error": "Verification Code is invalid or expired"})),
                )
                    .into_response();
            }
            s.stat(|st| st.sign_ins += 1);
            issue(&s)
        }
        "refresh_token" => {
            // Ring turns the refresh token over: the old one stops working.
            if !s.refresh_tokens.lock().unwrap().remove(&g.refresh_token) {
                s.stat(|st| st.refused_refreshes += 1);
                return (StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid_grant"}))).into_response();
            }
            s.stat(|st| st.refreshes += 1);
            issue(&s)
        }
        _ => (StatusCode::BAD_REQUEST, Json(json!({"error": "unsupported_grant_type"}))).into_response(),
    }
}

async fn session(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    s.stat(|st| st.sessions += 1);
    Json(json!({"profile": {"id": 1, "email": s.opts.email, "first_name": "Fake", "last_name": "Owner", "hardware_id": headers.get("hardware_id").and_then(|v| v.to_str().ok()).unwrap_or_default()}})).into_response()
}

fn device_json(s: &Shared, d: &FakeDevice) -> Value {
    let online = !s.offline.lock().unwrap().contains(&d.id);
    let mut v = json!({
        "id": d.id,
        "description": d.name,
        "kind": d.kind,
        "location_id": d.location,
        "device_id": format!("fake{:08x}", d.id),
        "firmware_version": "cam-1.24.3100",
        "alerts": { "connection": if online { "online" } else { "offline" } },
        "settings": { "power_mode": if d.battery { "battery" } else { "wired" }, "live_view_disabled": false },
        "owned": true,
    });
    if d.battery {
        v["battery_life"] = json!("92");
    }
    if d.light {
        v["led_status"] = json!("off");
    }
    if d.siren {
        v["siren_status"] = json!({ "seconds_remaining": 0 });
    }
    v
}

async fn devices(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    s.stat(|st| st.device_lists += 1);
    let doorbots: Vec<Value> = s.opts.devices.iter().filter(|d| d.doorbell).map(|d| device_json(&s, d)).collect();
    let cams: Vec<Value> = s.opts.devices.iter().filter(|d| !d.doorbell).map(|d| device_json(&s, d)).collect();
    Json(json!({
        "doorbots": doorbots, "authorized_doorbots": [], "stickup_cams": cams,
        "chimes": [{"id": 900, "description": "Chime", "kind": "chime"}], "base_stations": [], "beams_bridges": [], "other": []
    }))
    .into_response()
}

async fn events(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(loc): Path<String>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    s.stat(|st| st.event_reads += 1);
    let list: Vec<Value> = s
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|(l, _)| *l == loc)
        .take(20)
        .map(|(_, e)| e.clone())
        .collect();
    Json(json!({ "events": list, "meta": { "pagination_key": "" } })).into_response()
}

async fn doorbot_action(State(s): State<Arc<Shared>>, headers: HeaderMap, Path((id, action)): Path<(u64, String)>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match action.as_str() {
        "siren_on" | "siren_off" => s.stat(|st| st.sirens.push((id, action == "siren_on"))),
        "floodlight_light_on" | "floodlight_light_off" => s.stat(|st| st.lights.push((id, action == "floodlight_light_on"))),
        _ => return StatusCode::NOT_FOUND.into_response(),
    }
    StatusCode::NO_CONTENT.into_response()
}

/// A small JPEG (markers only; nothing decodes it).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x0b]);
    v.extend_from_slice(b"fake ring");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

async fn snapshot(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(id): Path<u64>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !s.opts.devices.iter().any(|d| d.id == id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.snapshots += 1);
    ([("content-type", "image/jpeg")], test_jpeg()).into_response()
}

async fn ticket(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !authorized(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let t = s.token("fake-ticket");
    s.tickets.lock().unwrap().insert(t.clone());
    s.stat(|st| st.tickets += 1);
    Json(json!({ "ticket": t, "responseTimestamp": 0 })).into_response()
}

#[derive(Deserialize)]
struct WsQuery {
    #[serde(default)]
    token: String,
    #[serde(default)]
    api_version: String,
}

async fn ws(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<WsQuery>, up: WebSocketUpgrade) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    // Ring closes a socket without the app's user agent.
    let ua = headers.get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if ua != "android:com.ringapp" || q.api_version != "4.0" || !s.tickets.lock().unwrap().remove(&q.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    up.on_upgrade(move |socket| signalling(s, socket))
}

async fn signalling(s: Arc<Shared>, mut socket: WebSocket) {
    let (out_tx, mut out_rx) = mpsc::channel::<String>(64);
    let mut media: Option<(oneshot::Sender<()>, String, u64)> = None;
    loop {
        tokio::select! {
            m = socket.recv() => {
                let Some(Ok(m)) = m else { break };
                let WsMessage::Text(text) = m else { continue };
                let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                match v["method"].as_str().unwrap_or_default() {
                    "live_view" if media.is_none() => {
                        let doorbot = v["body"]["doorbot_id"].as_u64().unwrap_or_default();
                        let sdp = v["body"]["sdp"].as_str().unwrap_or_default().to_string();
                        let dialog = v["dialog_id"].as_str().unwrap_or_default().to_string();
                        if !s.opts.devices.iter().any(|d| d.id == doorbot) {
                            let _ = out_tx.send(json!({"method":"close","dialog_id":dialog,"body":{"doorbot_id":doorbot,"reason":{"code":5,"text":"no such device"}}}).to_string()).await;
                            continue;
                        }
                        let session_id = format!("fake-session-{}", s.next());
                        let (stop_tx, stop_rx) = oneshot::channel();
                        s.stat(|st| { st.live_views += 1; st.live_now += 1; });
                        let _ = out_tx.send(json!({"method":"session_created","dialog_id":dialog,"body":{"doorbot_id":doorbot,"session_id":session_id}}).to_string()).await;
                        tokio::spawn(sender(Arc::clone(&s), sdp, doorbot, dialog, session_id.clone(), out_tx.clone(), stop_rx));
                        media = Some((stop_tx, session_id, doorbot));
                    }
                    "activate_session" => s.stat(|st| st.activated += 1),
                    // The speaker (ring-client-api's `activateCameraSpeaker`):
                    // `stealth_mode` false turns it on.
                    "camera_options" => {
                        let body = &v["body"];
                        match (&media, body["session_id"].as_str(), body["stealth_mode"].as_bool()) {
                            (Some((_, ours, d)), Some(sid), Some(stealth)) if ours == sid && body["doorbot_id"].as_u64() == Some(*d) => {
                                s.speakers.lock().unwrap().insert(sid.to_string(), !stealth);
                                s.stat(|st| { st.speaker_changes.push(!stealth); st.speaker_on = !stealth; });
                            }
                            _ => s.stat(|st| st.camera_options_refused += 1),
                        }
                    }
                    "ping" => {
                        if let Some((_, sid, d)) = &media {
                            let _ = out_tx.send(json!({"method":"pong","body":{"doorbot_id":d,"session_id":sid}}).to_string()).await;
                        }
                    }
                    "close" => break,
                    _ => {}
                }
            }
            out = out_rx.recv() => {
                let Some(text) = out else { break };
                if socket.send(WsMessage::Text(text.into())).await.is_err() {
                    break;
                }
            }
        }
    }
    if let Some((_, sid, _)) = media.take() {
        let was_on = s.speakers.lock().unwrap().remove(&sid).unwrap_or(false);
        s.stat(|st| {
            st.live_now = st.live_now.saturating_sub(1);
            st.live_ended += 1;
            if was_on {
                st.speaker_on = false;
            }
        });
    }
}

/// The hub's voice as the camera hears it: decoded to 8 kHz.
enum Heard {
    Opus(Box<opus::Decoder>),
    Pcmu,
}

impl Heard {
    fn decode(&mut self, data: &[u8]) -> Vec<i16> {
        match self {
            Heard::Opus(d) => {
                let mut pcm = vec![0i16; 960];
                let n = d.decode(data, &mut pcm, false).unwrap_or(0);
                pcm.truncate(n);
                pcm
            }
            Heard::Pcmu => data.iter().map(|b| crate::talk::ulaw_decode(*b)).collect(),
        }
    }
}

/// One audio packet from the hub (talk): counted, and played (kept) while
/// the session's speaker is on.
fn heard(s: &Shared, session: &str, codec: Codec, data: &[u8], decoder: &mut Option<Heard>) {
    let name = match codec {
        Codec::Opus => "opus",
        Codec::PCMU => "pcmu",
        _ => return,
    };
    let on = s.speakers.lock().unwrap().get(session).copied().unwrap_or(false);
    s.stat(|st| {
        st.talk_packets += 1;
        st.talk_codec = Some(name.to_string());
        if !on {
            st.talk_packets_muted += 1;
        }
    });
    if !on {
        return;
    }
    let d = decoder.get_or_insert_with(|| match codec {
        Codec::Opus => Heard::Opus(Box::new(opus::Decoder::new(8000, opus::Channels::Mono).expect("an Opus decoder"))),
        _ => Heard::Pcmu,
    });
    let pcm = d.decode(data);
    let mut kept = s.talk_pcm.lock().unwrap();
    let room = TALK_KEPT.saturating_sub(kept.len());
    kept.extend_from_slice(&pcm[..pcm.len().min(room)]);
    drop(kept);
    s.stat(|st| st.talk_samples += pcm.len() as u64);
}

/// Ring's media server for one session: answers the offer, then sends
/// the test pattern and a tone once connected, and hears the hub's talk.
async fn sender(
    s: Arc<Shared>,
    offer: String,
    doorbot: u64,
    dialog: String,
    session: String,
    out: mpsc::Sender<String>,
    mut stop: oneshot::Receiver<()>,
) {
    let Ok(socket) = camstead_udp::bind("127.0.0.1:0").await else {
        return;
    };
    let Ok(local) = socket.local_addr() else { return };
    let audio_codecs = s.opts.audio;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_pcmu(audio_codecs != FakeAudio::Opus, false)
        .enable_opus(audio_codecs != FakeAudio::Pcmu, false)
        .build(Instant::now());
    let Ok(candidate) = Candidate::host(local, "udp") else { return };
    let cand = candidate.to_sdp_string();
    rtc.add_local_candidate(candidate);
    let Ok(offer) = SdpOffer::from_sdp_string(&offer) else { return };
    let Ok(answer) = rtc.sdp_api().accept_offer(offer) else { return };
    let body = |extra: Value| {
        let mut b = json!({"doorbot_id": doorbot, "session_id": session});
        if let (Some(b), Value::Object(e)) = (b.as_object_mut(), extra) {
            b.extend(e);
        }
        b
    };
    let send = |method: &str, extra: Value| json!({"method": method, "dialog_id": dialog, "body": body(extra)}).to_string();
    let _ = out
        .send(send("sdp", json!({"sdp": answer.to_sdp_string(), "type": "answer"})))
        .await;
    let _ = out.send(send("ice", json!({"ice": cand, "mlineindex": 0}))).await;
    let _ = out.send(send("camera_started", json!({}))).await;
    let _ = out
        .send(send("notification", json!({"is_ok": true, "text": "camera_connected"})))
        .await;

    let mut video: Option<(Mid, Pt)> = None;
    // The tone's codec: G.711 when the answer has it, else Opus.
    let mut audio: Option<(Mid, Pt, Codec)> = None;
    let mut tone_opus: Option<opus::Encoder> = None;
    let mut heard_decoder: Option<Heard> = None;
    let mut connected = false;
    let mut frame_tick = tokio::time::interval(Duration::from_millis(1000 / u64::from(s.opts.fps.max(1))));
    let mut audio_tick = tokio::time::interval(Duration::from_millis(20));
    let mut frame = 0usize;
    let mut sent_frames = 0u64;
    let mut tone = 0u64;
    let mut buf = vec![0u8; 2048];
    loop {
        let wait = loop {
            match rtc.poll_output() {
                Ok(Output::Timeout(t)) => break t.saturating_duration_since(Instant::now()).min(Duration::from_millis(200)),
                Ok(Output::Transmit(t)) => {
                    let _ = socket.send_to(&t.contents, t.destination).await;
                }
                Ok(Output::Event(e)) => match e {
                    Event::Connected => connected = true,
                    Event::MediaAdded(m) => {
                        let wants: &[Codec] = if m.kind == MediaKind::Video {
                            &[Codec::H264]
                        } else {
                            &[Codec::PCMU, Codec::Opus]
                        };
                        let found = rtc.writer(m.mid).and_then(|w| {
                            wants
                                .iter()
                                .find_map(|c| w.payload_params().find(|p| p.spec().codec == *c).map(|p| (p.pt(), *c)))
                        });
                        if let Some((pt, codec)) = found {
                            if m.kind == MediaKind::Video {
                                video = Some((m.mid, pt));
                            } else {
                                audio = Some((m.mid, pt, codec));
                            }
                        }
                    }
                    // The hub's talk.
                    Event::MediaData(d) if audio.is_some_and(|(mid, _, _)| mid == d.mid) => {
                        heard(&s, &session, d.params.spec().codec, &d.data, &mut heard_decoder);
                    }
                    Event::KeyframeRequest(_) => {
                        // Start again from the pattern's next keyframe.
                        while !s.aus[frame % s.aus.len()].1 {
                            frame += 1;
                        }
                    }
                    _ => {}
                },
                Err(_) => {
                    let _ = out.send(send("close", json!({"reason": {"code": 0, "text": "rtc"}}))).await;
                    return;
                }
            }
        };
        tokio::select! {
            _ = &mut stop => break,
            r = socket.recv_from(&mut buf) => {
                let Ok((n, source)) = r else { break };
                let Ok(contents) = buf[..n].try_into() else { continue };
                let _ = rtc.handle_input(Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: local, contents }));
            }
            _ = tokio::time::sleep(wait) => {
                let _ = rtc.handle_input(Input::Timeout(Instant::now()));
            }
            _ = frame_tick.tick() => {
                if let (true, Some((mid, pt))) = (connected, video)
                    && let Some(w) = rtc.writer(mid)
                {
                    let (au, _) = &s.aus[frame % s.aus.len()];
                    let ts = frame as u64 * 90_000 / u64::from(s.opts.fps.max(1));
                    if w.write(pt, Instant::now(), MediaTime::from_90khz(ts), au.clone()).is_ok() {
                        sent_frames += 1;
                        if sent_frames.is_multiple_of(15) {
                            s.stat(|st| st.frames_sent += 15);
                        }
                    }
                    frame += 1;
                }
            }
            _ = audio_tick.tick() => {
                if let (true, Some((mid, pt, codec))) = (connected, audio)
                    && let Some(w) = rtc.writer(mid)
                {
                    // 20 ms of a 440 Hz tone: 160 samples of G.711 µ-law,
                    // or 960 at 48 kHz as Opus.
                    let sample = |i: u64, rate: f64| (8000.0 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / rate).sin()) as i16;
                    if codec == Codec::Opus {
                        let enc = tone_opus.get_or_insert_with(|| {
                            opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Audio).expect("an Opus encoder")
                        });
                        let pcm: Vec<i16> = (0..960u64).map(|i| sample(tone * 6 + i, 48_000.0)).collect();
                        let mut out = vec![0u8; 1275];
                        if let Ok(n) = enc.encode(&pcm, &mut out) {
                            out.truncate(n);
                            let _ = w.write(pt, Instant::now(), MediaTime::new(tone * 6, Frequency::FORTY_EIGHT_KHZ), out);
                        }
                    } else {
                        let samples: Vec<u8> = (0..160u64).map(|i| linear_to_ulaw(sample(tone + i, 8000.0))).collect();
                        let _ = w.write(pt, Instant::now(), MediaTime::from_micros(tone * 125), samples);
                    }
                    tone += 160;
                }
            }
        }
    }
    rtc.disconnect();
}

/// G.711 µ-law of one sample (ITU-T G.711, as its reference encoder).
pub fn linear_to_ulaw(sample: i16) -> u8 {
    crate::talk::ulaw(sample)
}

/// 16-bit mono PCM at `rate` as a WAV file.
pub fn wav(pcm: &[i16], rate: u32) -> Vec<u8> {
    let data = (pcm.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + pcm.len() * 2);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&1u16.to_le_bytes()); // mono
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&(rate * 2).to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data.to_le_bytes());
    for s in pcm {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

/// The strongest of `candidates` (Hz) in `pcm` at `rate`, and its share of
/// the signal's power (Goertzel): how tests and QA tell a tone came through.
pub fn strongest_tone(pcm: &[i16], rate: u32, candidates: impl IntoIterator<Item = f64>) -> Option<(f64, f64)> {
    let n = pcm.len() as f64;
    if pcm.is_empty() {
        return None;
    }
    let total: f64 = pcm.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / n;
    if total <= 0.0 {
        return None;
    }
    candidates
        .into_iter()
        .map(|f| {
            let w = 2.0 * std::f64::consts::PI * f / f64::from(rate);
            let (mut s1, mut s2) = (0.0f64, 0.0f64);
            for x in pcm {
                let s0 = f64::from(*x) + 2.0 * w.cos() * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2) * 2.0 / (n * n);
            (f, power / total)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// The access units of an Annex B stream: parameter sets and SEI go with
/// the picture after them. `(bytes, keyframe)`.
pub fn access_units(h264: &[u8]) -> Vec<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut key = false;
    for nal in crate::peer::nal_units(h264) {
        let kind = nal.first().map(|b| b & 0x1f).unwrap_or(0);
        cur.extend_from_slice(&[0, 0, 0, 1]);
        cur.extend_from_slice(nal);
        if kind == 5 {
            key = true;
        }
        if kind == 1 || kind == 5 {
            out.push((std::mem::take(&mut cur), key));
            key = false;
        }
    }
    out
}

async fn fake_ding(State(s): State<Arc<Shared>>, Path(id): Path<u64>) -> StatusCode {
    add_event(&s, id, "ding", false);
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
struct MotionQuery {
    #[serde(default)]
    person: Option<u8>,
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(id): Path<u64>, Query(q): Query<MotionQuery>) -> StatusCode {
    add_event(&s, id, "motion", q.person == Some(1));
    StatusCode::NO_CONTENT
}

async fn fake_revoke(State(s): State<Arc<Shared>>) -> StatusCode {
    s.refresh_tokens.lock().unwrap().clear();
    s.access_tokens.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.access_tokens.lock().unwrap().clear();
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

async fn fake_talk_wav(State(s): State<Arc<Shared>>) -> Response {
    let pcm = s.talk_pcm.lock().unwrap().clone();
    ([("content-type", "audio/wav")], wav(&pcm, 8000)).into_response()
}

async fn fake_talk_clear(State(s): State<Arc<Shared>>) -> StatusCode {
    clear_talk(&s);
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_found_and_a_wav_reads() {
        let pcm: Vec<i16> = (0..8000)
            .map(|i| (9000.0 * (2.0 * std::f64::consts::PI * 600.0 * f64::from(i) / 8000.0).sin()) as i16)
            .collect();
        let (f, share) = strongest_tone(&pcm, 8000, (1..=35).map(|k| f64::from(k) * 100.0)).unwrap();
        assert_eq!(f, 600.0);
        assert!(share > 0.9, "{share}");
        assert!(strongest_tone(&[0; 100], 8000, [600.0]).is_none(), "silence has none");
        let w = wav(&pcm, 8000);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + 16000);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 8000);
    }

    #[test]
    fn ulaw_matches_the_reference_points() {
        assert_eq!(linear_to_ulaw(0), 0xff);
        assert_eq!(linear_to_ulaw(-1), 0x7f);
        assert_eq!(linear_to_ulaw(32767), 0x80);
        assert_eq!(linear_to_ulaw(-32768), 0x00);
    }

    #[test]
    fn the_test_pattern_is_whole_pictures_with_keyframes() {
        let aus = access_units(TEST_PATTERN);
        assert_eq!(aus.len(), 30, "two seconds at 15 fps");
        assert!(aus[0].1 && aus[15].1 && !aus[1].1);
        // A keyframe carries its parameter sets.
        let kinds: Vec<u8> = crate::peer::nal_units(&aus[0].0).map(|n| n[0] & 0x1f).collect();
        assert!(kinds.contains(&7) && kinds.contains(&8) && kinds.contains(&5), "{kinds:?}");
    }
}
