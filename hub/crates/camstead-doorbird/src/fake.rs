//! A fake DoorBird (feature `fake`) for tests, the example and QA, shaped
//! from DoorBird's LAN API document (facts only) and doorbirdpy (MIT):
//!
//! - `GET /bha-api/info.cgi`, `image.cgi`, behind HTTP Basic: a wrong
//!   login is `401` (counted; a missing one, the API's probe, isn't), and
//!   after `lock_after` in a row the API answers `423` for a minute;
//! - `monitor.cgi?ring=doorbell,motionsensor`: `multipart/x-mixed-replace`
//!   with `--ioboundary` parts of `doorbell:H|L` and `motionsensor:H|L`,
//!   the states first; eight at most (`509`);
//! - `audio-receive.cgi`: a µ-law tone at 8 kHz, 20 ms a piece, paced;
//! - `audio-transmit.cgi`: what's spoken, measured (bytes, the tone's
//!   frequency); one talker (`503` for another).
//!
//! Anything else asked (the door's relays, a restart) is listed in
//! `others` and answered `404`: the driver must never ask. It has no RTSP
//! of its own: tests use `camstead_rtsps`' fake camera with the DoorBird
//! user, the QA script mediamtx. Controls (no login): `POST /_fake/ring`,
//! `POST /_fake/motion/{on|off}`, `GET /_fake/state`.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures::StreamExt;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::talk::{mulaw, mulaw_decode};

pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

#[derive(Debug, Clone)]
pub struct Options {
    pub user: String,
    pub password: String,
    pub device_type: String,
    pub lock_after: u32,
    pub sound: bool,
    pub tone_hz: f64,
    pub tls: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            user: "abcdef0001".into(),
            password: "fake-doorbird-password-0001".into(),
            device_type: "DoorBird D1101V".into(),
            lock_after: 5,
            sound: true,
            tone_hz: 440.0,
            tls: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub refused: u32,
    pub locked: u32,
    pub infos: u32,
    pub images: u32,
    pub monitors: u32,
    pub monitors_now: u32,
    pub sounds: u32,
    pub talks: u32,
    pub talk_bytes: u64,
    /// The spoken tone, from its zero crossings.
    pub talk_hz: f64,
    /// Paths asked that the driver must never ask.
    pub others: Vec<String>,
    /// The shortest gap between two requests with a login, in ms.
    pub min_gap_ms: Option<u64>,
}

impl Stats {
    pub fn to_json(&self) -> Value {
        json!({ "refused": self.refused, "locked": self.locked, "infos": self.infos, "images": self.images,
                "monitors": self.monitors, "monitorsNow": self.monitors_now, "sounds": self.sounds,
                "talks": self.talks, "talkBytes": self.talk_bytes, "talkHz": self.talk_hz.round(),
                "others": self.others, "minGapMs": self.min_gap_ms })
    }
}

struct Inner {
    opts: Options,
    stats: Stats,
    streak: u32,
    locked_until: Option<Instant>,
    doorbell: bool,
    motion: bool,
    talking: bool,
    last: Option<Instant>,
}

pub struct Shared {
    inner: Mutex<Inner>,
    tx: broadcast::Sender<String>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("poisoned")
    }
}

pub struct FakeDoorbird {
    pub addr: SocketAddr,
    pub fingerprint: Option<String>,
    shared: Arc<Shared>,
}

impl FakeDoorbird {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address"), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let tls = opts.tls;
        let (tx, _) = broadcast::channel(64);
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                opts,
                stats: Stats::default(),
                streak: 0,
                locked_until: None,
                doorbell: false,
                motion: false,
                talking: false,
                last: None,
            }),
            tx,
        });
        let app = Router::new()
            .route("/bha-api/info.cgi", get(info))
            .route("/bha-api/image.cgi", get(image))
            .route("/bha-api/monitor.cgi", get(monitor))
            .route("/bha-api/audio-receive.cgi", get(sound))
            .route("/bha-api/audio-transmit.cgi", post(talk))
            .route("/_fake/ring", post(ring))
            .route("/_fake/motion/{on}", post(motion))
            .route("/_fake/state", get(state))
            .fallback(other)
            .with_state(Arc::clone(&shared));
        let (addr, fingerprint) = camstead_bridge::testing::serve(app, bind, tls).await;
        Self { addr, fingerprint, shared }
    }

    pub fn host(&self) -> String {
        self.addr.ip().to_string()
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn stats(&self) -> Stats {
        self.shared.lock().stats.clone()
    }

    pub fn ring(&self) {
        press(&self.shared);
    }

    pub fn set_motion(&self, on: bool) {
        set_motion(&self.shared, on);
    }
}

type Shd = State<Arc<Shared>>;

/// The login's check: `None` when it passes, else the answer.
fn gate(s: &Shared, headers: &HeaderMap) -> Option<Response> {
    let mut i = s.lock();
    let now = Instant::now();
    if let Some(until) = i.locked_until {
        if now < until {
            i.stats.locked += 1;
            return Some(StatusCode::LOCKED.into_response());
        }
        i.locked_until = None;
        i.streak = 0;
    }
    let Some(given) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) else {
        // The API's probe: no login, nothing counted.
        return Some(unauthorized());
    };
    let want = format!("Basic {}", b64(&format!("{}:{}", i.opts.user, i.opts.password)));
    if given != want {
        i.stats.refused += 1;
        i.streak += 1;
        if i.streak >= i.opts.lock_after {
            i.locked_until = Some(now + Duration::from_secs(60));
        }
        return Some(unauthorized());
    }
    i.streak = 0;
    if let Some(last) = i.last {
        let gap = u64::try_from(now.duration_since(last).as_millis()).unwrap_or(u64::MAX);
        i.stats.min_gap_ms = Some(i.stats.min_gap_ms.map_or(gap, |g| g.min(gap)));
    }
    i.last = Some(now);
    None
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Basic realm=\"fake-doorbird\"")],
    )
        .into_response()
}

fn b64(s: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = s.as_bytes();
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for (k, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if k <= c.len() {
                out.push(T[((n >> shift) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

async fn info(State(s): Shd, headers: HeaderMap) -> Response {
    if let Some(r) = gate(&s, &headers) {
        return r;
    }
    let mut i = s.lock();
    i.stats.infos += 1;
    axum::Json(json!({ "BHA": { "RETURNCODE": "1", "VERSION": [{
        "FIRMWARE": "000136", "BUILD_NUMBER": "55870439", "PRIMARY_MAC_ADDR": "1CCAE3FA0001",
        "RELAYS": ["1"], "DEVICE-TYPE": i.opts.device_type }] } }))
    .into_response()
}

async fn image(State(s): Shd, headers: HeaderMap) -> Response {
    if let Some(r) = gate(&s, &headers) {
        return r;
    }
    s.lock().stats.images += 1;
    ([(header::CONTENT_TYPE, "image/jpeg")], JPEG).into_response()
}

fn part(line: &str) -> bytes::Bytes {
    bytes::Bytes::from(format!("--ioboundary\r\nContent-Type: text/plain\r\n\r\n{line}\r\n\r\n"))
}

struct Watching(Arc<Shared>);

impl Drop for Watching {
    fn drop(&mut self) {
        let mut i = self.0.lock();
        i.stats.monitors_now = i.stats.monitors_now.saturating_sub(1);
    }
}

async fn monitor(State(s): Shd, headers: HeaderMap) -> Response {
    if let Some(r) = gate(&s, &headers) {
        return r;
    }
    let (first, rx) = {
        let mut i = s.lock();
        if i.stats.monitors_now >= 8 {
            return StatusCode::from_u16(509).expect("a status").into_response();
        }
        i.stats.monitors += 1;
        i.stats.monitors_now += 1;
        let hl = |b: bool| if b { "H" } else { "L" };
        (
            vec![format!("doorbell:{}", hl(i.doorbell)), format!("motionsensor:{}", hl(i.motion))],
            s.tx.subscribe(),
        )
    };
    let watching = Watching(Arc::clone(&s));
    let head = futures::stream::iter(first.into_iter().map(|l| Ok::<_, std::io::Error>(part(&l))));
    let rest = futures::stream::unfold((rx, watching), |(mut rx, w)| async move {
        loop {
            match rx.recv().await {
                Ok(line) => return Some((Ok(part(&line)), (rx, w))),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => return None,
            }
        }
    });
    (
        [(header::CONTENT_TYPE, "multipart/x-mixed-replace; boundary=--ioboundary")],
        Body::from_stream(head.chain(rest)),
    )
        .into_response()
}

async fn sound(State(s): Shd, headers: HeaderMap) -> Response {
    if let Some(r) = gate(&s, &headers) {
        return r;
    }
    let hz = {
        let mut i = s.lock();
        if !i.opts.sound {
            return StatusCode::NO_CONTENT.into_response();
        }
        i.stats.sounds += 1;
        i.opts.tone_hz
    };
    let start = tokio::time::Instant::now();
    let pieces = futures::stream::unfold(0u64, move |n| async move {
        tokio::time::sleep_until(start + Duration::from_millis(20 * n)).await;
        let piece: Vec<u8> = (0..160u64)
            .map(|k| {
                let t = (n * 160 + k) as f64 / 8000.0;
                mulaw((8000.0 * (2.0 * std::f64::consts::PI * hz * t).sin()) as i16)
            })
            .collect();
        Some((Ok::<_, std::io::Error>(bytes::Bytes::from(piece)), n + 1))
    });
    ([(header::CONTENT_TYPE, "audio/basic")], Body::from_stream(pieces)).into_response()
}

async fn talk(State(s): Shd, req: Request) -> Response {
    if let Some(r) = gate(&s, req.headers()) {
        return r;
    }
    {
        let mut i = s.lock();
        if i.talking {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        i.talking = true;
        i.stats.talks += 1;
    }
    let mut body = req.into_body().into_data_stream();
    let (mut bytes, mut crossings, mut prev) = (0u64, 0u64, 0i16);
    while let Some(Ok(chunk)) = body.next().await {
        for b in chunk.iter() {
            let x = mulaw_decode(*b);
            if (x >= 0) != (prev >= 0) {
                crossings += 1;
            }
            prev = x;
        }
        bytes += chunk.len() as u64;
        let mut i = s.lock();
        i.stats.talk_bytes = bytes;
        i.stats.talk_hz = if bytes > 0 {
            crossings as f64 / 2.0 / (bytes as f64 / 8000.0)
        } else {
            0.0
        };
    }
    s.lock().talking = false;
    StatusCode::OK.into_response()
}

fn press(s: &Shared) {
    s.lock().doorbell = true;
    let _ = s.tx.send("doorbell:H".into());
    s.lock().doorbell = false;
    let _ = s.tx.send("doorbell:L".into());
}

fn set_motion(s: &Shared, on: bool) {
    s.lock().motion = on;
    let _ = s.tx.send(format!("motionsensor:{}", if on { "H" } else { "L" }));
}

async fn ring(State(s): Shd) -> StatusCode {
    press(&s);
    StatusCode::NO_CONTENT
}

async fn motion(State(s): Shd, Path(on): Path<String>) -> StatusCode {
    set_motion(&s, on == "on");
    StatusCode::NO_CONTENT
}

async fn state(State(s): Shd) -> axum::Json<Value> {
    axum::Json(s.lock().stats.to_json())
}

async fn other(State(s): Shd, req: Request) -> StatusCode {
    s.lock().stats.others.push(req.uri().path().to_string());
    StatusCode::NOT_FOUND
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_as_the_standard_says() {
        assert_eq!(b64("a"), "YQ==");
        assert_eq!(b64("ab"), "YWI=");
        assert_eq!(b64("abc"), "YWJj");
        assert_eq!(b64("user:pass"), "dXNlcjpwYXNz");
    }
}
