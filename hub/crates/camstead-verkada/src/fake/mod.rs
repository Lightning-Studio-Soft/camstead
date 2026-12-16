//! A fake Verkada API (feature `fake`) for tests, the example and QA,
//! shaped from Verkada's API reference, at one address:
//!
//! - `POST /token` with the organization's API key (`x-api-key`) → an API
//!   token for `x-verkada-auth`, which every read checks (`401` "Token
//!   expired" once it lapses);
//! - `GET /cameras/v1/devices`, a few cameras a page (`page_token` →
//!   `next_page_token`), so paging is exercised;
//! - `GET /cameras/v1/footage/token` with the key → the streaming token
//!   (`jwt`, `expiration`, `expiresAt`, `permission`, `accessibleCameras`);
//!   more than [`MAX_JWTS`] alive at once is refused with `429`, as Verkada
//!   does, so a hub that doesn't reuse its token shows;
//! - `GET /stream/cameras/v1/footage/stream/stream.m3u8`: a live media
//!   playlist of 2 s fMP4 segments (`#EXT-X-MAP` init, `.m4s`) whose links
//!   carry `file=` but leave out the organization, camera and token, as
//!   Verkada's examples rewrite; ffmpeg's testsrc2 (`camstead_cloudkeys`'s
//!   pattern, H.264 for `codec=h264`, H.265 for `hevc`) and a 1 kHz AAC-LC
//!   tone (`camstead-media`'s `tone.aac`) for cameras with sound; AES-128
//!   when asked (`/_fake/encrypt/1`); a token that doesn't work answers
//!   `500` "Failed authentication step", as Verkada documents;
//! - `GET /cameras/v1/footage/thumbnails/latest` (a tiny JPEG; `hi-res`
//!   only for cameras with time lapse);
//! - `GET /v2/events` with `product_types`, `event_types`, `start_time`,
//!   `limit` and `cursor`.
//!
//! The organization (made up): id [`ORG_ID`], key [`API_KEY`]; "Lobby"
//! (CD52, HQ, with sound and time lapse), "Loading Dock" (CB52-E, HQ) and
//! "Front Desk" (CD42, Annex). The fake takes no write: any other method
//! than GET (and `POST /token`) is counted (`writes`) and refused. Every
//! value is made up.
//!
//! Controls: `POST /_fake/motion/{camera}?objects=person&type=motion`,
//! `/_fake/expire` (API tokens lapse), `/_fake/expire_jwt` (streaming
//! tokens lapse), `/_fake/revoke` (the key stops working; tokens too),
//! `/_fake/new_key` (answers a new key that works), `/_fake/down`,
//! `/_fake/up`, `/_fake/slow/{n}` (the next n requests answer `429`),
//! `/_fake/offline/{camera}/{0|1}`, `/_fake/hevc_only/{0|1}`,
//! `/_fake/encrypt/{0|1}`, `/_fake/streaming/{0|1}` (the key's live
//! permission); `GET /_fake/state`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aes::Aes128;
use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use bytes::Bytes;
use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::feed::is_keyframe;
use camstead_cloudkeys::hls::Window;
use camstead_media::mp4::{AudioSample, AudioTrack, Fmp4Writer, Sample, VideoConfig};
use serde::Serialize;
use serde_json::{Value, json};

pub const ORG_ID: &str = "1f2e3d4c-0000-4000-8000-00000000fa4e";
pub const API_KEY: &str = "vkd-fake-api-key-1-0123456789abcdef";
/// Streaming tokens alive at once before Verkada refuses another.
pub const MAX_JWTS: usize = 4;
/// Each segment's length: the pattern's 20 pictures.
pub const SEGMENT_SECS: u64 = 2;

const TONE: &[u8] = include_bytes!("../../../camstead-media/tests/fixtures/tone.aac");

/// One camera of the organization.
#[derive(Debug, Clone)]
pub struct FakeCamera {
    pub id: String,
    pub name: String,
    pub model: String,
    pub site: String,
    pub serial: String,
    pub date_added: i64,
    /// Its stream carries sound.
    pub audio: bool,
    /// Verkada makes hi-res thumbnails of it.
    pub timelapse: bool,
}

impl FakeCamera {
    pub fn new(id: &str, name: &str, model: &str, site: &str, date_added: i64, audio: bool, timelapse: bool) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            model: model.into(),
            site: site.into(),
            serial: format!("FAKE-{}", id[..4].to_ascii_uppercase()),
            date_added,
            audio,
            timelapse,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub org: String,
    pub key: String,
    pub cameras: Vec<FakeCamera>,
    /// Cameras a page at most, whatever the hub asks.
    pub page: usize,
    /// Segments in the live playlist.
    pub window: usize,
    /// Streaming tokens' lifetime, seconds.
    pub jwt_life: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            org: ORG_ID.into(),
            key: API_KEY.into(),
            cameras: vec![
                FakeCamera::new(
                    "7c1e0a52-0000-4000-8000-00000000dd01",
                    "Lobby",
                    "CD52",
                    "HQ",
                    1_760_000_000,
                    true,
                    true,
                ),
                FakeCamera::new(
                    "3a9b2f10-0000-4000-8000-00000000dd02",
                    "Loading Dock",
                    "CB52-E",
                    "HQ",
                    1_760_000_100,
                    false,
                    false,
                ),
                FakeCamera::new(
                    "e4d27c88-0000-4000-8000-00000000dd03",
                    "Front Desk",
                    "CD42",
                    "Annex",
                    1_760_000_200,
                    true,
                    false,
                ),
            ],
            page: 2,
            window: 5,
            jwt_life: 1800,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub token_requests: u32,
    pub refused_keys: u32,
    /// Reads with an API token that doesn't work (any more).
    pub stale_tokens: u32,
    pub api_calls: u32,
    pub device_pages: u32,
    pub jwt_requests: u32,
    pub jwts_refused: u32,
    pub playlists: u32,
    pub inits: u32,
    pub segments: u32,
    pub keys_served: u32,
    /// Stream requests with a streaming token that doesn't work.
    pub stale_jwts: u32,
    pub thumbnails: u32,
    pub event_reads: u32,
    pub rate_limited: u32,
    /// Writes of any kind: never.
    pub writes: u32,
    /// Each stream (`camera/resolution/codec`) and its requests.
    pub streams: BTreeMap<String, u32>,
    /// Streams fetched from within the last 5 s.
    pub active: Vec<String>,
    /// Requests that carried the organization's key or a token in a way
    /// Verkada doesn't take (the key on a read, a token in a header of a
    /// stream request): never.
    pub misplaced: u32,
}

/// A stream's segments, made as the live edge moves.
struct Gen {
    writer: Fmp4Writer,
    init: Bytes,
    aus: Vec<Bytes>,
    codec: VideoCodec,
    aac: Option<(Vec<Vec<u8>>, u32)>,
    aac_next: usize,
    next: Option<u64>,
    segs: BTreeMap<u64, Bytes>,
}

impl Gen {
    fn new(codec: VideoCodec, audio: bool) -> Self {
        let aus = camstead_cloudkeys::testing::pattern(codec);
        let media_codec = match codec {
            VideoCodec::H264 => camstead_media::VideoCodec::H264,
            VideoCodec::H265 => camstead_media::VideoCodec::H265,
        };
        let cfg = VideoConfig::from_keyframe(media_codec, &aus[0]).expect("the pattern's keyframe");
        let aac = audio.then(adts_frames);
        let track = aac.as_ref().map(|(_, rate, config)| AudioTrack {
            codec: camstead_media::audio::AudioCodec::Aac,
            asc: config.clone(),
            sample_rate: *rate,
            channels: 1,
        });
        let mut writer = Fmp4Writer::with_audio(track);
        let init = Bytes::from(writer.init_segment(&cfg, 320, 180));
        Self {
            writer,
            init,
            aus,
            codec,
            aac: aac.map(|(f, r, _)| (f, r)),
            aac_next: 0,
            next: None,
            segs: BTreeMap::new(),
        }
    }

    /// The segments up to `live` (not included), the last `keep` kept.
    fn upto(&mut self, live: u64, keep: usize) {
        let keep = keep as u64 + 2;
        let from = self.next.unwrap_or(live.saturating_sub(keep)).max(live.saturating_sub(keep));
        for seq in from..live {
            let seg = self.segment();
            self.segs.insert(seq, seg);
        }
        self.next = Some(live.max(self.next.unwrap_or(0)));
        while self.segs.len() as u64 > keep {
            let first = *self.segs.keys().next().expect("one");
            self.segs.remove(&first);
        }
    }

    fn segment(&mut self) -> Bytes {
        let samples: Vec<Sample> = self
            .aus
            .iter()
            .map(|a| Sample {
                annexb: a.to_vec(),
                keyframe: is_keyframe(self.codec, a),
                duration: 9000,
            })
            .collect();
        let video_end = self.writer.decode_time() + 9000 * samples.len() as u64;
        let mut sound = Vec::new();
        if let Some((frames, rate)) = &self.aac {
            let target = video_end * u64::from(*rate) / 90_000;
            let mut at = self.writer.audio_time();
            while at + 1024 <= target {
                let f = &frames[self.aac_next % frames.len()];
                self.aac_next += 1;
                sound.push(AudioSample {
                    data: Arc::from(f.as_slice()),
                    duration: 1024,
                });
                at += 1024;
            }
        }
        Bytes::from(self.writer.fragment_av(&samples, &sound))
    }
}

/// The tone's raw AAC frames (ADTS headers off), its rate and its
/// AudioSpecificConfig.
fn adts_frames() -> (Vec<Vec<u8>>, u32, Vec<u8>) {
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

struct Shared {
    opts: Options,
    stats: Mutex<Stats>,
    keys: Mutex<HashSet<String>>,
    tokens: Mutex<HashSet<String>>,
    /// Streaming tokens and when each lapses.
    jwts: Mutex<HashMap<String, Instant>>,
    down: AtomicBool,
    slow: AtomicU32,
    streaming: AtomicBool,
    hevc_only: AtomicBool,
    encrypt: AtomicBool,
    offline: Mutex<HashSet<String>>,
    events: Mutex<Vec<Value>>,
    counter: AtomicU64,
    start: Instant,
    gens: Mutex<HashMap<String, Gen>>,
    last_fetch: Mutex<HashMap<String, Instant>>,
    aes_key: [u8; 16],
    aes_iv: [u8; 16],
}

impl Shared {
    fn stat(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.stats.lock().unwrap());
    }

    fn token(&self, prefix: &str) -> String {
        format!(
            "{prefix}{}{}",
            self.counter.fetch_add(1, Ordering::SeqCst),
            hex::encode(rand::random::<[u8; 12]>())
        )
    }

    fn camera(&self, id: &str) -> Option<&FakeCamera> {
        self.opts.cameras.iter().find(|c| c.id == id)
    }

    /// The live edge: the next segment's sequence number.
    fn live(&self) -> u64 {
        self.start.elapsed().as_secs() / SEGMENT_SECS + self.opts.window as u64
    }

    /// Down, or over the rate limit: the answer instead.
    fn refuse(&self) -> Option<Response> {
        if self.down.load(Ordering::SeqCst) {
            return Some(json_reply(
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"message": "Service Unavailable"}),
            ));
        }
        if self
            .slow
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            self.stat(|s| s.rate_limited += 1);
            return Some(json_reply(
                StatusCode::TOO_MANY_REQUESTS,
                json!({"message": "You have exceeded the API rate limit"}),
            ));
        }
        None
    }

    /// A read's API token checked: the refusal, if any.
    fn authed(&self, headers: &HeaderMap) -> Option<Response> {
        if let Some(r) = self.refuse() {
            return Some(r);
        }
        self.stat(|s| s.api_calls += 1);
        if headers.contains_key("x-api-key") {
            self.stat(|s| s.misplaced += 1);
        }
        let token = headers.get("x-verkada-auth").and_then(|v| v.to_str().ok()).unwrap_or_default();
        if token.is_empty() {
            return Some(json_reply(StatusCode::UNAUTHORIZED, json!({"message": "API token is required"})));
        }
        if !self.tokens.lock().unwrap().contains(token) {
            self.stat(|s| s.stale_tokens += 1);
            return Some(json_reply(
                StatusCode::UNAUTHORIZED,
                json!({"id": "0e2d", "message": "Token expired", "data": null}),
            ));
        }
        None
    }

    fn key_ok(&self, headers: &HeaderMap) -> bool {
        let key = headers.get("x-api-key").and_then(|v| v.to_str().ok()).unwrap_or_default();
        !key.is_empty() && self.keys.lock().unwrap().contains(key)
    }

    fn jwt_ok(&self, jwt: &str) -> bool {
        let now = Instant::now();
        let mut j = self.jwts.lock().unwrap();
        j.retain(|_, until| *until > now);
        j.contains_key(jwt)
    }

    fn encrypt(&self, plain: &[u8]) -> Vec<u8> {
        cbc::Encryptor::<Aes128>::new(&self.aes_key.into(), &self.aes_iv.into()).encrypt_padded_vec::<Pkcs7>(plain)
    }

    fn with_stream<R>(&self, stream: &str, codec: VideoCodec, audio: bool, f: impl FnOnce(&mut Gen) -> R) -> R {
        let mut gens = self.gens.lock().unwrap();
        let g = gens.entry(stream.to_string()).or_insert_with(|| Gen::new(codec, audio));
        g.upto(self.live(), self.opts.window);
        f(g)
    }
}

/// A running fake Verkada API; stops when dropped.
pub struct FakeVerkada {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeVerkada {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeVerkada {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0).await
    }

    pub async fn start_on(opts: Options, port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake Verkada");
        let addr = listener.local_addr().unwrap();
        let shared = Arc::new(Shared {
            keys: Mutex::new(HashSet::from([opts.key.clone()])),
            opts,
            stats: Mutex::new(Stats::default()),
            tokens: Mutex::new(HashSet::new()),
            jwts: Mutex::new(HashMap::new()),
            down: AtomicBool::new(false),
            slow: AtomicU32::new(0),
            streaming: AtomicBool::new(true),
            hevc_only: AtomicBool::new(false),
            encrypt: AtomicBool::new(false),
            offline: Mutex::new(HashSet::new()),
            events: Mutex::new(Vec::new()),
            counter: AtomicU64::new(1),
            start: Instant::now(),
            gens: Mutex::new(HashMap::new()),
            last_fetch: Mutex::new(HashMap::new()),
            aes_key: rand::random(),
            aes_iv: rand::random(),
        });
        let app = Router::new()
            .route("/token", post(token))
            .route("/cameras/v1/devices", get(devices))
            .route("/cameras/v1/footage/token", get(footage_token))
            .route("/stream/cameras/v1/footage/stream/stream.m3u8", get(stream))
            .route("/cameras/v1/footage/thumbnails/latest", get(thumbnail))
            .route("/v2/events", get(events))
            .route("/_fake/motion/{camera}", post(fake_motion))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/expire_jwt", post(fake_expire_jwt))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/new_key", post(fake_new_key))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/slow/{n}", post(fake_slow))
            .route("/_fake/offline/{camera}/{on}", post(fake_offline))
            .route("/_fake/hevc_only/{on}", post(fake_hevc_only))
            .route("/_fake/encrypt/{on}", post(fake_encrypt))
            .route("/_fake/streaming/{on}", post(fake_streaming))
            .route("/_fake/state", get(fake_state))
            .fallback(fallback)
            .with_state(Arc::clone(&shared));
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, shared, task }
    }

    /// `http://127.0.0.1:<port>/`, for `Cloud::At`.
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
        stats(&self.shared)
    }

    /// Keys, tokens and streaming tokens issued: what the hub never logs.
    pub fn secrets(&self) -> Vec<String> {
        let s = &self.shared;
        let mut v: Vec<String> = s.keys.lock().unwrap().iter().cloned().collect();
        v.push(s.opts.key.clone());
        v.extend(s.tokens.lock().unwrap().iter().cloned());
        v.extend(s.jwts.lock().unwrap().keys().cloned());
        v
    }

    pub fn motion(&self, camera: &str, objects: &[&str]) {
        push_event(&self.shared, camera, "motion", objects);
    }

    pub fn expire(&self) {
        self.shared.tokens.lock().unwrap().clear();
    }

    pub fn expire_jwt(&self) {
        self.shared.jwts.lock().unwrap().clear();
    }

    pub fn revoke(&self) {
        let s = &self.shared;
        s.keys.lock().unwrap().clear();
        s.tokens.lock().unwrap().clear();
        s.jwts.lock().unwrap().clear();
    }

    /// A new key that works.
    pub fn new_key(&self) -> String {
        let k = format!("vkd-fake-api-key-{}", hex::encode(rand::random::<[u8; 10]>()));
        self.shared.keys.lock().unwrap().insert(k.clone());
        k
    }

    pub fn set_down(&self, down: bool) {
        self.shared.down.store(down, Ordering::SeqCst);
    }

    pub fn slow(&self, n: u32) {
        self.shared.slow.store(n, Ordering::SeqCst);
    }

    pub fn set_hevc_only(&self, on: bool) {
        self.shared.hevc_only.store(on, Ordering::SeqCst);
    }

    pub fn set_encrypt(&self, on: bool) {
        self.shared.encrypt.store(on, Ordering::SeqCst);
    }

    pub fn set_streaming(&self, on: bool) {
        self.shared.streaming.store(on, Ordering::SeqCst);
    }

    pub fn set_offline(&self, camera: &str, on: bool) {
        let mut o = self.shared.offline.lock().unwrap();
        if on {
            o.insert(camera.to_string());
        } else {
            o.remove(camera);
        }
    }
}

fn stats(s: &Shared) -> Stats {
    let mut st = s.stats.lock().unwrap().clone();
    let now = Instant::now();
    st.active = s
        .last_fetch
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, at)| now.duration_since(**at) < Duration::from_secs(5))
        .map(|(k, _)| k.clone())
        .collect();
    st.active.sort();
    st
}

fn json_reply(status: StatusCode, v: Value) -> Response {
    (status, axum::Json(v)).into_response()
}

fn push_event(s: &Shared, camera: &str, kind: &str, objects: &[&str]) {
    let id = format!("ev-{}", s.counter.fetch_add(1, Ordering::SeqCst));
    let e = json!({
        "event_id": id,
        "device_id": camera,
        "device_type": "camera",
        "event_type": kind,
        "timestamp": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "event_info": {"detected_objects": objects},
    });
    s.events.lock().unwrap().push(e);
}

async fn token(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    s.stat(|st| st.token_requests += 1);
    if let Some(r) = s.refuse() {
        return r;
    }
    if !s.key_ok(&headers) {
        s.stat(|st| st.refused_keys += 1);
        return json_reply(StatusCode::UNAUTHORIZED, json!({"message": "Missing or Invalid API Key"}));
    }
    let t = s.token("vktok-");
    s.tokens.lock().unwrap().insert(t.clone());
    json_reply(StatusCode::OK, json!({ "token": t }))
}

async fn devices(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = s.authed(&headers) {
        return r;
    }
    s.stat(|st| st.device_pages += 1);
    let asked: usize = q.get("page_size").and_then(|p| p.parse().ok()).unwrap_or(100);
    let size = asked.clamp(1, 200).min(s.opts.page);
    let from: usize = q.get("page_token").and_then(|p| p.parse().ok()).unwrap_or(0);
    let offline = s.offline.lock().unwrap().clone();
    let cams: Vec<Value> = s
        .opts
        .cameras
        .iter()
        .skip(from)
        .take(size)
        .map(|c| {
            json!({
                "camera_id": c.id, "name": c.name, "model": c.model, "serial": c.serial,
                "site": c.site, "site_id": format!("site-{}", c.site.to_lowercase()),
                "status": if offline.contains(&c.id) { "Offline" } else { "Live" },
                "firmware": "Up to date", "date_added": c.date_added, "timezone": "America/New_York",
                "local_ip": "10.0.0.10", "mac": "00:00:5e:00:53:01", "location": "",
                "people_history_enabled": true, "vehicle_history_enabled": false,
            })
        })
        .collect();
    let next = (from + size < s.opts.cameras.len()).then(|| (from + size).to_string());
    json_reply(StatusCode::OK, json!({ "cameras": cams, "next_page_token": next }))
}

async fn footage_token(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    s.stat(|st| st.jwt_requests += 1);
    if let Some(r) = s.refuse() {
        return r;
    }
    if headers.contains_key("x-verkada-auth") {
        s.stat(|st| st.misplaced += 1);
    }
    if !s.key_ok(&headers) {
        s.stat(|st| st.refused_keys += 1);
        return json_reply(StatusCode::UNAUTHORIZED, json!({"message": "Missing or Invalid API Key"}));
    }
    if !s.streaming.load(Ordering::SeqCst) {
        return json_reply(
            StatusCode::FORBIDDEN,
            json!({"message": "API key does not have required permissions"}),
        );
    }
    let now = Instant::now();
    let mut jwts = s.jwts.lock().unwrap();
    jwts.retain(|_, until| *until > now);
    if jwts.len() >= MAX_JWTS {
        drop(jwts);
        s.stat(|st| st.jwts_refused += 1);
        return json_reply(
            StatusCode::TOO_MANY_REQUESTS,
            json!({"message": "Number of active (unexpired) tokens exceeds the limit"}),
        );
    }
    let jwt = format!("eyJfake.{}", s.token("vkjwt-"));
    jwts.insert(jwt.clone(), now + Duration::from_secs(s.opts.jwt_life));
    drop(jwts);
    let at = chrono::Utc::now().timestamp() + s.opts.jwt_life as i64;
    let ids: Vec<&str> = s.opts.cameras.iter().map(|c| c.id.as_str()).collect();
    json_reply(
        StatusCode::OK,
        json!({
            "jwt": jwt, "expiration": s.opts.jwt_life, "expiresAt": at,
            "permission": ["live"], "accessibleCameras": ids, "accessibleSites": [],
        }),
    )
}

/// Every request of a stream: the playlist, its init, segments and key.
async fn stream(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = s.refuse() {
        return r;
    }
    if headers.contains_key("x-api-key") || headers.contains_key("x-verkada-auth") {
        s.stat(|st| st.misplaced += 1);
    }
    let arg = |k: &str| q.get(k).map(String::as_str).unwrap_or_default();
    if arg("org_id") != s.opts.org || !s.jwt_ok(arg("jwt")) {
        s.stat(|st| st.stale_jwts += 1);
        return json_reply(StatusCode::INTERNAL_SERVER_ERROR, json!({"message": "Failed authentication step"}));
    }
    let Some(cam) = s.camera(arg("camera_id")).cloned() else {
        return json_reply(StatusCode::NOT_FOUND, json!({"message": "Camera not found"}));
    };
    if s.offline.lock().unwrap().contains(&cam.id) {
        return json_reply(StatusCode::INTERNAL_SERVER_ERROR, json!({"message": "Camera is offline"}));
    }
    // A key, an init or a segment: their links name the stream.
    if !arg("key_name").is_empty() {
        s.stat(|st| st.keys_served += 1);
        return ([("content-type", "application/octet-stream")], s.aes_key.to_vec()).into_response();
    }
    let file = arg("file");
    if !file.is_empty() {
        let parts: Vec<&str> = file.trim_end_matches(".m4s").trim_end_matches(".mp4").split('-').collect();
        let (kind, res, codec_name) = match parts.as_slice() {
            [kind, res, codec, ..] => (*kind, *res, *codec),
            _ => return json_reply(StatusCode::NOT_FOUND, json!({"message": "no such file"})),
        };
        let codec = if codec_name == "hevc" { VideoCodec::H265 } else { VideoCodec::H264 };
        let name = format!("{}/{res}/{codec_name}", cam.id);
        s.last_fetch.lock().unwrap().insert(name.clone(), Instant::now());
        s.stat(|st| *st.streams.entry(name.clone()).or_default() += 1);
        let encrypted = s.encrypt.load(Ordering::SeqCst);
        let body = if kind == "init" {
            s.stat(|st| st.inits += 1);
            s.with_stream(&name, codec, cam.audio, |g| g.init.clone())
        } else {
            let Some(seq) = parts.get(3).and_then(|n| n.parse::<u64>().ok()) else {
                return json_reply(StatusCode::NOT_FOUND, json!({"message": "no such segment"}));
            };
            match s.with_stream(&name, codec, cam.audio, |g| g.segs.get(&seq).cloned()) {
                Some(b) => {
                    s.stat(|st| st.segments += 1);
                    b
                }
                None => {
                    return json_reply(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        json!({"message": "Error Fetching Live Video m4s File"}),
                    );
                }
            }
        };
        let body = if encrypted { Bytes::from(s.encrypt(&body)) } else { body };
        return ([("content-type", "video/mp4")], body).into_response();
    }
    // The playlist.
    let res = if arg("resolution") == "high_res" { "high" } else { "low" };
    let codec_name = if arg("codec") == "h264" { "h264" } else { "hevc" };
    if codec_name == "h264" && s.hevc_only.load(Ordering::SeqCst) {
        return json_reply(StatusCode::NOT_FOUND, json!({"message": "Not Found"}));
    }
    if arg("start_time") != "0" || arg("end_time") != "0" || arg("type") != "stream" {
        return json_reply(StatusCode::BAD_REQUEST, json!({"message": "the fake serves live video only"}));
    }
    s.stat(|st| st.playlists += 1);
    let codec = if codec_name == "hevc" { VideoCodec::H265 } else { VideoCodec::H264 };
    let name = format!("{}/{res}/{codec_name}", cam.id);
    s.last_fetch.lock().unwrap().insert(name.clone(), Instant::now());
    s.stat(|st| *st.streams.entry(name.clone()).or_default() += 1);
    let seqs: Vec<u64> = s.with_stream(&name, codec, cam.audio, |g| g.segs.keys().copied().collect());
    let shown = seqs.iter().rev().take(s.opts.window).rev().copied();
    let w = Window {
        first: 0,
        segments: shown.map(|seq| (seq, SEGMENT_SECS as f64)).collect(),
    };
    let mut head = String::new();
    if s.encrypt.load(Ordering::SeqCst) {
        head.push_str(&format!(
            "#EXT-X-KEY:METHOD=AES-128,URI=\"stream.m3u8?type=stream&key_name=k1\",IV=0x{}\n",
            hex::encode(s.aes_iv)
        ));
    }
    head.push_str(&format!(
        "#EXT-X-MAP:URI=\"stream.m3u8?type=stream&file=init-{res}-{codec_name}.mp4\"\n"
    ));
    let body = w.playlist(SEGMENT_SECS as u32, &head, |seq| {
        format!("stream.m3u8?type=stream&file=seg-{res}-{codec_name}-{seq}.m4s")
    });
    ([("content-type", "application/vnd.apple.mpegurl")], body).into_response()
}

async fn thumbnail(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = s.authed(&headers) {
        return r;
    }
    let Some(cam) = q.get("camera_id").and_then(|c| s.camera(c)).cloned() else {
        return json_reply(StatusCode::NOT_FOUND, json!({"message": "Camera not found"}));
    };
    if q.get("resolution").map(String::as_str) == Some("hi-res") && !cam.timelapse {
        return json_reply(
            StatusCode::BAD_REQUEST,
            json!({"message": "hi-res thumbnails need the camera's time lapse"}),
        );
    }
    s.stat(|st| st.thumbnails += 1);
    ([("content-type", "image/jpeg")], test_jpeg()).into_response()
}

async fn events(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if let Some(r) = s.authed(&headers) {
        return r;
    }
    s.stat(|st| st.event_reads += 1);
    if q.get("product_types").map(String::as_str) != Some("camera") {
        return json_reply(StatusCode::BAD_REQUEST, json!({"error": "bad_request", "message": "product_types"}));
    }
    let since = q
        .get("start_time")
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map(|t| t.to_utc());
    let types: Vec<String> = q
        .get("event_types")
        .map(|t| t.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let limit: usize = q.get("limit").and_then(|l| l.parse().ok()).unwrap_or(100).clamp(1, 200);
    let from: usize = q.get("cursor").and_then(|c| c.parse().ok()).unwrap_or(0);
    let all: Vec<Value> = s
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| {
            let at = e["timestamp"]
                .as_str()
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                .map(|t| t.to_utc());
            since.is_none_or(|s| at.is_some_and(|a| a >= s))
                && (types.is_empty() || types.iter().any(|t| Some(t.as_str()) == e["event_type"].as_str()))
        })
        .cloned()
        .collect();
    let page: Vec<Value> = all.iter().skip(from).take(limit).cloned().collect();
    let next = (from + limit < all.len()).then(|| (from + limit).to_string());
    json_reply(StatusCode::OK, json!({ "items": page, "next_cursor": next }))
}

/// A tiny JPEG (never a camera's picture).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x0e]);
    v.extend_from_slice(b"fake verkada");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(camera): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    if s.camera(&camera).is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let objects: Vec<&str> = q
        .get("objects")
        .map(|o| o.split(',').filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();
    let kind = q.get("type").map(String::as_str).unwrap_or("motion");
    push_event(&s, &camera, kind, &objects);
    StatusCode::NO_CONTENT.into_response()
}

async fn fake_expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.tokens.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_expire_jwt(State(s): State<Arc<Shared>>) -> StatusCode {
    s.jwts.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_revoke(State(s): State<Arc<Shared>>) -> StatusCode {
    s.keys.lock().unwrap().clear();
    s.tokens.lock().unwrap().clear();
    s.jwts.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_new_key(State(s): State<Arc<Shared>>) -> Response {
    let k = format!("vkd-fake-api-key-{}", hex::encode(rand::random::<[u8; 10]>()));
    s.keys.lock().unwrap().insert(k.clone());
    json_reply(StatusCode::OK, json!({ "key": k }))
}

async fn fake_down(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(true, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_up(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(false, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_slow(State(s): State<Arc<Shared>>, Path(n): Path<u32>) -> StatusCode {
    s.slow.store(n, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_offline(State(s): State<Arc<Shared>>, Path((camera, on)): Path<(String, u8)>) -> StatusCode {
    let mut o = s.offline.lock().unwrap();
    if on == 1 {
        o.insert(camera);
    } else {
        o.remove(&camera);
    }
    StatusCode::NO_CONTENT
}

async fn fake_hevc_only(State(s): State<Arc<Shared>>, Path(on): Path<u8>) -> StatusCode {
    s.hevc_only.store(on == 1, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_encrypt(State(s): State<Arc<Shared>>, Path(on): Path<u8>) -> StatusCode {
    s.encrypt.store(on == 1, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_streaming(State(s): State<Arc<Shared>>, Path(on): Path<u8>) -> StatusCode {
    s.streaming.store(on == 1, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Response {
    json_reply(StatusCode::OK, serde_json::to_value(stats(&s)).unwrap())
}

async fn fallback(State(s): State<Arc<Shared>>, method: Method) -> Response {
    if method != Method::GET {
        s.stat(|st| st.writes += 1);
        return json_reply(StatusCode::METHOD_NOT_ALLOWED, json!({"message": "the fake takes no writes"}));
    }
    json_reply(StatusCode::NOT_FOUND, json!({"message": "Not Found"}))
}
