//! A fake eufy cloud and station (the `fake` feature): tests and QA only.
//! Shaped from eufy-sdk's code (its `algo_ecdh` requests, login, device
//! list and `get_ciphers`; the P2P lookup, handshake, acks, level-1 and
//! level-2 frames, live starts, video and sound), with made-up ids and
//! keys: nothing here is a real device's, account's or key.
//!
//! The cloud's login key is a test key ([`crate::cloud::TEST_LOGIN_SCALAR`]),
//! which [`crate::Endpoints::local`] encrypts the password for.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes as Body;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use camstead_cloudkeys::VideoCodec;
use p256::SecretKey;
use serde_json::{Value, json};
use tokio::net::UdpSocket;
use tokio::time::Instant;

use crate::cloud::TEST_LOGIN_SCALAR;
use crate::crypto;
use crate::media::{self, VideoHeader};
use crate::p2p::{self, FrameHeader, cmd, data_type, msg};

/// A fake account.
#[derive(Clone)]
pub struct FakeAccount {
    pub email: String,
    pub password: String,
    /// A code check: the code the "email" carries.
    pub code: Option<String>,
}

struct CloudState {
    accounts: Vec<FakeAccount>,
    devices: Mutex<Vec<Value>>,
    ciphers: HashMap<u16, String>,
    keys: Mutex<HashMap<String, String>>,
    /// token → (email, a full session rather than a code check's)
    tokens: Mutex<HashMap<String, (String, bool)>>,
    login_key: SecretKey,
    requests: AtomicUsize,
    logins: AtomicUsize,
    codes_sent: AtomicUsize,
    ciphers_asked: AtomicUsize,
    outage: AtomicBool,
}

/// The fake cloud: one HTTP server for every eufy host.
pub struct FakeCloud {
    addr: SocketAddr,
    state: Arc<CloudState>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeCloud {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeCloud {
    /// Serves on 127.0.0.1 (`port` 0: any).
    pub async fn start(port: u16, accounts: Vec<FakeAccount>, devices: Vec<Value>, ciphers: HashMap<u16, String>) -> std::io::Result<Self> {
        let state = Arc::new(CloudState {
            accounts,
            devices: Mutex::new(devices),
            ciphers,
            keys: Mutex::new(HashMap::new()),
            tokens: Mutex::new(HashMap::new()),
            login_key: SecretKey::from_slice(&TEST_LOGIN_SCALAR).expect("a test key"),
            requests: AtomicUsize::new(0),
            logins: AtomicUsize::new(0),
            codes_sent: AtomicUsize::new(0),
            ciphers_asked: AtomicUsize::new(0),
            outage: AtomicBool::new(false),
        });
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
        let addr = listener.local_addr()?;
        let s = Arc::clone(&state);
        let app = axum::Router::new().fallback(move |uri: Uri, headers: HeaderMap, body: Body| {
            let s = Arc::clone(&s);
            async move { handle(&s, uri, headers, body) }
        });
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self { addr, state, task })
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Every request it took, `/_qa/` included.
    pub fn requests(&self) -> usize {
        self.state.requests.load(Ordering::SeqCst)
    }

    /// Login attempts (`/passport/login`).
    pub fn logins(&self) -> usize {
        self.state.logins.load(Ordering::SeqCst)
    }

    pub fn codes_sent(&self) -> usize {
        self.state.codes_sent.load(Ordering::SeqCst)
    }

    pub fn ciphers_asked(&self) -> usize {
        self.state.ciphers_asked.load(Ordering::SeqCst)
    }

    /// While on, every request answers 503.
    pub fn set_outage(&self, on: bool) {
        self.state.outage.store(on, Ordering::SeqCst);
    }

    /// The tokens it issued (tests look for them in logs).
    pub fn tokens(&self) -> Vec<String> {
        self.state.tokens.lock().expect("poisoned").keys().cloned().collect()
    }

    /// Ends every session: the next call answers 401.
    pub fn expire_tokens(&self) {
        self.state.tokens.lock().expect("poisoned").clear();
    }
}

fn reply(status: StatusCode, v: Value) -> Response {
    (status, [("content-type", "application/json")], v.to_string()).into_response()
}

fn header(h: &HeaderMap, k: &str) -> String {
    h.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
}

fn enc_with(key: &[u8], plain: &[u8]) -> String {
    let iv: [u8; 16] = rand::random();
    let mut out = iv.to_vec();
    out.extend(crypto::cbc_encrypt(key, &iv, plain).expect("CBC"));
    STANDARD.encode(out)
}

fn dec_with(key: &[u8], b64: &str) -> Option<Vec<u8>> {
    let raw = STANDARD.decode(b64.trim()).ok()?;
    if raw.len() < 32 {
        return None;
    }
    crypto::cbc_decrypt(key, raw[..16].try_into().ok()?, &raw[16..]).ok()
}

fn handle(s: &CloudState, uri: Uri, h: HeaderMap, body: Body) -> Response {
    s.requests.fetch_add(1, Ordering::SeqCst);
    let path = uri.path().to_string();
    if path == "/_qa/outage" {
        let on = uri.query().is_some_and(|q| q.contains("on=1"));
        s.outage.store(on, Ordering::SeqCst);
        return reply(StatusCode::OK, json!({"outage": on}));
    }
    if path == "/_qa/stats" {
        return reply(
            StatusCode::OK,
            json!({"requests": s.requests.load(Ordering::SeqCst), "logins": s.logins.load(Ordering::SeqCst),
                   "codesSent": s.codes_sent.load(Ordering::SeqCst), "outage": s.outage.load(Ordering::SeqCst)}),
        );
    }
    if s.outage.load(Ordering::SeqCst) {
        return reply(StatusCode::SERVICE_UNAVAILABLE, json!({"code": 503, "msg": "unavailable"}));
    }
    let text = String::from_utf8_lossy(&body).to_string();
    match path.as_str() {
        "/passport/estimate_domain" => reply(StatusCode::OK, json!({"code": 0, "data": {"domain": "mega-us-pr.eufy.com"}})),
        "/openapi/oauth/key/exchange" => exchange(s, &h, &text, crypto::MEGA_LOCAL_KEY_HEX),
        "/v3/openapi/oauth/key/exchange" => exchange(s, &h, &text, crypto::LIFE_LOCAL_KEY_HEX),
        _ => signed(s, &path, &h, &text),
    }
}

fn exchange(s: &CloudState, h: &HeaderMap, text: &str, local_hex: &str) -> Response {
    let local = hex::decode(local_hex).expect("hex");
    let (ts, once, sig, ident) = (
        header(h, "x-request-ts"),
        header(h, "x-request-once"),
        header(h, "x-signature"),
        header(h, "x-key-ident"),
    );
    let body: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let enc = body.get("client_public_key").and_then(Value::as_str).unwrap_or_default();
    let want = hex::encode(crypto::hmac_sha256(local_hex.as_bytes(), format!("{ts}+{once}+{enc}").as_bytes()));
    if sig != want || ident.is_empty() {
        return reply(StatusCode::FORBIDDEN, json!({"code": 4416, "msg": "signature invalid"}));
    }
    let Some(client_hex) = dec_with(&local, enc) else {
        return reply(StatusCode::BAD_REQUEST, json!({"code": 400, "msg": "bad key"}));
    };
    let client = hex::decode(String::from_utf8_lossy(&client_hex).trim()).unwrap_or_default();
    let ours = crypto::new_ec_key();
    let Ok(shared) = crypto::ecdh(&ours, &client) else {
        return reply(StatusCode::BAD_REQUEST, json!({"code": 400, "msg": "bad key"}));
    };
    s.keys
        .lock()
        .expect("poisoned")
        .insert(ident, hex::encode(shared)[..32].to_string());
    let server = enc_with(&local, hex::encode(crypto::ec_public(&ours)).as_bytes());
    reply(StatusCode::OK, json!({"code": 0, "data": {"server_public_key": server}}))
}

fn signed(s: &CloudState, path: &str, h: &HeaderMap, text: &str) -> Response {
    let ident = header(h, "x-key-ident");
    let Some(share) = s.keys.lock().expect("poisoned").get(&ident).cloned() else {
        return reply(
            StatusCode::from_u16(463).expect("a status"),
            json!({"code": 4404, "msg": "get identity error"}),
        );
    };
    let (ts, once, sig) = (header(h, "x-request-ts"), header(h, "x-request-once"), header(h, "x-signature"));
    let want = hex::encode(crypto::hmac_sha256(share.as_bytes(), format!("{ts}+{once}+{text}").as_bytes()));
    if sig != want {
        return reply(StatusCode::FORBIDDEN, json!({"code": 4416, "msg": "signature invalid"}));
    }
    let aes = hex::decode(&share).expect("hex");
    let Some(plain) = dec_with(&aes, text) else {
        return reply(StatusCode::BAD_REQUEST, json!({"code": 400, "msg": "bad body"}));
    };
    let req: Value = serde_json::from_slice(&plain).unwrap_or(Value::Null);
    let token = header(h, "x-auth-token");
    let ok = |data: Value| {
        reply(
            StatusCode::OK,
            json!({"code": 0, "msg": "success", "data": enc_with(&aes, data.to_string().as_bytes())}),
        )
    };
    let session = s.tokens.lock().expect("poisoned").get(&token).cloned();
    match path {
        "/passport/login" => {
            s.logins.fetch_add(1, Ordering::SeqCst);
            let email = req.get("email").and_then(Value::as_str).unwrap_or_default();
            let Some(account) = s.accounts.iter().find(|a| a.email.eq_ignore_ascii_case(email)) else {
                return reply(StatusCode::OK, json!({"code": 26006, "msg": "account or password error"}));
            };
            let client = req
                .pointer("/client_secret_info/public_key")
                .and_then(Value::as_str)
                .and_then(|k| hex::decode(k).ok())
                .unwrap_or_default();
            let password = crypto::ecdh(&s.login_key, &client).ok().and_then(|shared| {
                let iv: [u8; 16] = shared[..16].try_into().ok()?;
                let raw = STANDARD.decode(req.get("password")?.as_str()?).ok()?;
                crypto::cbc_decrypt(&shared, &iv, &raw).ok()
            });
            if password.as_deref() != Some(account.password.as_bytes()) {
                return reply(StatusCode::OK, json!({"code": 26006, "msg": "account or password error"}));
            }
            let code = req.get("verify_code").and_then(Value::as_str).unwrap_or_default();
            let full = match &account.code {
                None => true,
                Some(_) if code.is_empty() => false,
                Some(want) => {
                    let limited = session.as_ref().is_some_and(|(e, full)| e == &account.email && !full);
                    if code != want || !limited {
                        return reply(StatusCode::OK, json!({"code": 26052, "msg": "verify code error"}));
                    }
                    true
                }
            };
            let token = format!("fake-token-{}", hex::encode(rand::random::<[u8; 12]>()));
            s.tokens
                .lock()
                .expect("poisoned")
                .insert(token.clone(), (account.email.clone(), full));
            ok(json!({
                "user_id": "fake-user-000001",
                "auth_token": token,
                "token_expires_at": 4_102_444_800u64,
                "fa_info": {"info": if full { "" } else { "email" }},
            }))
        }
        "/app/sendmsg/verify_code" => {
            if session.is_none() {
                return reply(StatusCode::UNAUTHORIZED, json!({"code": 26084, "msg": "token error"}));
            }
            s.codes_sent.fetch_add(1, Ordering::SeqCst);
            ok(json!({}))
        }
        _ if !session.is_some_and(|(_, full)| full) => reply(StatusCode::UNAUTHORIZED, json!({"code": 26084, "msg": "token error"})),
        "/app/house/get_house_list" => ok(json!({"house_infos": [{"house_id": "fake-house-1"}]})),
        "/app/house/get_devs_list" => ok(json!({"devices": s.devices.lock().expect("poisoned").clone()})),
        "/v3/app/cipher/get_ciphers" => {
            s.ciphers_asked.fetch_add(1, Ordering::SeqCst);
            let ids: Vec<u64> = req
                .get("cipher_ids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .collect();
            let list: Vec<Value> = ids
                .iter()
                .filter_map(|id| {
                    let key = s.ciphers.get(&u16::try_from(*id).ok()?)?;
                    Some(json!({"cipher_id": id, "ecc_private_key": key}))
                })
                .collect();
            ok(Value::Array(list))
        }
        _ => reply(StatusCode::NOT_FOUND, json!({"code": 404, "msg": "not found"})),
    }
}

/// One camera on a fake station.
#[derive(Clone)]
pub struct FakeCamera {
    pub channel: u8,
    pub codec: VideoCodec,
}

/// A fake station: a camera on its own, or a HomeBase with cameras.
#[derive(Clone)]
pub struct StationConfig {
    pub ip: IpAddr,
    /// Where lookups go (32108 on a real one).
    pub lookup_port: u16,
    pub sn: String,
    pub did: String,
    pub cipher_id: u16,
    /// The cipher's key (the cloud hands its private half out).
    pub ecc: SecretKey,
    pub cameras: Vec<FakeCamera>,
    pub home_base: bool,
    /// Video RSA-wrapped (a camera on its own does; a HomeBase sends it plain).
    pub encrypt_video: bool,
    /// Swap every so many video packets (they arrive out of order).
    pub reorder_every: Option<u32>,
}

/// What a fake station saw.
#[derive(Default)]
pub struct StationStats {
    pub lookups: AtomicUsize,
    pub sessions: AtomicUsize,
    pub level1_starts: AtomicUsize,
    pub level2_starts: AtomicUsize,
    pub keepalives: AtomicUsize,
    pub ends: AtomicUsize,
}

pub struct FakeStation {
    pub lookup: SocketAddr,
    pub stats: Arc<StationStats>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeStation {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Streaming {
    channel: u8,
    codec: VideoCodec,
    modulus: String,
    frame: usize,
    next_video: Instant,
    audio: usize,
    next_audio: Instant,
}

struct Client {
    seq_data: u16,
    seq_video: u16,
    level2: [u8; 32],
    streaming: Option<Streaming>,
    held: Option<Vec<u8>>,
    packets: u32,
}

impl FakeStation {
    pub async fn start(cfg: StationConfig) -> std::io::Result<Self> {
        let lookup = camstead_udp::bind((cfg.ip, cfg.lookup_port)).await?;
        let session = camstead_udp::bind((cfg.ip, 0)).await?;
        let addr = lookup.local_addr()?;
        let stats = Arc::new(StationStats::default());
        let st = Arc::clone(&stats);
        let task = tokio::spawn(async move { run_station(cfg, lookup, session, st).await });
        Ok(Self { lookup: addr, stats, task })
    }
}

fn aac_frames() -> Vec<Vec<u8>> {
    let all = include_bytes!("../../camstead-media/tests/fixtures/tone.aac");
    let mut out = Vec::new();
    let mut rest = &all[..];
    while rest.len() >= 7 {
        let len = (usize::from(rest[3] & 3) << 11) | (usize::from(rest[4]) << 3) | usize::from(rest[5] >> 5);
        if len < 7 || len > rest.len() {
            break;
        }
        out.push(rest[..len].to_vec());
        rest = &rest[len..];
    }
    out
}

fn frame(command: u16, channel: u8, sign_code: u8, body: &[u8]) -> Vec<u8> {
    let mut f = p2p::MAGIC.to_vec();
    f.extend_from_slice(&command.to_le_bytes());
    f.extend_from_slice(&(body.len() as u32).to_le_bytes());
    f.extend_from_slice(&[1, 0, channel, sign_code, 0, 0]);
    f.extend_from_slice(body);
    f
}

async fn run_station(cfg: StationConfig, lookup: UdpSocket, session: UdpSocket, stats: Arc<StationStats>) {
    let did = p2p::did_bytes(&cfg.did).expect("a fake P2P id");
    let level1 = p2p::level1_key(&cfg.sn, &cfg.did).expect("a fake key");
    let patterns: HashMap<u8, Vec<bytes::Bytes>> = cfg
        .cameras
        .iter()
        .map(|c| (c.channel, camstead_cloudkeys::testing::pattern(c.codec)))
        .collect();
    let aac = aac_frames();
    let mut clients: HashMap<SocketAddr, Client> = HashMap::new();
    let mut lbuf = vec![0u8; 2048];
    let mut sbuf = vec![0u8; 65536];
    let mut tick = tokio::time::interval(Duration::from_millis(5));
    loop {
        tokio::select! {
            r = lookup.recv_from(&mut lbuf) => {
                let Ok((n, from)) = r else { return };
                if p2p::kind(&lbuf[..n]) == Some(msg::LOCAL_LOOKUP) {
                    stats.lookups.fetch_add(1, Ordering::SeqCst);
                    let _ = session.send_to(&p2p::packet(msg::LOOKUP_RESP, &[0u8; 16]), from).await;
                }
            }
            r = session.recv_from(&mut sbuf) => {
                let Ok((n, from)) = r else { return };
                let p = sbuf[..n].to_vec();
                match p2p::kind(&p) {
                    Some(msg::CHECK_CAM) if p.len() >= 24 && p[4..24] == did => {
                        let _ = session.send_to(&p2p::packet(msg::CAM_ADDR, &[0u8; 44]), from).await;
                        let _ = session.send_to(&p2p::packet(msg::CAM_ID, &[0u8; 24]), from).await;
                        clients.entry(from).or_insert_with(|| {
                            stats.sessions.fetch_add(1, Ordering::SeqCst);
                            Client { seq_data: 0, seq_video: 0, level2: rand::random(), streaming: None, held: None, packets: 0 }
                        });
                    }
                    Some(msg::PING) => {
                        let _ = session.send_to(&p2p::packet(msg::PONG, &[]), from).await;
                    }
                    Some(msg::END) => {
                        stats.ends.fetch_add(1, Ordering::SeqCst);
                        clients.remove(&from);
                    }
                    Some(msg::DATA) if p.len() >= 8 => {
                        let Some(c) = clients.get_mut(&from) else { continue };
                        let (dt, seq) = (p[5], u16::from_be_bytes([p[6], p[7]]));
                        let _ = session.send_to(&p2p::packet(msg::ACK, &p2p::ack_payload(dt, seq)), from).await;
                        let mut rest = &p[8..];
                        while let Some(h) = FrameHeader::parse(rest) {
                            let end = (p2p::FRAME_HEADER + h.length as usize).min(rest.len());
                            let body = rest[p2p::FRAME_HEADER..end].to_vec();
                            rest = &rest[end..];
                            for out in station_command(&cfg, &level1, c, h, &body, &stats) {
                                let _ = session.send_to(&out, from).await;
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ = tick.tick() => {
                let now = Instant::now();
                for (addr, c) in clients.iter_mut() {
                    for pkt in stream_due(&cfg, c, &patterns, &aac, now) {
                        let _ = session.send_to(&pkt, *addr).await;
                    }
                }
            }
        }
    }
}

/// The station's answers to one command frame.
fn station_command(
    cfg: &StationConfig,
    level1: &[u8; 16],
    c: &mut Client,
    h: FrameHeader,
    body: &[u8],
    stats: &StationStats,
) -> Vec<Vec<u8>> {
    let payload = body;
    let mut out = Vec::new();
    let mut data_packet = |c: &mut Client, f: Vec<u8>| {
        let mut p = vec![0xd1, data_type::DATA];
        p.extend_from_slice(&c.seq_data.to_be_bytes());
        c.seq_data = c.seq_data.wrapping_add(1);
        p.extend_from_slice(&f);
        out.push(p2p::packet(msg::DATA, &p));
    };
    match h.command {
        cmd::GATEWAYINFO => {
            let env = crypto::ecies_wrap(&c.level2, &cfg.ecc.public_key(), false, false);
            let mut gw = cfg.cipher_id.to_le_bytes().to_vec();
            gw.extend_from_slice(&[0, 0]);
            gw.extend_from_slice(&env);
            gw.resize(4 + 129, 0);
            let sealed = p2p::level1_seal(level1, &gw);
            data_packet(c, frame(cmd::GATEWAYINFO, p2p::STATION_CHANNEL, 1, &sealed));
        }
        cmd::CONTROL_PAYLOAD | cmd::SET_PAYLOAD => {
            let sign = h.sign_code;
            let plain = match sign {
                8 => p2p::level2_open(&c.level2, 8, payload),
                1 => p2p::level1_open(level1, payload),
                _ => Some(payload.to_vec()),
            };
            let Some(plain) = plain else { return out };
            let text = String::from_utf8_lossy(&plain).trim_end_matches('\0').to_string();
            let Ok(v) = serde_json::from_str::<Value>(&text) else { return out };
            let (channel, modulus) = if h.command == cmd::CONTROL_PAYLOAD && v["commandType"] == cmd::START_LIVE {
                if cfg.home_base {
                    return out;
                }
                (v.pointer("/data/mChannel").and_then(Value::as_u64), v.pointer("/data/encryptkey"))
            } else if h.command == cmd::SET_PAYLOAD && v["cmd"] == cmd::START_REALTIME_MEDIA && sign == 8 {
                (v.get("mChannel").and_then(Value::as_u64), v.pointer("/payload/key"))
            } else {
                return out;
            };
            let channel = channel.and_then(|c| u8::try_from(c).ok()).unwrap_or(0);
            let Some(camera) = cfg.cameras.iter().find(|cam| cam.channel == channel || !cfg.home_base) else {
                return out;
            };
            if sign == 8 {
                stats.level2_starts.fetch_add(1, Ordering::SeqCst);
            } else {
                stats.level1_starts.fetch_add(1, Ordering::SeqCst);
            }
            // A start already streaming that channel isn't a second stream.
            if c.streaming.as_ref().is_some_and(|s| s.channel == camera.channel) {
                return out;
            }
            c.streaming = Some(Streaming {
                channel: camera.channel,
                codec: camera.codec,
                modulus: modulus.and_then(Value::as_str).unwrap_or_default().to_string(),
                frame: 0,
                next_video: Instant::now(),
                audio: 0,
                next_audio: Instant::now(),
            });
        }
        cmd::STREAM_KEEPALIVE => {
            stats.keepalives.fetch_add(1, Ordering::SeqCst);
        }
        _ => {}
    }
    out
}

/// Video and sound packets due now for one client.
fn stream_due(
    cfg: &StationConfig,
    c: &mut Client,
    patterns: &HashMap<u8, Vec<bytes::Bytes>>,
    aac: &[Vec<u8>],
    now: Instant,
) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let Some(s) = c.streaming.as_mut() else { return Vec::new() };
    if now >= s.next_video
        && let Some(units) = patterns.get(&s.channel)
    {
        s.next_video += Duration::from_millis(1000 / u64::from(camstead_cloudkeys::testing::FPS));
        let au = &units[s.frame % units.len()];
        s.frame += 1;
        let header = VideoHeader {
            length: au.len() as u32,
            keyframe: crate::media::keyframe(s.codec, au),
            sequence: s.frame as u16,
            width: 320,
            height: 180,
            timestamp: s.frame as u32,
        };
        let mut body = header.write().to_vec();
        let sign = if cfg.encrypt_video && au.len() >= 128 && !s.modulus.is_empty() {
            let aes: [u8; 16] = rand::random();
            body.extend(crypto::rsa_wrap(&s.modulus, &aes).unwrap_or_else(|_| vec![0; 128]));
            body.push(0);
            let mut head = au[..128].to_vec();
            crypto::ecb_encrypt(&aes, &mut head).expect("whole blocks");
            body.extend_from_slice(&head);
            body.extend_from_slice(&au[128..]);
            1
        } else {
            body.extend_from_slice(au);
            0
        };
        frames.push(frame(cmd::VIDEO_FRAME, s.channel, sign, &body));
    }
    if now >= s.next_audio && !aac.is_empty() {
        s.next_audio += Duration::from_millis(64);
        let adts = &aac[s.audio % aac.len()];
        s.audio += 1;
        frames.push(frame(cmd::AUDIO_FRAME, s.channel, 0, &media::audio_body(adts, s.channel)));
    }
    // Back to back, cut into packets of at most 1000 bytes.
    let stream: Vec<u8> = frames.concat();
    let mut packets = Vec::new();
    for chunk in stream.chunks(1000) {
        let mut p = vec![0xd1, data_type::VIDEO];
        p.extend_from_slice(&c.seq_video.to_be_bytes());
        c.seq_video = c.seq_video.wrapping_add(1);
        p.extend_from_slice(chunk);
        let pkt = p2p::packet(msg::DATA, &p);
        c.packets += 1;
        match cfg.reorder_every {
            Some(n) if n > 0 && c.packets.is_multiple_of(n) && c.held.is_none() => c.held = Some(pkt),
            _ => {
                packets.push(pkt);
                if let Some(h) = c.held.take() {
                    packets.push(h);
                }
            }
        }
    }
    packets
}

/// A fake account's device records: a camera on its own (`home_base`
/// false) or a HomeBase and its cameras, at `ip`.
pub fn device_records(cfg: &StationConfig) -> Vec<Value> {
    let ip = cfg.ip.to_string();
    if !cfg.home_base {
        return vec![json!({
            "device_sn": cfg.sn, "device_name": "Fake indoor camera", "device_model": "T8410", "device_type": 31,
            "p2p_did": cfg.did, "ip_addr": ip, "main_sw_version": "1.0.0.0-fake",
            "member": {"admin_user_id": "fake-admin-000001"},
        })];
    }
    let mut out = vec![json!({
        "device_sn": cfg.sn, "device_name": "Fake HomeBase", "device_model": "T8010", "device_type": 0,
        "p2p_did": cfg.did, "params": [{"param_type": 1176, "param_value": ip, "update_time": 1}],
        "member": {"admin_user_id": "fake-admin-000001"},
    })];
    for c in &cfg.cameras {
        out.push(json!({
            "device_sn": format!("T8113FAKE{:08}", u32::from(c.channel) + 10),
            "device_name": format!("Fake eufyCam {}", c.channel + 1), "device_model": "T8113", "device_type": 14,
            "parent_sn": cfg.sn, "device_channel": c.channel,
            "params": [{"param_type": 1101, "param_value": "90"}],
            "member": {"admin_user_id": "fake-admin-000001"},
        }));
    }
    out
}

/// A fake station's cipher list for the cloud.
pub fn cipher_list(cfg: &StationConfig) -> HashMap<u16, String> {
    HashMap::from([(cfg.cipher_id, hex::encode(cfg.ecc.to_bytes()))])
}
