//! A fake Hikvision device for the driver's tests and the QA script
//! (`examples/fake_isapi.rs`): ISAPI over HTTP and HTTPS (a throwaway
//! self-signed certificate), Digest login (MD5 or SHA-256, `qop=auth`) or
//! Basic, Hikvision's lock after five wrong passwords, a camera or an NVR
//! with two channels, streams whose codec can be switched, PTZ with presets
//! and a motor position, two-way audio (`audioData` read raw after its
//! `Content-Length: 0` request), the supplement light, privacy masks, event
//! triggers and the alert stream (multipart, a heartbeat, smart events
//! followed by a picture, drops on demand).
//!
//! Its documents are the fixtures in `tests/fixtures` (written from
//! Hikvision's ISAPI documentation; no real serials or MACs). HTTP is
//! hand-rolled like the Reolink fake NVR's, so the device can do what
//! Hikvision's does (raw audio on a request's connection, a stream that
//! never ends).
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use md5::Md5;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};

const DEVICE_INFO_CAMERA: &str = include_str!("../fixtures/device_info_camera.xml");
const DEVICE_INFO_NVR: &str = include_str!("../fixtures/device_info_nvr.xml");
const CAPABILITIES: &str = include_str!("../fixtures/capabilities_camera.xml");
const ADMIN_ACCESSES: &str = include_str!("../fixtures/admin_accesses.xml");
const MAIN: &str = include_str!("../fixtures/streaming_channel_101.xml");
const SUB: &str = include_str!("../fixtures/streaming_channel_102.xml");
const STREAM_CAPS: &str = include_str!("../fixtures/streaming_channel_101_capabilities.xml");
const INPUT_PROXY: &str = include_str!("../fixtures/input_proxy_channels.xml");
const INPUT_PROXY_STATUS: &str = include_str!("../fixtures/input_proxy_status.xml");
const PTZ_CAPS: &str = include_str!("../fixtures/ptz_capabilities.xml");
const TWO_WAY_AUDIO: &str = include_str!("../fixtures/two_way_audio_channels.xml");
const LIGHT: &str = include_str!("../fixtures/supplement_light.xml");
const LIGHT_CAPS: &str = include_str!("../fixtures/supplement_light_capabilities.xml");
const PRIVACY_MASK: &str = include_str!("../fixtures/privacy_mask.xml");
const TRIGGERS: &str = include_str!("../fixtures/event_triggers.xml");
const NVR_SMART_CAPS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><SmartCap version=\"2.0\" xmlns=\"http://www.isapi.org/ver20/XMLSchema\"><isSupportLineDetection>true</isSupportLineDetection><isSupportFieldDetection>true</isSupportFieldDetection><isSupportVMDHumanVehicle>true</isSupportVMDHumanVehicle></SmartCap>";

/// A JPEG (SOI … EOI): what the driver checks. The QA device serves a real
/// one from a file.
pub const TINY_JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xff, 0xd9,
];

pub const REALM: &str = "IP Camera(C0001)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Camera,
    Nvr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    Digest,
    DigestSha256,
    Basic,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub kind: Kind,
    pub user: String,
    pub password: String,
    pub login: Login,
    /// What `adminAccesses` says (the QA test pattern's port).
    pub rtsp_port: u16,
    pub lock_after: u32,
    pub lock_secs: u64,
    pub heartbeat: Duration,
    pub jpeg: Vec<u8>,
    /// Answer the alert stream only on the old path (`/Event/…`).
    pub old_alert_path: bool,
    /// Serve HTTPS too.
    pub https: bool,
    /// Ports to listen on (0: any).
    pub http_port: u16,
    pub https_port: u16,
    pub bind: IpAddr,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            kind: Kind::Camera,
            user: "admin".into(),
            password: "Camstead-QA-2026".into(),
            login: Login::Digest,
            rtsp_port: 554,
            lock_after: 5,
            lock_secs: 1800,
            heartbeat: Duration::from_secs(10),
            jpeg: TINY_JPEG.to_vec(),
            old_alert_path: false,
            https: true,
            http_port: 0,
            https_port: 0,
            bind: IpAddr::from([127, 0, 0, 1]),
        }
    }
}

/// What the device saw.
#[derive(Debug, Clone, Default)]
pub struct Counts {
    /// Requests by `METHOD path`, logged in or not.
    pub requests: BTreeMap<String, u32>,
    /// Requests that carried a wrong login.
    pub wrong_logins: u32,
    /// Requests sent while the address was locked out.
    pub while_locked: u32,
    pub logged_in: u32,
    pub alert_streams: u32,
}

impl Counts {
    pub fn of(&self, request: &str) -> u32 {
        self.requests.get(request).copied().unwrap_or(0)
    }

    /// Requests that sent a login at all (right or wrong).
    pub fn logins(&self) -> u32 {
        self.logged_in + self.wrong_logins + self.while_locked
    }
}

#[derive(Debug, Clone)]
pub struct Preset {
    pub name: String,
    pub at: (i64, i64),
}

struct State {
    opts: Options,
    password: Mutex<String>,
    counts: Mutex<Counts>,
    nonces: Mutex<HashSet<String>>,
    failures: Mutex<HashMap<IpAddr, (u32, Option<Instant>)>>,
    streams: Mutex<BTreeMap<u32, String>>,
    position: Mutex<(i64, i64)>,
    moves: Mutex<Vec<(i32, i32)>>,
    presets: Mutex<BTreeMap<u32, Preset>>,
    light: Mutex<String>,
    mask: Mutex<String>,
    triggers_put: Mutex<Vec<String>>,
    talk_open: Mutex<bool>,
    talk_bytes: Mutex<Vec<u8>>,
    /// Alert parts for every open alert stream.
    alerts: broadcast::Sender<Vec<u8>>,
    /// Bumped to drop every alert stream.
    drop_alerts: watch::Sender<u64>,
    /// Codec writes are taken but shown only after this many reads (the
    /// encoder restarting).
    codec_lag: Mutex<u32>,
    /// Streams written that still read as before: `(reads left, the
    /// document before)`.
    lagging: Mutex<HashMap<u32, (u32, String)>>,
}

pub struct Fake {
    pub http: SocketAddr,
    pub https: Option<SocketAddr>,
    /// The HTTPS certificate's SHA-256, hex.
    pub cert_sha256: String,
    state: Arc<State>,
}

fn md5_hex(s: &str) -> String {
    hex::encode(Md5::digest(s.as_bytes()))
}

fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn ok_status(path: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ResponseStatus version=\"2.0\" xmlns=\"http://www.isapi.org/ver20/XMLSchema\">\n<requestURL>{path}</requestURL>\n<statusCode>1</statusCode>\n<statusString>OK</statusString>\n<subStatusCode>ok</subStatusCode>\n</ResponseStatus>\n"
    )
}

fn bad_status(path: &str, code: u32, string: &str, sub: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ResponseStatus version=\"2.0\" xmlns=\"http://www.isapi.org/ver20/XMLSchema\">\n<requestURL>{path}</requestURL>\n<statusCode>{code}</statusCode>\n<statusString>{string}</statusString>\n<subStatusCode>{sub}</subStatusCode>\n</ResponseStatus>\n"
    )
}

fn user_check(locked: Option<u64>, tries_left: u32) -> String {
    let (status, unlock) = match locked {
        Some(s) => ("lock", s),
        None => ("unlock", 0),
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<userCheck version=\"2.0\" xmlns=\"http://www.isapi.org/ver20/XMLSchema\">\n<statusValue>401</statusValue>\n<statusString>Unauthorized</statusString>\n<lockStatus>{status}</lockStatus>\n<unlockTime>{unlock}</unlockTime>\n<retryLoginTime>{tries_left}</retryLoginTime>\n</userCheck>\n"
    )
}

/// An alert as the device sends it.
pub fn alert_xml(event_type: &str, active: bool, channel: u32, target: Option<&str>) -> String {
    let region = target
        .map(|t| {
            format!(
                "<DetectionRegionList><DetectionRegionEntry><regionID>1</regionID><sensitivityLevel>50</sensitivityLevel><detectionTarget>{t}</detectionTarget><TargetRect><X>0.4</X><Y>0.3</Y><width>0.1</width><height>0.3</height></TargetRect></DetectionRegionEntry></DetectionRegionList>"
            )
        })
        .unwrap_or_default();
    format!(
        "<EventNotificationAlert version=\"2.0\" xmlns=\"http://www.isapi.org/ver20/XMLSchema\">\n<ipAddress>192.0.2.64</ipAddress>\n<portNo>80</portNo>\n<protocol>HTTP</protocol>\n<macAddress>00:00:5e:00:53:01</macAddress>\n<channelID>{channel}</channelID>\n<dateTime>2026-10-18T14:02:11+01:00</dateTime>\n<activePostCount>1</activePostCount>\n<eventType>{event_type}</eventType>\n<eventState>{}</eventState>\n<eventDescription>{event_type} alarm</eventDescription>\n{region}\n</EventNotificationAlert>",
        if active { "active" } else { "inactive" }
    )
}

fn part(content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "--boundary\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out.extend_from_slice(b"\r\n");
    out
}

impl Fake {
    pub async fn start(opts: Options) -> Self {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let mut streams = BTreeMap::new();
        let channels: &[u32] = match opts.kind {
            Kind::Camera => &[1],
            Kind::Nvr => &[1, 2],
        };
        for ch in channels {
            streams.insert(ch * 100 + 1, MAIN.replace("<id>101</id>", &format!("<id>{}</id>", ch * 100 + 1)));
            streams.insert(ch * 100 + 2, SUB.replace("<id>102</id>", &format!("<id>{}</id>", ch * 100 + 2)));
        }
        let state = Arc::new(State {
            password: Mutex::new(opts.password.clone()),
            opts: opts.clone(),
            counts: Mutex::new(Counts::default()),
            nonces: Mutex::new(HashSet::new()),
            failures: Mutex::new(HashMap::new()),
            streams: Mutex::new(streams),
            position: Mutex::new((1800, 120)),
            moves: Mutex::new(Vec::new()),
            presets: Mutex::new(BTreeMap::new()),
            light: Mutex::new(LIGHT.to_string()),
            mask: Mutex::new(PRIVACY_MASK.to_string()),
            triggers_put: Mutex::new(Vec::new()),
            talk_open: Mutex::new(false),
            talk_bytes: Mutex::new(Vec::new()),
            alerts: broadcast::channel(256).0,
            drop_alerts: watch::channel(0).0,
            codec_lag: Mutex::new(0),
            lagging: Mutex::new(HashMap::new()),
        });
        let http = TcpListener::bind((opts.bind, opts.http_port)).await.expect("http port");
        let http_addr = http.local_addr().unwrap();
        let s = Arc::clone(&state);
        tokio::spawn(async move {
            while let Ok((tcp, peer)) = http.accept().await {
                tokio::spawn(serve(tcp, peer.ip(), Arc::clone(&s)));
            }
        });
        let (https, cert_sha256) = if opts.https {
            let (acceptor, fingerprint) = tls_acceptor();
            let listener = TcpListener::bind((opts.bind, opts.https_port)).await.expect("https port");
            let addr = listener.local_addr().unwrap();
            let s = Arc::clone(&state);
            tokio::spawn(async move {
                while let Ok((tcp, peer)) = listener.accept().await {
                    let (acceptor, s) = (acceptor.clone(), Arc::clone(&s));
                    tokio::spawn(async move {
                        if let Ok(tls) = acceptor.accept(tcp).await {
                            serve(tls, peer.ip(), s).await;
                        }
                    });
                }
            });
            (Some(addr), fingerprint)
        } else {
            (None, String::new())
        };
        Self {
            http: http_addr,
            https,
            cert_sha256,
            state,
        }
    }

    pub fn counts(&self) -> Counts {
        self.state.counts.lock().unwrap().clone()
    }

    /// The owner changed the password on the camera.
    pub fn set_password(&self, password: &str) {
        *self.state.password.lock().unwrap() = password.to_string();
    }

    /// Lifts every lock (the camera restarted).
    pub fn unlock(&self) {
        self.state.failures.lock().unwrap().clear();
    }

    pub fn stream(&self, id: u32) -> String {
        self.state.streams.lock().unwrap()[&id].clone()
    }

    /// A stream written reads as before `reads` more times.
    pub fn lag_codec(&self, reads: u32) {
        *self.state.codec_lag.lock().unwrap() = reads;
    }

    pub fn moves(&self) -> Vec<(i32, i32)> {
        self.state.moves.lock().unwrap().clone()
    }

    pub fn position(&self) -> (i64, i64) {
        *self.state.position.lock().unwrap()
    }

    pub fn presets(&self) -> BTreeMap<u32, Preset> {
        self.state.presets.lock().unwrap().clone()
    }

    pub fn light(&self) -> String {
        self.state.light.lock().unwrap().clone()
    }

    pub fn mask(&self) -> String {
        self.state.mask.lock().unwrap().clone()
    }

    pub fn triggers_put(&self) -> Vec<String> {
        self.state.triggers_put.lock().unwrap().clone()
    }

    pub fn talk_open(&self) -> bool {
        *self.state.talk_open.lock().unwrap()
    }

    pub fn talk_bytes(&self) -> Vec<u8> {
        self.state.talk_bytes.lock().unwrap().clone()
    }

    /// Sends `xml` (an alert) on every open alert stream.
    pub fn alert(&self, xml: &str) {
        send_alert(&self.state, xml, None);
    }

    /// A person walking past `channel` for `seconds`: motion and a field
    /// detection (human) each second, each followed by a picture, then
    /// both end.
    pub fn person(&self, channel: u32, seconds: u32) {
        person(Arc::clone(&self.state), channel, seconds);
    }

    /// The device drops every alert stream (a reboot, the network).
    pub fn drop_alert_streams(&self) {
        self.state.drop_alerts.send_modify(|n| *n += 1);
    }

    pub fn open_alert_streams(&self) -> usize {
        self.state.alerts.receiver_count()
    }
}

fn send_alert(state: &State, xml: &str, picture: Option<&[u8]>) {
    let mut bytes = part("application/xml; charset=\"UTF-8\"", xml.as_bytes());
    if let Some(jpeg) = picture {
        bytes.extend(part("image/jpeg", jpeg));
    }
    let _ = state.alerts.send(bytes);
}

fn person(state: Arc<State>, channel: u32, seconds: u32) {
    tokio::spawn(async move {
        for _ in 0..seconds.max(1) {
            send_alert(&state, &alert_xml("VMD", true, channel, None), None);
            let jpeg = state.opts.jpeg.clone();
            send_alert(&state, &alert_xml("fielddetection", true, channel, Some("human")), Some(&jpeg));
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        send_alert(&state, &alert_xml("VMD", false, channel, None), None);
        send_alert(&state, &alert_xml("fielddetection", false, channel, None), None);
    });
}

fn tls_acceptor() -> (tokio_rustls::TlsAcceptor, String) {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    let ck = rcgen::generate_simple_self_signed(vec!["localhost".to_string(), "127.0.0.1".to_string()]).unwrap();
    let der = ck.cert.der().clone();
    let fingerprint = hex::encode(Sha256::digest(der.as_ref()));
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der], key)
        .unwrap();
    (tokio_rustls::TlsAcceptor::from(Arc::new(config)), fingerprint)
}

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or(&self.target)
    }

    fn query(&self, key: &str) -> Option<String> {
        let q = self.target.split_once('?')?.1;
        q.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == key).then(|| v.to_string())
        })
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

struct Response {
    status: u16,
    content_type: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn xml(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            content_type: "application/xml",
            headers: Vec::new(),
            body: body.into().into_bytes(),
        }
    }

    fn not_found(path: &str) -> Self {
        Self::xml(404, bad_status(path, 4, "Invalid Operation", "notSupport"))
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Status",
    }
}

async fn read_request<S: AsyncRead + Unpin>(io: &mut S, buf: &mut Vec<u8>) -> Option<Request> {
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match io.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let (method, target) = (first.next()?.to_string(), first.next()?.to_string());
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + len {
        match io.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let body = buf[head_end..head_end + len].to_vec();
    buf.drain(..head_end + len);
    Some(Request {
        method,
        target,
        headers,
        body,
    })
}

async fn write_response<S: AsyncWrite + Unpin>(io: &mut S, r: &Response) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nServer: App-webs/\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n",
        r.status,
        reason(r.status),
        r.content_type,
        r.body.len()
    );
    for (n, v) in &r.headers {
        head.push_str(&format!("{n}: {v}\r\n"));
    }
    head.push_str("\r\n");
    io.write_all(head.as_bytes()).await?;
    io.write_all(&r.body).await?;
    io.flush().await
}

/// Digest parameters of an `Authorization` header.
fn params(header: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let rest = header.split_once(' ').map_or("", |(_, r)| r);
    let mut s = rest;
    while !s.is_empty() {
        let Some((k, after)) = s.split_once('=') else { break };
        let k = k.trim().trim_start_matches(',').trim().to_ascii_lowercase();
        let after = after.trim_start();
        let (v, next) = if let Some(q) = after.strip_prefix('"') {
            let end = q.find('"').unwrap_or(q.len());
            (q[..end].to_string(), q.get(end + 1..).unwrap_or(""))
        } else {
            let end = after.find(',').unwrap_or(after.len());
            (after[..end].trim().to_string(), &after[end..])
        };
        out.insert(k, v);
        s = next.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    }
    out
}

enum Auth {
    Ok,
    Refuse(Response),
}

fn challenge(state: &State, body: String) -> Response {
    let nonce = hex::encode(rand::random::<[u8; 16]>());
    state.nonces.lock().unwrap().insert(nonce.clone());
    let header = match state.opts.login {
        Login::Basic => format!("Basic realm=\"{REALM}\""),
        Login::Digest => format!("Digest qop=\"auth\", realm=\"{REALM}\", nonce=\"{nonce}\", stale=\"FALSE\""),
        Login::DigestSha256 => format!("Digest qop=\"auth\", realm=\"{REALM}\", nonce=\"{nonce}\", algorithm=SHA-256, stale=\"FALSE\""),
    };
    let mut r = Response::xml(401, body);
    r.headers.push(("WWW-Authenticate".into(), header));
    r
}

fn check(state: &State, req: &Request, peer: IpAddr) -> Auth {
    let now = Instant::now();
    let locked = {
        let failures = state.failures.lock().unwrap();
        failures
            .get(&peer)
            .and_then(|(_, until)| *until)
            .filter(|u| *u > now)
            .map(|u| (u - now).as_secs().max(1))
    };
    let Some(header) = req.header("authorization") else {
        let tries = state.opts.lock_after
            - state
                .failures
                .lock()
                .unwrap()
                .get(&peer)
                .map_or(0, |(n, _)| *n)
                .min(state.opts.lock_after);
        return Auth::Refuse(challenge(state, user_check(locked, tries)));
    };
    if let Some(secs) = locked {
        state.counts.lock().unwrap().while_locked += 1;
        return Auth::Refuse(challenge(state, user_check(Some(secs), 0)));
    }
    let password = state.password.lock().unwrap().clone();
    let user = &state.opts.user;
    let good = match state.opts.login {
        Login::Basic => {
            use base64::Engine;
            header
                .strip_prefix("Basic ")
                .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b.trim()).ok())
                .is_some_and(|d| d == format!("{user}:{password}").as_bytes())
        }
        Login::Digest | Login::DigestSha256 => {
            let p = params(header);
            let get = |k: &str| p.get(k).cloned().unwrap_or_default();
            let hash = |s: &str| {
                if state.opts.login == Login::Digest {
                    md5_hex(s)
                } else {
                    sha256_hex(s)
                }
            };
            let nonce = get("nonce");
            if !header.starts_with("Digest ") || !state.nonces.lock().unwrap().contains(&nonce) {
                // A nonce it never gave: stale, not a wrong password.
                let mut r = challenge(state, user_check(None, state.opts.lock_after));
                if let Some(h) = r.headers.first_mut() {
                    h.1 = h.1.replace("stale=\"FALSE\"", "stale=\"TRUE\"");
                }
                return Auth::Refuse(r);
            }
            let ha1 = hash(&format!("{}:{REALM}:{password}", get("username")));
            let ha2 = hash(&format!("{}:{}", req.method, get("uri")));
            let expected = match p.get("qop") {
                Some(q) => hash(&format!("{ha1}:{nonce}:{}:{}:{q}:{ha2}", get("nc"), get("cnonce"))),
                None => hash(&format!("{ha1}:{nonce}:{ha2}")),
            };
            get("username") == *user && get("uri") == req.target && get("response") == expected
        }
    };
    if good {
        state.failures.lock().unwrap().remove(&peer);
        state.counts.lock().unwrap().logged_in += 1;
        return Auth::Ok;
    }
    state.counts.lock().unwrap().wrong_logins += 1;
    let (failures, lock) = {
        let mut f = state.failures.lock().unwrap();
        let entry = f.entry(peer).or_insert((0, None));
        entry.0 += 1;
        if entry.0 >= state.opts.lock_after {
            entry.1 = Some(now + Duration::from_secs(state.opts.lock_secs));
        }
        (entry.0, entry.1.map(|_| state.opts.lock_secs))
    };
    Auth::Refuse(challenge(state, user_check(lock, state.opts.lock_after.saturating_sub(failures))))
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin + Send>(mut io: S, peer: IpAddr, state: Arc<State>) {
    let mut buf = Vec::new();
    while let Some(req) = read_request(&mut io, &mut buf).await {
        let path = req.path().to_string();
        *state
            .counts
            .lock()
            .unwrap()
            .requests
            .entry(format!("{} {path}", req.method))
            .or_default() += 1;
        if path.starts_with("/qa/") {
            let r = qa(&state, &req);
            if write_response(&mut io, &r).await.is_err() {
                return;
            }
            continue;
        }
        if let Auth::Refuse(r) = check(&state, &req, peer) {
            if write_response(&mut io, &r).await.is_err() {
                return;
            }
            continue;
        }
        if req.method == "PUT" && path.ends_with("/audioData") {
            return talk_data(io, &state, &path).await;
        }
        let alert_path = if state.opts.old_alert_path {
            "/Event/notification/alertStream"
        } else {
            "/ISAPI/Event/notification/alertStream"
        };
        if req.method == "GET" && path == alert_path {
            return alert_stream(io, &state).await;
        }
        let r = route(&state, &req);
        if write_response(&mut io, &r).await.is_err() {
            return;
        }
    }
}

async fn talk_data<S: AsyncRead + AsyncWrite + Unpin>(mut io: S, state: &State, path: &str) {
    if !*state.talk_open.lock().unwrap() {
        let _ = write_response(&mut io, &Response::xml(403, bad_status(path, 4, "Invalid Operation", "notOpened"))).await;
        return;
    }
    // A 200 with no body; the connection then carries the audio.
    if io
        .write_all(b"HTTP/1.1 200 OK\r\nServer: App-webs/\r\nContent-Type: application/octet-stream\r\nConnection: keep-alive\r\n\r\n")
        .await
        .is_err()
    {
        return;
    }
    let _ = io.flush().await;
    let mut chunk = [0u8; 1024];
    while let Ok(n) = io.read(&mut chunk).await {
        if n == 0 {
            break;
        }
        state.talk_bytes.lock().unwrap().extend_from_slice(&chunk[..n]);
    }
}

async fn alert_stream<S: AsyncWrite + Unpin>(mut io: S, state: &State) {
    state.counts.lock().unwrap().alert_streams += 1;
    let mut rx = state.alerts.subscribe();
    let mut drops = state.drop_alerts.subscribe();
    drops.borrow_and_update();
    let head = "HTTP/1.1 200 OK\r\nServer: App-webs/\r\nMIME-Version: 1.0\r\nConnection: close\r\nContent-Type: multipart/mixed; boundary=boundary\r\n\r\n";
    if io.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    let mut beat = tokio::time::interval(state.opts.heartbeat);
    loop {
        let bytes = tokio::select! {
            _ = drops.changed() => return,
            _ = beat.tick() => part("application/xml; charset=\"UTF-8\"", alert_xml("videoloss", false, 1, None).as_bytes()),
            got = rx.recv() => match got {
                Ok(b) => b,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            },
        };
        if io.write_all(&bytes).await.is_err() || io.flush().await.is_err() {
            return;
        }
    }
}

/// Unauthenticated controls for the QA script (`POST /qa/…`).
fn qa(state: &Arc<State>, req: &Request) -> Response {
    let channel = req.query("channel").and_then(|c| c.parse().ok()).unwrap_or(1);
    match req.path() {
        "/qa/person" => {
            let seconds = req.query("seconds").and_then(|s| s.parse().ok()).unwrap_or(6);
            person(Arc::clone(state), channel, seconds);
            Response::xml(200, ok_status("/qa/person"))
        }
        "/qa/drop" => {
            state.drop_alerts.send_modify(|n| *n += 1);
            Response::xml(200, ok_status("/qa/drop"))
        }
        "/qa/state" => {
            let presets: Vec<String> = state
                .presets
                .lock()
                .unwrap()
                .iter()
                .map(|(id, p)| format!("{{\"id\":{id},\"name\":\"{}\",\"pan\":{},\"tilt\":{}}}", p.name, p.at.0, p.at.1))
                .collect();
            let c = state.counts.lock().unwrap().clone();
            let (pan, tilt) = *state.position.lock().unwrap();
            let body = format!(
                "{{\"pan\":{pan},\"tilt\":{tilt},\"presets\":[{}],\"wrongLogins\":{},\"loggedIn\":{},\"alertStreams\":{},\"talkBytes\":{}}}",
                presets.join(","),
                c.wrong_logins,
                c.logged_in,
                c.alert_streams,
                state.talk_bytes.lock().unwrap().len()
            );
            Response {
                status: 200,
                content_type: "application/json",
                headers: Vec::new(),
                body: body.into_bytes(),
            }
        }
        p => Response::not_found(p),
    }
}

fn tag(text: &str, name: &str) -> Option<String> {
    let start = text.find(&format!("<{name}>"))? + name.len() + 2;
    let end = text[start..].find(&format!("</{name}>"))? + start;
    Some(text[start..end].to_string())
}

fn presets_xml(state: &State) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PTZPresetList version=\"2.0\" xmlns=\"http://www.isapi.org/ver20/XMLSchema\">\n",
    );
    for (id, p) in state.presets.lock().unwrap().iter() {
        out.push_str(&format!(
            "<PTZPreset><enabled>true</enabled><id>{id}</id><presetName>{}</presetName></PTZPreset>\n",
            p.name.replace('&', "&amp;").replace('<', "&lt;")
        ));
    }
    // A dome's own function preset, always listed.
    out.push_str("<PTZPreset><enabled>true</enabled><id>33</id><presetName>Auto Flip</presetName></PTZPreset>\n</PTZPresetList>\n");
    out
}

fn route(state: &State, req: &Request) -> Response {
    let path = req.path();
    let method = req.method.as_str();
    let nvr = state.opts.kind == Kind::Nvr;
    let ok = || Response::xml(200, ok_status(path));
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (method, parts.as_slice()) {
        ("GET", ["ISAPI", "System", "deviceInfo"]) => Response::xml(200, if nvr { DEVICE_INFO_NVR } else { DEVICE_INFO_CAMERA }),
        ("GET", ["ISAPI", "System", "capabilities"]) if !nvr => Response::xml(200, CAPABILITIES),
        ("GET", ["ISAPI", "Smart", "capabilities"]) if nvr => Response::xml(200, NVR_SMART_CAPS),
        ("GET", ["ISAPI", "Security", "adminAccesses"]) => Response::xml(
            200,
            ADMIN_ACCESSES.replace("<portNo>554</portNo>", &format!("<portNo>{}</portNo>", state.opts.rtsp_port)),
        ),
        ("GET", ["ISAPI", "ContentMgmt", "InputProxy", "channels"]) if nvr => Response::xml(200, INPUT_PROXY),
        ("GET", ["ISAPI", "ContentMgmt", "InputProxy", "channels", "status"]) if nvr => Response::xml(200, INPUT_PROXY_STATUS),
        // A camera's streams under Streaming, an NVR's under its proxy.
        (_, ["ISAPI", "Streaming", "channels", id, rest @ ..])
        | (_, ["ISAPI", "ContentMgmt", "StreamingProxy", "channels", id, rest @ ..])
            if (parts[1] == "Streaming") != nvr || rest == ["picture"] =>
        {
            let Ok(id) = id.parse::<u32>() else {
                return Response::not_found(path);
            };
            if !state.streams.lock().unwrap().contains_key(&id) {
                return Response::not_found(path);
            }
            match (method, rest) {
                ("GET", []) => {
                    // The encoder restarting: what it had before, a few times.
                    if let Some((left, before)) = state.lagging.lock().unwrap().get_mut(&id)
                        && *left > 0
                    {
                        *left -= 1;
                        return Response::xml(200, before.clone());
                    }
                    Response::xml(200, state.streams.lock().unwrap()[&id].clone())
                }
                ("PUT", []) => {
                    let body = req.text();
                    if tag(&body, "videoCodecType").is_none() || !body.contains("<StreamingChannel") {
                        return Response::xml(400, bad_status(path, 5, "Invalid XML Format", "badXmlFormat"));
                    }
                    let before = state.streams.lock().unwrap().insert(id, body).unwrap_or_default();
                    let lag = *state.codec_lag.lock().unwrap();
                    if lag > 0 {
                        state.lagging.lock().unwrap().insert(id, (lag, before));
                    }
                    ok()
                }
                ("GET", ["capabilities"]) => Response::xml(200, STREAM_CAPS.replace(">101<", &format!(">{id}<"))),
                ("GET", ["picture"]) => Response {
                    status: 200,
                    content_type: "image/jpeg",
                    headers: Vec::new(),
                    body: state.opts.jpeg.clone(),
                },
                _ => Response::not_found(path),
            }
        }
        (_, ["ISAPI", "PTZCtrl", "channels", "1", rest @ ..]) if !nvr => ptz(state, req, rest),
        ("GET", ["ISAPI", "System", "TwoWayAudio", "channels"]) if !nvr => Response::xml(200, TWO_WAY_AUDIO),
        ("PUT", ["ISAPI", "System", "TwoWayAudio", "channels", "1", "open"]) if !nvr => {
            let mut open = state.talk_open.lock().unwrap();
            if *open {
                return Response::xml(403, bad_status(path, 2, "Device Busy", "deviceBusy"));
            }
            *open = true;
            Response::xml(
                200,
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><TwoWayAudioSession version=\"2.0\" xmlns=\"http://www.isapi.org/ver20/XMLSchema\"><sessionId>qa-session-1</sessionId></TwoWayAudioSession>",
            )
        }
        ("PUT", ["ISAPI", "System", "TwoWayAudio", "channels", "1", "close"]) if !nvr => {
            *state.talk_open.lock().unwrap() = false;
            ok()
        }
        ("GET", ["ISAPI", "Image", "channels", "1", "supplementLight"]) if !nvr => Response::xml(200, state.light.lock().unwrap().clone()),
        ("PUT", ["ISAPI", "Image", "channels", "1", "supplementLight"]) if !nvr => {
            *state.light.lock().unwrap() = req.text();
            ok()
        }
        ("GET", ["ISAPI", "Image", "channels", "1", "supplementLight", "capabilities"]) if !nvr => Response::xml(200, LIGHT_CAPS),
        ("GET", ["ISAPI", "System", "Video", "inputs", "channels", "1", "privacyMask"]) if !nvr => {
            Response::xml(200, state.mask.lock().unwrap().clone())
        }
        ("PUT", ["ISAPI", "System", "Video", "inputs", "channels", "1", "privacyMask"]) if !nvr => {
            *state.mask.lock().unwrap() = req.text();
            ok()
        }
        ("GET", ["ISAPI", "Event", "triggers"]) => Response::xml(200, TRIGGERS),
        ("PUT", ["ISAPI", "Event", "triggers", _]) => {
            state.triggers_put.lock().unwrap().push(req.text());
            ok()
        }
        _ => Response::not_found(path),
    }
}

fn ptz(state: &State, req: &Request, rest: &[&str]) -> Response {
    let path = req.path();
    let ok = || Response::xml(200, ok_status(path));
    match (req.method.as_str(), rest) {
        ("GET", ["capabilities"]) => Response::xml(200, PTZ_CAPS),
        ("PUT", ["continuous"]) => {
            let body = req.text();
            let pan: i32 = tag(&body, "pan").and_then(|p| p.parse().ok()).unwrap_or(0);
            let tilt: i32 = tag(&body, "tilt").and_then(|p| p.parse().ok()).unwrap_or(0);
            state.moves.lock().unwrap().push((pan, tilt));
            let mut at = state.position.lock().unwrap();
            at.0 += i64::from(pan.signum()) * 50;
            at.1 += i64::from(tilt.signum()) * 10;
            ok()
        }
        ("GET", ["status"]) => {
            let (pan, tilt) = *state.position.lock().unwrap();
            Response::xml(
                200,
                format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?><PTZStatus version=\"2.0\" xmlns=\"http://www.isapi.org/ver20/XMLSchema\"><AbsoluteHigh><elevation>{tilt}</elevation><azimuth>{pan}</azimuth><absoluteZoom>10</absoluteZoom></AbsoluteHigh></PTZStatus>"
                ),
            )
        }
        ("GET", ["presets"]) => Response::xml(200, presets_xml(state)),
        ("PUT", ["presets", id]) => {
            let Ok(id) = id.parse::<u32>() else {
                return Response::not_found(path);
            };
            let body = req.text();
            let Some(name) = tag(&body, "presetName") else {
                return Response::xml(400, bad_status(path, 5, "Invalid XML Format", "badXmlFormat"));
            };
            if tag(&body, "id").as_deref() != Some(&id.to_string()) {
                return Response::xml(400, bad_status(path, 6, "Invalid XML Content", "badParameters"));
            }
            let name = name.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
            let at = *state.position.lock().unwrap();
            state.presets.lock().unwrap().insert(id, Preset { name, at });
            ok()
        }
        ("PUT", ["presets", id, "goto"]) => {
            let Ok(id) = id.parse::<u32>() else {
                return Response::not_found(path);
            };
            let Some(p) = state.presets.lock().unwrap().get(&id).cloned() else {
                return Response::xml(400, bad_status(path, 6, "Invalid XML Content", "presetNotExist"));
            };
            *state.position.lock().unwrap() = p.at;
            ok()
        }
        ("DELETE", ["presets", id]) => {
            let Ok(id) = id.parse::<u32>() else {
                return Response::not_found(path);
            };
            state.presets.lock().unwrap().remove(&id);
            ok()
        }
        _ => Response::not_found(path),
    }
}
