//! A fake Dahua device for the driver's tests and the QA script
//! (`examples/fake_dahua.rs`): Dahua's HTTP API as the V3.26 spec and the
//! research notes describe it, behind HTTP Digest (MD5, `qop=auth`, nonce
//! counts checked), with a login lockout like `General.LockLoginTimes`.
//! No real serials or MACs: everything here is made up.
//!
//! Unauthenticated control routes under `/_fake/` (events, dropping the
//! event streams, state) let the QA script drive it from outside.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use md5::{Digest, Md5};
use tokio::sync::{broadcast, watch};

/// How the fake behaves.
#[derive(Debug, Clone)]
pub struct Config {
    pub username: String,
    pub password: String,
    pub serial: String,
    pub model: String,
    pub vendor: String,
    /// `IPC`, `NVR`, `VTO`.
    pub class: String,
    pub machine_name: String,
    /// One title per channel (one for a camera).
    pub channels: Vec<String>,
    /// Channels a recorder says are connected (the rest `Unconnect`).
    pub online: usize,
    pub main_codec: String,
    pub sub_codec: String,
    pub rtsp_port: u16,
    /// A new nonce on every challenge, each good for one request (devices
    /// rroller/dahua measured).
    pub single_use_nonces: bool,
    /// Old firmware: `Basic realm="Device_CGI"`.
    pub basic: bool,
    /// A wrong password is answered `403` (the HTTP API's own wording).
    pub forbid_wrong: bool,
    /// Wrong logins before every login is refused, with `locked_body`.
    pub lock_after: Option<u32>,
    pub ptz: bool,
    pub coax: bool,
    pub lens_mask: bool,
    pub speaker: bool,
    /// `setConfig` on `Encode` answers OK and changes nothing.
    pub ignore_codec_writes: bool,
    /// The CGI is off: every `/cgi-bin/` path is 404.
    pub cgi_off: bool,
    /// The event stream's boundary written `-- myboundary`.
    pub spaced_boundary: bool,
    pub snapshot: Vec<u8>,
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        let mut snapshot = camstead_dahua::snapshot::test_jpeg(b"fake dahua");
        // A VTO's trailer: the driver strips it.
        snapshot.extend_from_slice(b"dhav\x01\x02\x03\x04");
        Self {
            username: "admin".into(),
            password: "fake-dahua-pass".into(),
            serial: "FAKE0DAHUA0001".into(),
            model: "IPC-HDW3849H-AS-PV".into(),
            vendor: "Dahua".into(),
            class: "IPC".into(),
            machine_name: "Porch".into(),
            channels: vec!["Porch".into()],
            online: usize::MAX,
            main_codec: "H.265".into(),
            sub_codec: "H.264".into(),
            rtsp_port: 554,
            single_use_nonces: false,
            basic: false,
            forbid_wrong: false,
            lock_after: Some(3),
            ptz: true,
            coax: true,
            lens_mask: true,
            speaker: true,
            ignore_codec_writes: false,
            cgi_off: false,
            spaced_boundary: false,
            snapshot,
            port: 0,
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    /// Logins with a wrong password (stale nonces and replays aren't).
    pub failed_logins: u32,
    pub good_logins: u32,
    pub locked: bool,
    /// Every authorised request's path and query.
    pub requests: Vec<String>,
    pub attaches: usize,
    pub ptz: Vec<String>,
    pub coax: Vec<String>,
    pub audio_bytes: usize,
    /// `length` or `chunked`: how the talk upload was framed.
    pub audio_framing: Option<String>,
    pub audio_type: Option<String>,
}

/// Preset number → its name and where it points.
type Presets = BTreeMap<u32, (String, (i64, i64))>;

struct Inner {
    cfg: Mutex<Config>,
    nonces: Mutex<HashMap<String, u32>>,
    stats: Mutex<Stats>,
    encode: Mutex<BTreeMap<String, String>>,
    presets: Mutex<Presets>,
    position: Mutex<(i64, i64)>,
    lights: Mutex<(bool, bool)>,
    lens: Mutex<bool>,
    events: broadcast::Sender<String>,
    drop_streams: watch::Sender<u64>,
    silent: watch::Sender<bool>,
    live_attaches: Arc<AtomicUsize>,
    audio_bytes: Arc<AtomicUsize>,
}

pub struct Fake {
    pub addr: SocketAddr,
    inner: Arc<Inner>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn encode_table(cfg: &Config) -> BTreeMap<String, String> {
    let mut t = BTreeMap::new();
    for ch in 0..cfg.channels.len() {
        let main = format!("table.Encode[{ch}].MainFormat[0]");
        for (k, v) in [
            ("Video.Compression", cfg.main_codec.as_str()),
            ("Video.Profile", "Main"),
            ("Video.Width", "2688"),
            ("Video.Height", "1520"),
            ("Video.FPS", "20.000000"),
            ("Video.BitRate", "4096"),
            ("VideoEnable", "true"),
            ("AudioEnable", "true"),
            ("Audio.Compression", "AAC"),
        ] {
            t.insert(format!("{main}.{k}"), v.to_string());
        }
        let sub = format!("table.Encode[{ch}].ExtraFormat[0]");
        for (k, v) in [
            ("Video.Compression", cfg.sub_codec.as_str()),
            ("Video.Profile", "Main"),
            ("Video.Width", "640"),
            ("Video.Height", "360"),
            ("Video.FPS", "10"),
            ("Video.BitRate", "512"),
            ("VideoEnable", "true"),
            ("AudioEnable", "true"),
            ("Audio.Compression", "AAC"),
        ] {
            t.insert(format!("{sub}.{k}"), v.to_string());
        }
        let third = format!("table.Encode[{ch}].ExtraFormat[1]");
        for (k, v) in [
            ("Video.Compression", "MJPG"),
            ("Video.Width", "352"),
            ("Video.Height", "288"),
            ("VideoEnable", "false"),
        ] {
            t.insert(format!("{third}.{k}"), v.to_string());
        }
    }
    t
}

fn md5_hex(s: &str) -> String {
    hex::encode(Md5::digest(s.as_bytes()))
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query(uri: &Uri) -> Vec<(String, String)> {
    uri.query()
        .unwrap_or("")
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (pct_decode(k), pct_decode(v)),
            None => (pct_decode(p), String::new()),
        })
        .collect()
}

fn q<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn auth_fields(header: &str) -> HashMap<String, String> {
    let rest = header.trim().strip_prefix("Digest").unwrap_or("").trim();
    let mut out = HashMap::new();
    let mut key = String::new();
    let mut value = String::new();
    let (mut in_key, mut quoted) = (true, false);
    for c in rest.chars().chain(std::iter::once(',')) {
        match (in_key, quoted, c) {
            (true, _, '=') => in_key = false,
            (true, _, ',') => {}
            (true, _, c) => key.push(c),
            (false, false, '"') => quoted = true,
            (false, true, '"') => quoted = false,
            (false, false, ',') => {
                out.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
                key.clear();
                value.clear();
                in_key = true;
            }
            (false, _, c) => value.push(c),
        }
    }
    out
}

fn text(body: impl Into<String>) -> Response {
    let mut r = (StatusCode::OK, body.into()).into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
    r
}

fn status(code: StatusCode, body: &str) -> Response {
    (code, body.to_string()).into_response()
}

impl Fake {
    pub async fn start(cfg: Config) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", cfg.port)).await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (drop_streams, _) = watch::channel(0);
        let (silent, _) = watch::channel(false);
        let inner = Arc::new(Inner {
            encode: Mutex::new(encode_table(&cfg)),
            cfg: Mutex::new(cfg),
            nonces: Mutex::new(HashMap::new()),
            stats: Mutex::new(Stats::default()),
            presets: Mutex::new(BTreeMap::new()),
            position: Mutex::new((0, 0)),
            lights: Mutex::new((false, false)),
            lens: Mutex::new(false),
            events: broadcast::channel(64).0,
            drop_streams,
            silent,
            live_attaches: Arc::new(AtomicUsize::new(0)),
            audio_bytes: Arc::new(AtomicUsize::new(0)),
        });
        let app = Router::new().fallback(handle).with_state(Arc::clone(&inner));
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self { addr, inner, server }
    }

    pub fn host(&self) -> String {
        self.addr.to_string()
    }

    pub fn config(&self) -> Config {
        self.inner.cfg.lock().unwrap().clone()
    }

    pub fn set(&self, f: impl FnOnce(&mut Config)) {
        f(&mut self.inner.cfg.lock().unwrap());
    }

    /// An event line, `Code=…;action=…;index=…[;data={…}]`, to every stream.
    pub fn event(&self, line: &str) {
        let _ = self.inner.events.send(line.to_string());
    }

    /// Ends every event stream, as a camera that drops off does.
    pub fn drop_streams(&self) {
        self.inner.drop_streams.send_modify(|n| *n += 1);
    }

    /// Streams stop sending heartbeats (a stalled connection).
    pub fn silence(&self, on: bool) {
        self.inner.silent.send_replace(on);
    }

    pub fn stats(&self) -> Stats {
        let mut s = self.inner.stats.lock().unwrap().clone();
        s.audio_bytes = self.inner.audio_bytes.load(Ordering::SeqCst);
        s
    }

    pub fn live_attaches(&self) -> usize {
        self.inner.live_attaches.load(Ordering::SeqCst)
    }

    pub fn codec(&self, channel: usize, head: &str) -> Option<String> {
        self.inner
            .encode
            .lock()
            .unwrap()
            .get(&format!("table.Encode[{channel}].{head}.Video.Compression"))
            .cloned()
    }

    /// What the camera's own app (or a recorder's H.265 Auto Switch) does.
    pub fn set_codec(&self, channel: usize, head: &str, value: &str) {
        self.inner
            .encode
            .lock()
            .unwrap()
            .insert(format!("table.Encode[{channel}].{head}.Video.Compression"), value.to_string());
    }

    pub fn presets(&self) -> BTreeMap<u32, String> {
        self.inner
            .presets
            .lock()
            .unwrap()
            .iter()
            .map(|(k, (n, _))| (*k, n.clone()))
            .collect()
    }

    pub fn lights(&self) -> (bool, bool) {
        *self.inner.lights.lock().unwrap()
    }

    pub fn lens(&self) -> bool {
        *self.inner.lens.lock().unwrap()
    }

    /// Forget who logged in (a camera restarted): nonces start again.
    pub fn reset_nonces(&self) {
        self.inner.nonces.lock().unwrap().clear();
    }

    /// The lock's time is up.
    pub fn unlock(&self) {
        let mut s = self.inner.stats.lock().unwrap();
        s.locked = false;
        s.failed_logins = 0;
    }
}

impl Inner {
    fn challenge(&self, cfg: &Config, stale: bool) -> HeaderValue {
        if cfg.basic {
            return HeaderValue::from_static("Basic realm=\"Device_CGI\"");
        }
        let nonce = format!("{:016x}", rand::random::<u64>());
        self.nonces.lock().unwrap().insert(nonce.clone(), 0);
        let stale = if stale { ", stale=true" } else { "" };
        HeaderValue::from_str(&format!(
            "Digest realm=\"Login to {}\", qop=\"auth\", nonce=\"{nonce}\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"{stale}",
            cfg.serial
        ))
        .unwrap()
    }

    fn unauthorized(&self, cfg: &Config, stale: bool, body: &str) -> Response {
        let mut r = status(StatusCode::UNAUTHORIZED, body);
        r.headers_mut().insert(header::WWW_AUTHENTICATE, self.challenge(cfg, stale));
        r
    }

    /// A wrong password: counted, and the lock once there were enough.
    fn wrong(&self, cfg: &Config) -> Response {
        let locked = {
            let mut s = self.stats.lock().unwrap();
            s.failed_logins += 1;
            if cfg.lock_after.is_some_and(|n| s.failed_logins >= n) {
                s.locked = true;
            }
            s.locked
        };
        if cfg.forbid_wrong {
            return status(StatusCode::FORBIDDEN, "");
        }
        self.unauthorized(cfg, false, if locked { "Error\r\nUser is locked" } else { "Error" })
    }

    /// `Err`: the answer to send instead (a test fake: its size is fine).
    #[allow(clippy::result_large_err)]
    fn authorize(&self, method: &Method, uri: &Uri, headers: &HeaderMap) -> Result<(), Response> {
        let cfg = self.cfg.lock().unwrap().clone();
        let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
        let locked = self.stats.lock().unwrap().locked;
        let Some(given) = given else {
            return Err(self.unauthorized(&cfg, false, ""));
        };
        if locked {
            // A locked account refuses every login, the right one too.
            return Err(self.unauthorized(&cfg, false, "Error\r\nUser is locked"));
        }
        if cfg.basic {
            use base64::Engine;
            let want = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", cfg.username, cfg.password));
            return if given.strip_prefix("Basic ") == Some(want.as_str()) {
                self.stats.lock().unwrap().good_logins += 1;
                Ok(())
            } else {
                Err(self.wrong(&cfg))
            };
        }
        let f = auth_fields(given);
        let get = |k: &str| f.get(k).map(String::as_str).unwrap_or("");
        let pq = uri.path_and_query().map(|p| p.as_str()).unwrap_or("/");
        if get("uri") != pq {
            return Err(status(StatusCode::BAD_REQUEST, "Error\r\nuri mismatch"));
        }
        let nonce = get("nonce").to_string();
        let nc = u32::from_str_radix(get("nc"), 16).unwrap_or(0);
        {
            let nonces = self.nonces.lock().unwrap();
            match nonces.get(&nonce) {
                None => {
                    drop(nonces);
                    return Err(self.unauthorized(&cfg, true, ""));
                }
                Some(last) if get("qop") == "auth" && nc <= *last => {
                    // A replayed count: not a password failure.
                    drop(nonces);
                    return Err(self.unauthorized(&cfg, true, ""));
                }
                _ => {}
            }
        }
        let ha1 = md5_hex(&format!("{}:{}:{}", get("username"), get("realm"), cfg.password));
        let ha2 = md5_hex(&format!("{method}:{pq}"));
        let want = if get("qop") == "auth" {
            md5_hex(&format!("{ha1}:{nonce}:{}:{}:auth:{ha2}", get("nc"), get("cnonce")))
        } else {
            md5_hex(&format!("{ha1}:{nonce}:{ha2}"))
        };
        if get("username") != cfg.username || get("response") != want {
            return Err(self.wrong(&cfg));
        }
        let mut nonces = self.nonces.lock().unwrap();
        if cfg.single_use_nonces {
            nonces.remove(&nonce);
        } else {
            nonces.insert(nonce, nc);
        }
        drop(nonces);
        self.stats.lock().unwrap().good_logins += 1;
        Ok(())
    }
}

fn part(boundary: &str, body: &str) -> bytes::Bytes {
    bytes::Bytes::from(format!(
        "{boundary}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}\r\n\r\n",
        body.len()
    ))
}

/// Dropped with the attach's body: the stream is closed.
struct Live(Arc<AtomicUsize>);
impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn attach(inner: &Arc<Inner>, params: &[(String, String)]) -> Response {
    let secs: u64 = q(params, "heartbeat").and_then(|h| h.parse().ok()).unwrap_or(5).clamp(1, 60);
    let boundary = if inner.cfg.lock().unwrap().spaced_boundary {
        "-- myboundary"
    } else {
        "--myboundary"
    };
    inner.stats.lock().unwrap().attaches += 1;
    inner.live_attaches.fetch_add(1, Ordering::SeqCst);
    let live = Live(Arc::clone(&inner.live_attaches));
    let (tx, rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(32);
    let mut events = inner.events.subscribe();
    let mut dropper = inner.drop_streams.subscribe();
    let silent = inner.silent.subscribe();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(secs));
        tick.tick().await;
        loop {
            let piece = tokio::select! {
                _ = tick.tick() => {
                    if *silent.borrow() { continue; }
                    part(boundary, "Heartbeat")
                }
                e = events.recv() => match e {
                    Ok(line) => part(boundary, &line),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                },
                _ = dropper.changed() => break,
            };
            if tx.send(piece).await.is_err() {
                break;
            }
        }
    });
    let body = futures::stream::unfold((rx, live), |(mut rx, live)| async move {
        rx.recv().await.map(|b| (Ok::<_, std::io::Error>(b), (rx, live)))
    });
    let mut r = Response::new(Body::from_stream(body));
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("multipart/x-mixed-replace; boundary=myboundary"),
    );
    r
}

async fn handle(State(inner): State<Arc<Inner>>, method: Method, uri: Uri, headers: HeaderMap, body: Body) -> Response {
    let path = uri.path().to_string();
    let params = query(&uri);
    if let Some(control) = path.strip_prefix("/_fake/") {
        return fake_control(&inner, control, &params, body).await;
    }
    let cfg = inner.cfg.lock().unwrap().clone();
    if cfg.cgi_off && path.starts_with("/cgi-bin/") {
        return status(StatusCode::NOT_FOUND, "");
    }
    if let Err(r) = inner.authorize(&method, &uri, &headers) {
        return r;
    }
    let pq = uri.path_and_query().map(|p| p.to_string()).unwrap_or_default();
    inner.stats.lock().unwrap().requests.push(pq);
    let action = q(&params, "action").unwrap_or("").to_string();
    let channel: usize = q(&params, "channel").and_then(|c| c.parse().ok()).unwrap_or(1);
    match (path.as_str(), action.as_str()) {
        ("/cgi-bin/magicBox.cgi", "getSystemInfo") => text(format!(
            "appAutoStart=true\r\ndeviceType={}\r\nhardwareVersion=1.00\r\nprocessor=FAKE\r\nserialNumber={}\r\nupdateSerial={}\r\n",
            cfg.model, cfg.serial, cfg.model
        )),
        ("/cgi-bin/magicBox.cgi", "getDeviceType") => text(format!("type={}\r\n", cfg.model)),
        ("/cgi-bin/magicBox.cgi", "getSoftwareVersion") => text("version=2.800.0000000.8.R,build:2024-03-05\r\n"),
        ("/cgi-bin/magicBox.cgi", "getMachineName") => text(format!("name={}\r\n", cfg.machine_name)),
        ("/cgi-bin/magicBox.cgi", "getVendor") => text(format!("vendor={}\r\n", cfg.vendor)),
        ("/cgi-bin/magicBox.cgi", "getDeviceClass") => text(format!("class={}\r\n", cfg.class)),
        ("/cgi-bin/magicBox.cgi", "getSerialNo") => text(format!("sn={}\r\n", cfg.serial)),
        ("/cgi-bin/magicBox.cgi", "getProductDefinition") => match q(&params, "name") {
            Some("MaxExtraStream") => text("table.MaxExtraStream=2\r\n"),
            Some("MaxRemoteInputChannels") => text(format!("table.MaxRemoteInputChannels={}\r\n", cfg.channels.len())),
            _ => status(StatusCode::BAD_REQUEST, "Error\r\nBad Request!"),
        },
        ("/cgi-bin/devVideoInput.cgi", "getCollect") => text(format!("result={}\r\n", cfg.channels.len())),
        ("/cgi-bin/devAudioOutput.cgi", "getCollect") => text(format!("result={}\r\n", u8::from(cfg.speaker))),
        ("/cgi-bin/configManager.cgi", "getConfig") => get_config(&inner, &cfg, q(&params, "name").unwrap_or("")),
        ("/cgi-bin/configManager.cgi", "setConfig") => set_config(&inner, &cfg, &params),
        ("/cgi-bin/encode.cgi", "getConfigCaps") => text(
            "caps.MainFormat[0].Audio.CompressionTypes=G.711A,G.711Mu,AAC\r\n\
             caps.MainFormat[0].Video.CompressionTypes=H.264,H.265,MJPG\r\n\
             caps.ExtraFormat[0].Video.CompressionTypes=H.264,H.265,MJPG\r\n\
             caps.ExtraFormat[1].Video.CompressionTypes=MJPG\r\n",
        ),
        ("/cgi-bin/eventManager.cgi", "attach") => attach(&inner, &params),
        ("/cgi-bin/eventManager.cgi", "getExposureEvents") => text(
            "events[0]=VideoMotion\r\nevents[1]=SmartMotionHuman\r\nevents[2]=SmartMotionVehicle\r\nevents[3]=CrossLineDetection\r\nevents[4]=CrossRegionDetection\r\nevents[5]=VideoBlind\r\n",
        ),
        ("/cgi-bin/snapshot.cgi", _) if channel <= cfg.channels.len() => {
            let mut r = Response::new(Body::from(cfg.snapshot.clone()));
            r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
            r
        }
        ("/cgi-bin/ptz.cgi", a) if cfg.ptz => ptz(&inner, a, &params),
        ("/cgi-bin/coaxialControlIO.cgi", "getStatus") if cfg.coax => {
            let (light, speaker) = *inner.lights.lock().unwrap();
            let s = |on: bool| if on { "On" } else { "Off" };
            text(format!(
                "status.status.Speaker={}\r\nstatus.status.WhiteLight={}\r\n",
                s(speaker),
                s(light)
            ))
        }
        ("/cgi-bin/coaxialControlIO.cgi", "control") if cfg.coax => {
            let kind = q(&params, "info[0].Type").unwrap_or("");
            let on = q(&params, "info[0].IO") == Some("1");
            inner
                .stats
                .lock()
                .unwrap()
                .coax
                .push(format!("type={kind} io={}", if on { 1 } else { 2 }));
            let mut l = inner.lights.lock().unwrap();
            match kind {
                "1" => l.0 = on,
                "2" => l.1 = on,
                _ => return status(StatusCode::BAD_REQUEST, "Error"),
            }
            text("OK\r\n")
        }
        ("/cgi-bin/audio.cgi", "postAudio") if method == Method::POST && cfg.speaker => post_audio(&inner, &headers, body).await,
        ("/cgi-bin/api/LogicDeviceManager/getCameraState", _) if cfg.class == "NVR" => {
            let states: Vec<serde_json::Value> = (0..cfg.channels.len())
                .map(|c| serde_json::json!({ "channel": c, "connectionState": if c < cfg.online { "Connected" } else { "Unconnect" } }))
                .collect();
            let mut r = Response::new(Body::from(serde_json::json!({ "states": states }).to_string()));
            r.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
            r
        }
        _ => status(StatusCode::BAD_REQUEST, "Error\r\nBad Request!"),
    }
}

fn get_config(inner: &Arc<Inner>, cfg: &Config, name: &str) -> Response {
    match name {
        "Encode" => {
            let t = inner.encode.lock().unwrap();
            text(t.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect::<String>())
        }
        "ChannelTitle" => text(
            cfg.channels
                .iter()
                .enumerate()
                .map(|(i, n)| format!("table.ChannelTitle[{i}].Name={n}\r\n"))
                .collect::<String>(),
        ),
        "RTSP" => text(format!(
            "table.RTSP.Enable=true\r\ntable.RTSP.Port={}\r\ntable.RTSP.RTP.EndPort=40000\r\ntable.RTSP.RTP.StartPort=20000\r\n",
            cfg.rtsp_port
        )),
        "LeLensMask" if cfg.lens_mask => text(format!(
            "table.LeLensMask[0].Enable={}\r\ntable.LeLensMask[0].TimeSection[0][0]=0 00:00:00-23:59:59\r\n",
            *inner.lens.lock().unwrap()
        )),
        "General" => {
            text("table.General.LockLoginEnable=true\r\ntable.General.LockLoginTimes=3\r\ntable.General.LoginFailLockTime=1800\r\n")
        }
        _ => status(StatusCode::BAD_REQUEST, "Error\r\nBad Request!"),
    }
}

fn set_config(inner: &Arc<Inner>, cfg: &Config, params: &[(String, String)]) -> Response {
    for (k, v) in params.iter().filter(|(k, _)| k != "action") {
        if k.starts_with("Encode[") {
            if !cfg.ignore_codec_writes {
                inner.encode.lock().unwrap().insert(format!("table.{k}"), v.clone());
            }
        } else if k == "LeLensMask[0].Enable" && cfg.lens_mask {
            *inner.lens.lock().unwrap() = v == "true";
        } else {
            return text("Error\r\n");
        }
    }
    text("OK\r\n")
}

fn ptz(inner: &Arc<Inner>, action: &str, params: &[(String, String)]) -> Response {
    let code = q(params, "code").unwrap_or("").to_string();
    let arg = |k: &str| q(params, k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    match action {
        "getCurrentProtocolCaps" => text(
            "caps.Name=DH-SD1\r\ncaps.Pan=true\r\ncaps.Tile=true\r\ncaps.Zoom=true\r\ncaps.PresetMin=1\r\ncaps.PresetMax=255\r\ncaps.PanSpeedMax=8\r\n",
        ),
        "getPresets" => {
            let presets = inner.presets.lock().unwrap();
            text(
                presets
                    .iter()
                    .enumerate()
                    .map(|(i, (n, (name, _)))| format!("presets[{i}].Index={n}\r\npresets[{i}].Name={name}\r\npresets[{i}].Type=0\r\n"))
                    .collect::<String>(),
            )
        }
        "getStatus" => {
            let (p, t) = *inner.position.lock().unwrap();
            text(format!(
                "status.MoveStatus=Idle\r\nstatus.Postion[0]={:.6}\r\nstatus.Postion[1]={:.6}\r\nstatus.Postion[2]=1.000000\r\n",
                p as f64 / 10.0,
                t as f64 / 10.0
            ))
        }
        "SetPreset" => {
            // The name only (§8.1.6): the position stays.
            let n = arg("arg1") as u32;
            let name = q(params, "arg2").unwrap_or("").to_string();
            inner.stats.lock().unwrap().ptz.push(format!("name {n} {name}"));
            match inner.presets.lock().unwrap().get_mut(&n) {
                Some(p) => {
                    p.0 = name;
                    text("OK\r\n")
                }
                None => text("Error\r\n"),
            }
        }
        "start" | "stop" => {
            inner
                .stats
                .lock()
                .unwrap()
                .ptz
                .push(format!("{action} {code} {} {}", arg("arg1"), arg("arg2")));
            let n = arg("arg2") as u32;
            match (action, code.as_str()) {
                ("start", "GotoPreset") => match inner.presets.lock().unwrap().get(&n) {
                    Some((_, pos)) => *inner.position.lock().unwrap() = *pos,
                    None => return text("Error\r\n"),
                },
                ("start", "SetPreset") => {
                    let pos = *inner.position.lock().unwrap();
                    inner.presets.lock().unwrap().insert(n, (format!("Preset {n}"), pos));
                }
                ("start", "ClearPreset") => {
                    inner.presets.lock().unwrap().remove(&n);
                }
                ("start", dir) => {
                    let mut p = inner.position.lock().unwrap();
                    let s = arg("arg2").max(arg("arg1")) * 10;
                    if dir.contains("Left") {
                        p.0 -= s;
                    }
                    if dir.contains("Right") {
                        p.0 += s;
                    }
                    if dir.contains("Up") {
                        p.1 += s;
                    }
                    if dir.contains("Down") {
                        p.1 -= s;
                    }
                }
                _ => {}
            }
            text("OK\r\n")
        }
        _ => status(StatusCode::BAD_REQUEST, "Error\r\nBad Request!"),
    }
}

async fn post_audio(inner: &Arc<Inner>, headers: &HeaderMap, body: Body) -> Response {
    {
        let mut s = inner.stats.lock().unwrap();
        s.audio_type = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(str::to_string);
        s.audio_framing = Some(if headers.contains_key(header::TRANSFER_ENCODING) {
            "chunked".into()
        } else if headers.contains_key(header::CONTENT_LENGTH) {
            "length".into()
        } else {
            "none".into()
        });
    }
    let counter = Arc::clone(&inner.audio_bytes);
    let mut stream = body.into_data_stream();
    while let Some(Ok(chunk)) = stream.next().await {
        counter.fetch_add(chunk.len(), Ordering::SeqCst);
    }
    text("OK\r\n")
}

async fn fake_control(inner: &Arc<Inner>, control: &str, params: &[(String, String)], body: Body) -> Response {
    match control {
        "event" => {
            let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap_or_default();
            let line = String::from_utf8_lossy(&bytes).trim().to_string();
            let _ = inner.events.send(line);
            text("OK")
        }
        "drop" => {
            inner.drop_streams.send_modify(|n| *n += 1);
            text("OK")
        }
        "silent" => {
            inner.silent.send_replace(q(params, "on") == Some("true"));
            text("OK")
        }
        "state" => {
            let s = inner.stats.lock().unwrap().clone();
            let presets: BTreeMap<String, String> = inner
                .presets
                .lock()
                .unwrap()
                .iter()
                .map(|(k, (n, _))| (k.to_string(), n.clone()))
                .collect();
            let encode = inner.encode.lock().unwrap().clone();
            let codec = |head: &str| encode.get(&format!("table.Encode[0].{head}.Video.Compression")).cloned();
            text(
                serde_json::json!({
                    "failedLogins": s.failed_logins, "goodLogins": s.good_logins, "locked": s.locked,
                    "attaches": s.attaches, "liveAttaches": inner.live_attaches.load(Ordering::SeqCst),
                    "ptz": s.ptz, "coax": s.coax, "presets": presets,
                    "mainCodec": codec("MainFormat[0]"), "subCodec": codec("ExtraFormat[0]"),
                    "audioBytes": inner.audio_bytes.load(Ordering::SeqCst), "audioFraming": s.audio_framing,
                    "requests": s.requests.len(),
                })
                .to_string(),
            )
        }
        _ => status(StatusCode::NOT_FOUND, ""),
    }
}
