//! A fake Ivideon (feature `fake`) for tests, the example and QA, shaped
//! from the facts the driver was written from (alexanderznamensky's
//! Ivideon integration and go2rtc's `pkg/ivideon`, MIT; SergGT's
//! 2mozg-oss, Apache-2.0; ivideon-php, GPL-3.0, for facts only; no code
//! copied):
//!
//! - the token endpoint (`POST /auth/oauth/token?client_id=web-client`):
//!   the password grant for one account, the refresh turning the refresh
//!   token over (as [`Options::rotate`] says), `invalid_grant` otherwise;
//!   another client is refused;
//! - `POST /servers?op=FIND` with the bearer token and the owner: a server
//!   "Shop" with "Shop floor" (with sound) and "Back room" (without), and
//!   "Home" with "Porch" (offline);
//! - `GET /cameras/{id}/live_stream?op=GET&access_token=…&format=ws-fmp4`:
//!   a WebSocket address on the fake, used once;
//! - the WebSocket (`/ws/{key}`): `metadata`, one `stream-init` with the
//!   test pattern's init segment (and an AAC tone's track for a camera
//!   with sound), then a `fragment` and a binary fMP4 fragment each second
//!   (ten frames of `camstead_cloudkeys::testing`'s pattern);
//! - `GET /cameras/{id}/live_preview?op=GET&access_token=…`: a JPEG.
//!
//! The account: `owner@example.com`, `Fake-ivideon-pass-1` (made up). No
//! real token, id or address.
//!
//! Controls: `POST /_fake/expire` (access tokens refused), `/_fake/revoke`
//! (refresh tokens refused too), `/_fake/down`, `/_fake/up`,
//! `/_fake/offline/{id}/{0|1}`; `GET /_fake/state`.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::feed::is_keyframe;
use camstead_media::mp4::{AudioSample, AudioTrack, Fmp4Writer, Sample, VideoConfig};
use futures::SinkExt;
use serde::Serialize;
use serde_json::{Value, json};

pub const EMAIL: &str = "owner@example.com";
pub const PASSWORD: &str = "Fake-ivideon-pass-1";
pub const OWNER: &str = "100-fakeowner0001";
pub const SHOP: &str = "100-fakeshop0001";
pub const HOME: &str = "100-fakehome0002";
/// The cameras' full ids.
pub const SHOP_FLOOR: &str = "100-fakeshop0001:0";
pub const BACK_ROOM: &str = "100-fakeshop0001:1";
pub const PORCH: &str = "100-fakehome0002:0";

/// An AAC tone (the media engine's test fixture).
const TONE: &[u8] = include_bytes!("../../camstead-media/tests/fixtures/tone.aac");

pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

#[derive(Debug, Clone)]
pub struct FakeCamera {
    /// Its index on its server (`0`, `1`).
    pub index: String,
    pub name: String,
    pub sound: bool,
    pub online: bool,
}

#[derive(Debug, Clone)]
pub struct FakeServer {
    pub id: String,
    pub name: String,
    pub cameras: Vec<FakeCamera>,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub servers: Vec<FakeServer>,
    /// Each refresh turns the refresh token over.
    pub rotate: bool,
    /// What the tokens say they last.
    pub expires_in: u64,
}

impl Default for Options {
    fn default() -> Self {
        let cam = |index: &str, name: &str, sound: bool, online: bool| FakeCamera {
            index: index.into(),
            name: name.into(),
            sound,
            online,
        };
        Self {
            servers: vec![
                FakeServer {
                    id: SHOP.into(),
                    name: "Shop".into(),
                    cameras: vec![cam("0", "Shop floor", true, true), cam("1", "Back room", false, true)],
                },
                FakeServer {
                    id: HOME.into(),
                    name: "Home".into(),
                    cameras: vec![cam("0", "Porch", false, false)],
                },
            ],
            rotate: true,
            expires_in: 3600,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub logins: u32,
    pub refused_logins: u32,
    /// Sign-ins with another client than the web app's.
    pub wrong_client: u32,
    pub refreshes: u32,
    pub refused_refreshes: u32,
    /// Calls with an access token the fake had stopped taking.
    pub stale_tokens: u32,
    pub lists: u32,
    /// `live_stream` calls, by camera.
    pub streams_asked: HashMap<String, u32>,
    /// `live_stream` calls that carried a valid `access_token`.
    pub token_in_url: u32,
    pub streams_open: u32,
    pub streams_now: u32,
    pub streams_ended: u32,
    pub previews: u32,
    pub frames_sent: u64,
    pub sound_sent: u64,
}

struct Shared {
    opts: Options,
    stats: Mutex<Stats>,
    access: Mutex<HashSet<String>>,
    refresh: Mutex<HashSet<String>>,
    /// Live stream keys handed out: → camera.
    live: Mutex<HashMap<String, String>>,
    offline: Mutex<HashMap<String, bool>>,
    down: AtomicBool,
    counter: Mutex<u64>,
    /// Every token and stream key handed out.
    issued: Mutex<Vec<String>>,
    addr: SocketAddr,
}

impl Shared {
    fn token(&self, prefix: &str) -> String {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        let t = format!("{prefix}-{}-{}", *c, hex::encode(rand_bytes()));
        self.issued.lock().unwrap().push(t.clone());
        t
    }

    fn stat(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.stats.lock().unwrap());
    }

    fn tokens(&self) -> Value {
        let access = self.token("fakeivat");
        let refresh = self.token("fakeivrt");
        self.access.lock().unwrap().insert(access.clone());
        self.refresh.lock().unwrap().insert(refresh.clone());
        json!({
            "access_token": access,
            "refresh_token": refresh,
            "token_type": "bearer",
            "expires_in": self.opts.expires_in,
            "owner_id": OWNER,
            "api_host": self.addr.to_string(),
        })
    }

    fn camera(&self, id: &str) -> Option<(FakeServer, FakeCamera)> {
        let (server, index) = id.split_once(':')?;
        let s = self.opts.servers.iter().find(|s| s.id == server)?;
        let c = s.cameras.iter().find(|c| c.index == index)?;
        Some((s.clone(), c.clone()))
    }

    fn online(&self, id: &str, c: &FakeCamera) -> bool {
        self.offline.lock().unwrap().get(id).map_or(c.online, |off| !off)
    }

    fn bearer_ok(&self, headers: &HeaderMap) -> bool {
        let token = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or_default();
        self.access.lock().unwrap().contains(token)
    }
}

fn rand_bytes() -> [u8; 8] {
    let n = uuid::Uuid::new_v4();
    let b = n.as_bytes();
    let mut out = [0u8; 8];
    out.copy_from_slice(&b[..8]);
    out
}

/// A running fake; stops when dropped.
pub struct FakeIvideon {
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeIvideon {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeIvideon {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0).await
    }

    /// On a given port (0: any).
    pub async fn start_on(opts: Options, port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake Ivideon");
        let addr = listener.local_addr().unwrap();
        let shared = Arc::new(Shared {
            opts,
            stats: Mutex::new(Stats::default()),
            access: Mutex::new(HashSet::new()),
            refresh: Mutex::new(HashSet::new()),
            live: Mutex::new(HashMap::new()),
            offline: Mutex::new(HashMap::new()),
            down: AtomicBool::new(false),
            counter: Mutex::new(0),
            issued: Mutex::new(Vec::new()),
            addr,
        });
        let app = Router::new()
            .route("/auth/oauth/token", post(token))
            .route("/servers", post(servers))
            .route("/cameras/{id}/live_stream", get(live_stream))
            .route("/cameras/{id}/live_preview", get(live_preview))
            .route("/ws/{key}", get(ws))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/offline/{id}/{on}", post(fake_offline))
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

    /// The driver's options pointed at this fake.
    pub fn driver_options(&self) -> crate::driver::Options {
        crate::driver::Options::at(&self.url())
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().unwrap().clone()
    }

    /// Access tokens refused from now on (refreshes still work).
    pub fn expire(&self) {
        self.shared.access.lock().unwrap().clear();
    }

    /// Every token refused: the owner signs in again.
    pub fn revoke(&self) {
        self.shared.access.lock().unwrap().clear();
        self.shared.refresh.lock().unwrap().clear();
    }

    pub fn set_down(&self, down: bool) {
        self.shared.down.store(down, Ordering::SeqCst);
    }

    pub fn set_offline(&self, id: &str, off: bool) {
        self.shared.offline.lock().unwrap().insert(id.to_string(), off);
    }

    /// Every token and stream key the fake handed out, revoked ones too
    /// (to look for them where they mustn't be).
    pub fn secrets(&self) -> Vec<String> {
        self.shared.issued.lock().unwrap().clone()
    }
}

fn down(s: &Shared) -> Option<Response> {
    s.down
        .load(Ordering::SeqCst)
        .then(|| (StatusCode::SERVICE_UNAVAILABLE, "down").into_response())
}

fn invalid_grant() -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": "invalid_grant", "error_description": "Invalid credentials" })),
    )
        .into_response()
}

async fn token(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>, Form(f): Form<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if q.get("client_id").map(String::as_str) != Some(crate::auth::CLIENT_ID) {
        s.stat(|st| st.wrong_client += 1);
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid_client" }))).into_response();
    }
    match f.get("grant_type").map(String::as_str) {
        Some("password") => {
            let ok = f.get("username").is_some_and(|u| u.eq_ignore_ascii_case(EMAIL))
                && f.get("password").map(String::as_str) == Some(PASSWORD)
                && f.contains_key("device_instance_id");
            if !ok {
                s.stat(|st| st.refused_logins += 1);
                return invalid_grant();
            }
            s.stat(|st| st.logins += 1);
            Json(s.tokens()).into_response()
        }
        Some("refresh_token") => {
            let rt = f.get("refresh_token").cloned().unwrap_or_default();
            let known = s.refresh.lock().unwrap().contains(&rt);
            if !known {
                s.stat(|st| st.refused_refreshes += 1);
                return invalid_grant();
            }
            s.stat(|st| st.refreshes += 1);
            if s.opts.rotate {
                s.refresh.lock().unwrap().remove(&rt);
                Json(s.tokens()).into_response()
            } else {
                let mut v = s.tokens();
                v["refresh_token"] = json!(rt);
                Json(v).into_response()
            }
        }
        _ => (StatusCode::BAD_REQUEST, Json(json!({ "error": "unsupported_grant_type" }))).into_response(),
    }
}

async fn servers(
    State(s): State<Arc<Shared>>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !s.bearer_ok(&headers) {
        s.stat(|st| st.stale_tokens += 1);
        return (StatusCode::UNAUTHORIZED, Json(json!({ "success": false, "code": "unauthorized" }))).into_response();
    }
    if q.get("op").map(String::as_str) != Some("FIND") || body["user"] != OWNER {
        return (StatusCode::BAD_REQUEST, Json(json!({ "success": false, "message": "bad request" }))).into_response();
    }
    s.stat(|st| st.lists += 1);
    let items: Vec<Value> = s
        .opts
        .servers
        .iter()
        .map(|srv| {
            let cameras: Vec<Value> = srv
                .cameras
                .iter()
                .map(|c| {
                    let id = format!("{}:{}", srv.id, c.index);
                    json!({
                        "id": c.index,
                        "name": c.name,
                        "online": s.online(&id, c),
                        "sound_enabled": c.sound,
                        "width": 320,
                        "height": 180,
                    })
                })
                .collect();
            json!({ "id": srv.id, "name": srv.name, "online": true, "cameras": cameras })
        })
        .collect();
    Json(json!({ "success": true, "result": { "items": items } })).into_response()
}

fn token_of(s: &Shared, q: &HashMap<String, String>) -> bool {
    q.get("access_token").is_some_and(|t| s.access.lock().unwrap().contains(t))
}

async fn live_stream(State(s): State<Arc<Shared>>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    s.stat(|st| *st.streams_asked.entry(id.clone()).or_default() += 1);
    if !token_of(&s, &q) {
        s.stat(|st| st.stale_tokens += 1);
        return (StatusCode::UNAUTHORIZED, Json(json!({ "success": false, "code": "unauthorized" }))).into_response();
    }
    s.stat(|st| st.token_in_url += 1);
    let Some((_, cam)) = s.camera(&id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "success": false, "message": "no such camera" })),
        )
            .into_response();
    };
    if !s.online(&id, &cam) {
        return Json(json!({ "success": false, "message": "Camera is offline" })).into_response();
    }
    if q.get("format").map(String::as_str) != Some("ws-fmp4") {
        return Json(json!({ "success": false, "message": "format" })).into_response();
    }
    let key = format!("fakeivws{}", hex::encode(rand_bytes()));
    s.issued.lock().unwrap().push(key.clone());
    s.live.lock().unwrap().insert(key.clone(), id);
    Json(json!({ "success": true, "result": { "url": format!("ws://{}/ws/{key}", s.addr) } })).into_response()
}

async fn live_preview(State(s): State<Arc<Shared>>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if !token_of(&s, &q) {
        s.stat(|st| st.stale_tokens += 1);
        return (StatusCode::UNAUTHORIZED, Json(json!({ "success": false }))).into_response();
    }
    if s.camera(&id).is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.previews += 1);
    ([("content-type", "image/jpeg")], JPEG).into_response()
}

async fn ws(State(s): State<Arc<Shared>>, Path(key): Path<String>, up: WebSocketUpgrade) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    let Some(id) = s.live.lock().unwrap().remove(&key) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let sound = s.camera(&id).is_some_and(|(_, c)| c.sound);
    up.on_upgrade(move |socket| stream(s, sound, socket))
}

/// The tone's raw AAC frames (ADTS headers off), its rate and its
/// AudioSpecificConfig.
fn aac_frames() -> (Vec<Vec<u8>>, u32, Vec<u8>) {
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let mut out = Vec::new();
    let mut rest = TONE;
    let mut rate = 16000;
    let mut config = vec![0x14, 0x08];
    while rest.len() >= 7 {
        let len = (usize::from(rest[3] & 3) << 11) | (usize::from(rest[4]) << 3) | usize::from(rest[5] >> 5);
        if len < 7 || len > rest.len() {
            break;
        }
        let header = if rest[1] & 1 == 0 { 9 } else { 7 };
        let index = (rest[2] >> 2) & 0x0f;
        rate = RATES[usize::from(index).min(12)];
        config = vec![(2 << 3) | (index >> 1), ((index & 1) << 7) | (1 << 3)];
        out.push(rest[header..len].to_vec());
        rest = &rest[len..];
    }
    (out, rate, config)
}

/// The live stream: an init, then a fragment a second.
async fn stream(s: Arc<Shared>, sound: bool, mut socket: WebSocket) {
    s.stat(|st| {
        st.streams_open += 1;
        st.streams_now += 1;
    });
    let aus = camstead_cloudkeys::testing::pattern(VideoCodec::H264);
    let cfg = VideoConfig::from_keyframe(camstead_media::VideoCodec::H264, &aus[0]).expect("the pattern's keyframe");
    let aac = sound.then(aac_frames);
    let track = aac.as_ref().map(|(_, rate, config)| AudioTrack {
        codec: camstead_media::audio::AudioCodec::Aac,
        asc: config.clone(),
        sample_rate: *rate,
        channels: 1,
    });
    let mut writer = Fmp4Writer::with_audio(track);
    let init = writer.init_segment(&cfg, 320, 180);
    let codecs = if sound { "avc1.640016,mp4a.40.2" } else { "avc1.640016" };
    let hello = [
        json!({ "type": "metadata", "data": { "server_time": 0 } }),
        json!({
            "type": "stream-init",
            "codec_string": codecs,
            "data": base64::engine::general_purpose::STANDARD.encode(&init),
        }),
    ];
    let mut ok = true;
    for m in hello {
        if socket.send(WsMessage::Text(m.to_string().into())).await.is_err() {
            ok = false;
            break;
        }
    }
    let per = camstead_cloudkeys::testing::FPS as usize;
    let mut at = 0usize;
    let mut aac_next = 0usize;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        if !ok {
            break;
        }
        tokio::select! {
            m = socket.recv() => match m {
                Some(Ok(WsMessage::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
            _ = tick.tick() => {
                let samples: Vec<Sample> = (0..per)
                    .map(|i| {
                        let a = &aus[(at + i) % aus.len()];
                        Sample { annexb: a.to_vec(), keyframe: is_keyframe(VideoCodec::H264, a), duration: 9000 }
                    })
                    .collect();
                at += per;
                let video_end = writer.decode_time() + 9000 * samples.len() as u64;
                let mut audio = Vec::new();
                if let Some((frames, rate, _)) = &aac {
                    let target = video_end * u64::from(*rate) / 90_000;
                    let mut t = writer.audio_time();
                    while t + 1024 <= target {
                        let f = &frames[aac_next % frames.len()];
                        aac_next += 1;
                        audio.push(AudioSample { data: Arc::from(f.as_slice()), duration: 1024 });
                        t += 1024;
                    }
                }
                let n_audio = audio.len() as u64;
                let fragment = writer.fragment_av(&samples, &audio);
                let sent = socket.send(WsMessage::Text(json!({ "type": "fragment" }).to_string().into())).await.is_ok()
                    && socket.send(WsMessage::Binary(Bytes::from(fragment))).await.is_ok();
                if !sent {
                    break;
                }
                s.stat(|st| {
                    st.frames_sent += per as u64;
                    st.sound_sent += n_audio;
                });
            }
        }
    }
    let _ = socket.close().await;
    s.stat(|st| {
        st.streams_now = st.streams_now.saturating_sub(1);
        st.streams_ended += 1;
    });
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

async fn fake_offline(State(s): State<Arc<Shared>>, Path((id, on)): Path<(String, String)>) -> StatusCode {
    s.offline.lock().unwrap().insert(id, on == "1");
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Json<Stats> {
    Json(s.stats.lock().unwrap().clone())
}
