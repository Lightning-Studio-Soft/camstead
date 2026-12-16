//! A fake Flussonic Media Server (feature `fake`) for tests, the example
//! and QA: the API's stream list (Basic auth, `401` and a count for a
//! wrong login, pages of `limit` with a `next` cursor), episodes
//! (long-polled, opened and closed from `/_fake/motion`), previews, and
//! MSE-LD as flussonic-mse-player reads it: the tracks with their init
//! segments in base64, `resume`, then one fMP4 fragment per message and
//! track: the test pattern (`camstead_cloudkeys::testing`) at 10 a second
//! and an AAC tone. Streams: `cam1` "Front door" (H.264 with sound),
//! `cam2` "Garage" (H.265, no sound), `cam3` "Back yard" (not alive),
//! `off4` (disabled).

use std::collections::HashMap;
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
use camstead_cloudkeys::VideoCodec;
use camstead_media::mp4::{AudioTrack, Fmp4Writer, VideoConfig};
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast};

pub const USER: &str = "flussonic";
pub const PASSWORD: &str = "fake-flussonic-0001";

pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

const TONE: &[u8] = include_bytes!("../../camstead-media/tests/fixtures/tone.aac");

#[derive(Debug, Clone)]
pub struct FakeStream {
    pub name: String,
    pub title: String,
    pub codec: VideoCodec,
    pub sound: bool,
    pub alive: bool,
    pub disabled: bool,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub user: String,
    pub password: String,
    pub streams: Vec<FakeStream>,
    pub tls: bool,
}

impl Default for Options {
    fn default() -> Self {
        let s = |name: &str, title: &str, codec, sound, alive, disabled| FakeStream {
            name: name.into(),
            title: title.into(),
            codec,
            sound,
            alive,
            disabled,
        };
        Self {
            user: USER.into(),
            password: PASSWORD.into(),
            streams: vec![
                s("cam1", "Front door", VideoCodec::H264, true, true, false),
                s("cam2", "Garage", VideoCodec::H265, false, true, false),
                s("cam3", "Back yard", VideoCodec::H264, true, false, false),
                s("off4", "Attic", VideoCodec::H264, false, false, true),
            ],
            tls: false,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Stats {
    pub refused: u32,
    pub lists: u32,
    pub sessions: u32,
    pub live: u32,
    pub fragments: u64,
    pub previews: u32,
    pub episode_polls: u32,
    /// The Authorization headers MSE-LD sessions carried.
    pub ws_auth: Vec<String>,
}

#[derive(Debug, Clone)]
struct EpisodeRow {
    id: u64,
    media: String,
    kind: String,
    opened_at: i64,
    updated_at: i64,
    closed_at: Option<i64>,
}

struct Shared {
    opts: Options,
    stats: Mutex<Stats>,
    episodes: Mutex<Vec<EpisodeRow>>,
    changed: Notify,
    drop: broadcast::Sender<()>,
    clock: std::time::Instant,
}

impl Shared {
    fn now_ms(&self) -> i64 {
        1_700_000_000_000 + i64::try_from(self.clock.elapsed().as_millis()).unwrap_or(0)
    }

    /// Whether the request carries the login (a wrong one is counted).
    fn authorized(&self, headers: &HeaderMap) -> bool {
        let want = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", self.opts.user, self.opts.password))
        );
        match headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
            Some(a) if a == want => true,
            got => {
                if got.is_some() {
                    self.stats.lock().expect("poisoned").refused += 1;
                }
                false
            }
        }
    }
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Basic realm=\"Flussonic\"")],
        "",
    )
        .into_response()
}

pub struct FakeFlussonic {
    pub addr: SocketAddr,
    /// The certificate's fingerprint with `tls`.
    pub pin: Option<String>,
    shared: Arc<Shared>,
}

impl FakeFlussonic {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address"), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let tls = opts.tls;
        let shared = Arc::new(Shared {
            opts,
            stats: Mutex::new(Stats::default()),
            episodes: Mutex::new(Vec::new()),
            changed: Notify::new(),
            drop: broadcast::channel(4).0,
            clock: std::time::Instant::now(),
        });
        let app = Router::new()
            .route("/streamer/api/v3/streams", get(streams))
            .route("/streamer/api/v3/episodes", get(episodes))
            .route("/_fake/motion/{name}/{on}", post(motion))
            .route("/_fake/drop", post(drop_all))
            .route("/_fake/state", get(state))
            .route("/{*path}", get(media))
            .with_state(Arc::clone(&shared));
        let (addr, pin) = camstead_bridge::testing::serve(app, bind, tls).await;
        Self { addr, pin, shared }
    }

    pub fn host(&self) -> String {
        format!("{}:{}", self.addr.ip(), self.addr.port())
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().expect("poisoned").clone()
    }

    /// Opens (or closes) a motion episode on `name`.
    pub fn motion(&self, name: &str, on: bool, kind: &str) {
        set_motion(&self.shared, name, on, kind);
    }

    /// Ends every MSE-LD session.
    pub fn drop_sessions(&self) {
        let _ = self.shared.drop.send(());
    }
}

fn set_motion(s: &Shared, name: &str, on: bool, kind: &str) {
    let mut eps = s.episodes.lock().expect("poisoned");
    // Each change a millisecond after the last at least, as a real
    // episode's: a close in the millisecond the driver read its open would
    // fall behind its `updated_at_gt` cursor and never be read.
    let now = eps.iter().map(|e| e.updated_at + 1).fold(s.now_ms(), i64::max);
    if on {
        let id = eps.len() as u64 + 1;
        eps.push(EpisodeRow {
            id,
            media: name.into(),
            kind: kind.into(),
            opened_at: now,
            updated_at: now,
            closed_at: None,
        });
    } else {
        for e in eps.iter_mut().filter(|e| e.media == name && e.closed_at.is_none()) {
            e.closed_at = Some(now);
            e.updated_at = now;
        }
    }
    drop(eps);
    s.changed.notify_waiters();
}

fn stream_json(s: &FakeStream) -> Value {
    let mut tracks = vec![json!({
        "track_id": "v1", "content": "video",
        "codec": if s.codec == VideoCodec::H265 { "hevc" } else { "h264" },
        "width": 320, "height": 180, "fps": 10
    })];
    if s.sound {
        tracks.push(json!({ "track_id": "a1", "content": "audio", "codec": "aac", "sample_rate": 16000, "channels": 1 }));
    }
    json!({
        "name": s.name, "title": s.title, "disabled": s.disabled,
        "stats": { "alive": s.alive, "status": if s.alive { "running" } else { "waiting" }, "media_info": { "tracks": tracks } }
    })
}

async fn streams(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if !s.authorized(&headers) {
        return unauthorized();
    }
    s.stats.lock().expect("poisoned").lists += 1;
    let limit = q.get("limit").and_then(|l| l.parse::<usize>().ok()).unwrap_or(100).clamp(1, 100);
    // Two a page whatever was asked, as a server may cap it.
    let page = limit.min(2);
    let from = q.get("cursor").and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
    let mut all = s.opts.streams.clone();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    let items: Vec<Value> = all.iter().skip(from).take(page).map(stream_json).collect();
    let next = (from + page < all.len()).then(|| (from + page).to_string());
    axum::Json(json!({ "streams": items, "next": next, "estimated_count": all.len() })).into_response()
}

fn episode_json(e: &EpisodeRow) -> Value {
    json!({
        "episode_id": e.id, "episode_type": e.kind, "media": e.media,
        "opened_at": e.opened_at, "updated_at": e.updated_at, "closed_at": e.closed_at
    })
}

async fn episodes(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if !s.authorized(&headers) {
        return unauthorized();
    }
    s.stats.lock().expect("poisoned").episode_polls += 1;
    let media = q.get("media").cloned().unwrap_or_default();
    let since = q.get("updated_at_gt").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    let wait = q.get("poll_timeout").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0).min(30);
    let find = || -> Vec<Value> {
        s.episodes
            .lock()
            .expect("poisoned")
            .iter()
            .filter(|e| (media.is_empty() || e.media == media) && e.updated_at > since)
            .map(episode_json)
            .collect()
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait);
    loop {
        let notified = s.changed.notified();
        let found = find();
        if !found.is_empty() || tokio::time::Instant::now() >= deadline {
            return axum::Json(json!({ "episodes": found })).into_response();
        }
        let _ = tokio::time::timeout_at(deadline, notified).await;
    }
}

async fn motion(
    State(s): State<Arc<Shared>>,
    Path((name, on)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> StatusCode {
    set_motion(&s, &name, on == "on", q.get("type").map_or("motion", String::as_str));
    StatusCode::NO_CONTENT
}

async fn drop_all(State(s): State<Arc<Shared>>) -> StatusCode {
    let _ = s.drop.send(());
    StatusCode::NO_CONTENT
}

async fn state(State(s): State<Arc<Shared>>) -> axum::Json<Value> {
    let st = s.stats.lock().expect("poisoned").clone();
    axum::Json(json!({
        "refused": st.refused, "lists": st.lists, "sessions": st.sessions, "live": st.live,
        "fragments": st.fragments, "previews": st.previews, "episodePolls": st.episode_polls
    }))
}

async fn media(
    State(s): State<Arc<Shared>>,
    Path(path): Path<String>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let ws = ws.ok();
    if let Some(name) = path.strip_suffix("/preview.jpg") {
        if !s.opts.streams.iter().any(|st| st.name == name) {
            return StatusCode::NOT_FOUND.into_response();
        }
        s.stats.lock().expect("poisoned").previews += 1;
        return ([(header::CONTENT_TYPE, "image/jpeg")], JPEG).into_response();
    }
    let Some(name) = path.strip_suffix("/mse_ld") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(stream) = s.opts.streams.iter().find(|st| st.name == name && !st.disabled).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(ws) = ws else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    {
        let mut st = s.stats.lock().expect("poisoned");
        st.sessions += 1;
        st.ws_auth.push(auth);
    }
    ws.on_upgrade(move |socket| async move {
        let _ = session(socket, &s, &stream).await;
    })
}

/// One `moof` + `mdat` of one sample of `track`.
pub fn fragment(seq: u32, track: u32, decode_time: u64, data: &[u8], duration: u32, keyframe: bool) -> Vec<u8> {
    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut b = Vec::with_capacity(8 + body.len());
        b.extend_from_slice(&u32::try_from(8 + body.len()).unwrap_or(u32::MAX).to_be_bytes());
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
        b
    }
    let mfhd = boxed(b"mfhd", &[&[0u8; 4][..], &seq.to_be_bytes()].concat());
    // default-base-is-moof.
    let tfhd = boxed(b"tfhd", &[&[0u8, 0x02, 0, 0][..], &track.to_be_bytes()].concat());
    let tfdt = boxed(b"tfdt", &[&[1u8, 0, 0, 0][..], &decode_time.to_be_bytes()].concat());
    let flags: u32 = if keyframe { 0x0200_0000 } else { 0x0101_0000 };
    // data offset, duration, size, flags.
    let trun_len = 8 + 4 + 4 + 4 + 12;
    let traf_len = 8 + tfhd.len() + tfdt.len() + trun_len;
    let moof_len = 8 + mfhd.len() + traf_len;
    let offset = i32::try_from(moof_len + 8).unwrap_or(i32::MAX);
    let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
    let trun = boxed(
        b"trun",
        &[
            &[0u8, 0, 0x07, 0x01][..],
            &1u32.to_be_bytes(),
            &offset.to_be_bytes(),
            &duration.to_be_bytes(),
            &size.to_be_bytes(),
            &flags.to_be_bytes(),
        ]
        .concat(),
    );
    let traf = boxed(b"traf", &[tfhd, tfdt, trun].concat());
    let moof = boxed(b"moof", &[mfhd, traf].concat());
    debug_assert_eq!(moof.len(), moof_len);
    [moof, boxed(b"mdat", data)].concat()
}

/// The tone's raw AAC frames, its rate and its AudioSpecificConfig.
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
        let head = if rest[1] & 1 == 0 { 9 } else { 7 };
        let index = (rest[2] >> 2) & 0x0f;
        rate = RATES[usize::from(index).min(12)];
        config = vec![(2 << 3) | (index >> 1), ((index & 1) << 7) | (1 << 3)];
        out.push(rest[head..len].to_vec());
        rest = &rest[len..];
    }
    (out, rate, config)
}

fn avcc(annexb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(annexb.len() + 16);
    for n in camstead_cloudkeys::feed::nals(annexb) {
        out.extend_from_slice(&u32::try_from(n.len()).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(n);
    }
    out
}

async fn session(mut ws: WebSocket, s: &Shared, stream: &FakeStream) -> Result<(), axum::Error> {
    let aus = camstead_cloudkeys::testing::pattern(stream.codec);
    let media_codec = match stream.codec {
        VideoCodec::H264 => camstead_media::VideoCodec::H264,
        VideoCodec::H265 => camstead_media::VideoCodec::H265,
    };
    let cfg = VideoConfig::from_keyframe(media_codec, &aus[0]).expect("the pattern's keyframe");
    let video_init = Fmp4Writer::new().init_segment(&cfg, 320, 180);
    let (frames, rate, asc) = aac_frames();
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let mut tracks = vec![json!({ "id": 1, "content": "video", "payload": b64(&video_init) })];
    if stream.sound {
        let audio_init = Fmp4Writer::with_audio(Some(AudioTrack {
            codec: camstead_media::audio::AudioCodec::Aac,
            asc,
            sample_rate: rate,
            channels: 1,
        }))
        .init_segment(&cfg, 320, 180);
        tracks.push(json!({ "id": 2, "content": "audio", "payload": b64(&audio_init) }));
    }
    let init = json!({ "type": "mse_init_segment", "session_id": "fake", "tracks": tracks });
    ws.send(Message::text(init.to_string())).await?;
    // Nothing until the player says `resume`.
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.recv()).await {
            Ok(Some(Ok(Message::Text(t)))) if t.as_str() == "resume" => break,
            Ok(Some(Ok(_))) => {}
            _ => return Ok(()),
        }
    }
    ws.send(Message::text(json!({ "type": "event", "event": "resumed" }).to_string()))
        .await?;
    s.stats.lock().expect("poisoned").live += 1;
    struct Live<'a>(&'a Shared);
    impl Drop for Live<'_> {
        fn drop(&mut self) {
            let mut st = self.0.stats.lock().expect("poisoned");
            st.live = st.live.saturating_sub(1);
        }
    }
    let _live = Live(s);
    let mut dropped = s.drop.subscribe();
    let fps = u64::from(camstead_cloudkeys::testing::FPS);
    let mut tick = tokio::time::interval(Duration::from_millis(1000 / fps));
    let (mut frame, mut seq, mut audio_samples, mut aac_next) = (0u64, 1u32, 0u64, 0usize);
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = dropped.recv() => return Ok(()),
            m = ws.recv() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Ok(()),
                _ => continue,
            },
        }
        let au = &aus[(frame as usize) % aus.len()];
        let key = camstead_cloudkeys::feed::is_keyframe(stream.codec, au);
        let dt = frame * 90_000 / fps;
        ws.send(Message::binary(fragment(seq, 1, dt, &avcc(au), (90_000 / fps) as u32, key)))
            .await?;
        seq += 1;
        frame += 1;
        // Sound up to where the picture is.
        while stream.sound && !frames.is_empty() && audio_samples * 1000 / u64::from(rate) <= frame * 1000 / fps {
            let f = &frames[aac_next % frames.len()];
            aac_next += 1;
            ws.send(Message::binary(fragment(seq, 2, audio_samples, f, 1024, true))).await?;
            seq += 1;
            audio_samples += 1024;
        }
        s.stats.lock().expect("poisoned").fragments += 1;
    }
}
