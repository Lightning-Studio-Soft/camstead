//! A fake HAP camera (feature `fake`) for the tests and QA: the accessory's
//! side of pair-setup (SRP with its setup code, a refused code counted as a
//! try, refusals once paired or after too many tries), pair-verify, the
//! encrypted session, the accessory database (a camera, a doorbell, or a
//! bridge with several cameras), characteristic reads, writes and events,
//! `/resource` pictures, remove-pairing, and streams: SRTP video from
//! ffmpeg's `testsrc2` (the cloudkeys test pattern) and a tone as Opus or
//! G.711, with sender reports, counting the hub's receiver reports and
//! keyframe requests (a stream's first keyframe comes only once asked for).
//! An mDNS responder answers queries sent to it.
//!
//! Written against the same references as the driver (HAP's
//! specification, HAP-python, go2rtc): the QA script also runs HAP-python
//! itself as a second, independent fake.

mod media;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use bytes::BytesMut;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::broadcast;
use tracing::{debug, info};

use crate::accessories::{characteristic as ch, full_type, service as sv};
use crate::crypto::{self, Ephemeral, LongTermKey};
use crate::http::{self, Request};
use crate::mdns;
use crate::pairing::{code, method, tlv};
use crate::secure::{Keys, Opener, Sealer};
use crate::srp;
use crate::stream_config::{AudioChoice, AudioCodec, COMMAND_END, COMMAND_START, Endpoints, Selected, SrtpParams, VideoSize};
use crate::tlv8::{Tlv, TlvBuf};

/// What the fake camera is.
#[derive(Debug, Clone)]
pub struct FakeOptions {
    pub code: String,
    pub id: String,
    pub name: String,
    pub model: String,
    /// 17 camera, 18 doorbell, 2 bridge.
    pub category: u16,
    pub bind: IpAddr,
    /// 0: any free port.
    pub port: u16,
    /// More than one: a bridge with these cameras (aid 2, 3, …).
    pub cameras: usize,
    pub doorbell: bool,
    /// A Speaker service: the hub may talk into its streams.
    pub speaker: bool,
    /// Stream management services per camera.
    pub streams: usize,
    pub sizes: Vec<VideoSize>,
    pub audio: Vec<AudioChoice>,
    /// Failed setup tries before it refuses every pairing.
    pub max_tries: u32,
    /// Where its mDNS responder listens (`None`: no responder). Port 5353
    /// joins the mDNS group on the bind address's interface too, so the
    /// hub finds it by multicast (QA, in a network namespace of its own).
    pub mdns: Option<SocketAddr>,
}

impl Default for FakeOptions {
    fn default() -> Self {
        Self {
            code: "031-45-154".into(),
            id: "0E:12:A7:C3:55:F0".into(),
            name: "Fake Cam".into(),
            model: "Camstead Fake HAP".into(),
            category: mdns::CATEGORY_CAMERA,
            bind: IpAddr::from([127, 0, 0, 1]),
            port: 0,
            cameras: 1,
            doorbell: false,
            speaker: true,
            streams: 2,
            sizes: vec![
                VideoSize {
                    width: 1920,
                    height: 1080,
                    fps: 30,
                },
                VideoSize {
                    width: 1280,
                    height: 720,
                    fps: 30,
                },
                VideoSize {
                    width: 640,
                    height: 360,
                    fps: 30,
                },
                VideoSize {
                    width: 320,
                    height: 240,
                    fps: 15,
                },
            ],
            audio: vec![
                AudioChoice {
                    codec: AudioCodec::AacEld,
                    channels: 1,
                    bitrate_mode: 0,
                    rate: 1,
                },
                AudioChoice {
                    codec: AudioCodec::Opus,
                    channels: 1,
                    bitrate_mode: 0,
                    rate: 1,
                },
            ],
            max_tries: 100,
            mdns: Some(SocketAddr::from(([127, 0, 0, 1], 0))),
        }
    }
}

/// What the fake has seen.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub pair_setups: u64,
    pub wrong_codes: u64,
    pub pair_verifies: u64,
    pub refused_verifies: u64,
    pub controllers: usize,
    pub connections_now: u64,
    pub streams_started: u64,
    pub streams_ended: u64,
    pub streams_now: u64,
    pub frames_sent: u64,
    pub audio_sent: u64,
    /// Sound packets from the hub (talk), as they decrypted.
    pub talk_packets: u64,
    /// What the speaker played: samples at `talk_rate`, and the tone's
    /// cycles in them (rising through ±1000).
    pub talk_samples: u64,
    pub talk_cycles: u64,
    pub talk_rate: u32,
    pub receiver_reports: u64,
    pub keyframe_requests: u64,
    pub snapshots: u64,
    pub subscriptions: u64,
    pub events_sent: u64,
    pub removals: u64,
    pub mdns_answers: u64,
    /// The last stream's size and sound, as the controller asked.
    pub last_size: Option<(u16, u16)>,
    pub last_audio: Option<u8>,
}

/// A characteristic's change, for the connections that subscribed.
#[derive(Debug, Clone)]
struct Change {
    aid: u64,
    iid: u64,
    value: Value,
}

/// iids, the same on every camera accessory.
mod iid {
    pub const INFO: u64 = 1;
    pub const IDENTIFY: u64 = 2;
    pub const MANUFACTURER: u64 = 3;
    pub const MODEL: u64 = 4;
    pub const NAME: u64 = 5;
    pub const SERIAL: u64 = 6;
    pub const FIRMWARE: u64 = 7;
    /// Stream service k: 10 + 10k, its characteristics after it.
    pub const STREAM_BASE: u64 = 10;
    pub const MIC: u64 = 40;
    pub const MUTE: u64 = 41;
    pub const SPEAKER: u64 = 45;
    pub const SPEAKER_MUTE: u64 = 46;
    pub const MOTION: u64 = 50;
    pub const MOTION_DETECTED: u64 = 51;
    pub const DOORBELL: u64 = 60;
    pub const SWITCH_EVENT: u64 = 61;
}

struct StreamSlot {
    /// The controller's endpoints and the accessory's answer.
    setup: Option<(Endpoints, Endpoints, Arc<UdpSocket>, Arc<UdpSocket>)>,
    running: Option<(u64, tokio::task::JoinHandle<()>)>,
}

struct State {
    opts: FakeOptions,
    ltk: LongTermKey,
    stats: Stats,
    tries: u32,
    /// Controllers by pairing id: their long-term key, admin or not.
    controllers: HashMap<String, ([u8; 32], bool)>,
    values: HashMap<(u64, u64), Value>,
    streams: HashMap<(u64, usize), StreamSlot>,
}

pub struct FakeHap {
    state: Arc<Mutex<State>>,
    changes: broadcast::Sender<Change>,
    /// Ask every connection (or one controller's) to close.
    drops: broadcast::Sender<Option<String>>,
    addr: SocketAddr,
    mdns: Option<SocketAddr>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakeHap {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        if let Ok(mut s) = self.state.lock() {
            for slot in s.streams.values_mut() {
                if let Some((_, t)) = slot.running.take() {
                    t.abort();
                }
            }
        }
    }
}

static CONN_IDS: AtomicU64 = AtomicU64::new(1);

impl FakeHap {
    pub async fn start(opts: FakeOptions) -> Self {
        let listener = TcpListener::bind(SocketAddr::new(opts.bind, opts.port))
            .await
            .expect("a port for the fake HAP camera");
        let addr = listener.local_addr().expect("its address");
        let mut values = HashMap::new();
        for aid in camera_aids(&opts) {
            values.insert((aid, iid::MOTION_DETECTED), json!(false));
            values.insert((aid, iid::SWITCH_EVENT), Value::Null);
            values.insert((aid, iid::MUTE), json!(false));
        }
        let state = Arc::new(Mutex::new(State {
            ltk: LongTermKey::from_seed(&LongTermKey::new_seed()),
            stats: Stats::default(),
            tries: 0,
            controllers: HashMap::new(),
            values,
            streams: HashMap::new(),
            opts: opts.clone(),
        }));
        let (changes, _) = broadcast::channel(64);
        let (drops, _) = broadcast::channel(8);
        let mut tasks = Vec::new();
        {
            let (state, changes, drops) = (Arc::clone(&state), changes.clone(), drops.clone());
            tasks.push(tokio::spawn(async move {
                while let Ok((sock, peer)) = listener.accept().await {
                    let (state, changes, drops) = (Arc::clone(&state), changes.clone(), drops.clone());
                    tokio::spawn(async move {
                        let id = CONN_IDS.fetch_add(1, Ordering::Relaxed);
                        state.lock().expect("poisoned").stats.connections_now += 1;
                        let r = serve(sock, peer, id, Arc::clone(&state), changes, drops).await;
                        debug!(%peer, "fake HAP connection ended: {r:?}");
                        let mut s = state.lock().expect("poisoned");
                        s.stats.connections_now -= 1;
                        // HAP: a stream ends with the connection that started it.
                        end_streams_of(&mut s, id);
                    });
                }
            }));
        }
        let mdns_addr = match opts.mdns {
            Some(at) => {
                let sock = responder_socket(at, opts.bind).expect("a port for the fake's mDNS");
                let local = sock.local_addr().expect("its address");
                let state = Arc::clone(&state);
                tasks.push(tokio::spawn(async move {
                    let mut buf = vec![0u8; 2048];
                    while let Ok((n, from)) = sock.recv_from(&mut buf).await {
                        let Some(qid) = mdns::asks_for_hap(&buf[..n]) else { continue };
                        let service = {
                            let mut s = state.lock().expect("poisoned");
                            s.stats.mdns_answers += 1;
                            advertised(&s, addr)
                        };
                        let _ = sock.send_to(&mdns::answer(qid, &service), from).await;
                    }
                }));
                Some(local)
            }
            None => None,
        };
        info!(%addr, mdns = ?mdns_addr, "fake HAP camera listening");
        Self {
            state,
            changes,
            drops,
            addr,
            mdns: mdns_addr,
            tasks,
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn mdns_addr(&self) -> Option<SocketAddr> {
        self.mdns
    }

    pub fn options(&self) -> FakeOptions {
        self.state.lock().expect("poisoned").opts.clone()
    }

    pub fn stats(&self) -> Stats {
        let s = self.state.lock().expect("poisoned");
        let mut st = s.stats.clone();
        st.controllers = s.controllers.len();
        st.streams_now = s.streams.values().filter(|x| x.running.is_some()).count() as u64;
        st
    }

    /// What its mDNS answers say.
    pub fn service(&self) -> mdns::Service {
        advertised(&self.state.lock().expect("poisoned"), self.addr)
    }

    /// Its setup payload (the label's QR code).
    pub fn setup_payload(&self) -> String {
        let o = self.options();
        crate::setup::encode(&o.code, o.category as u8, 2, "CS62").expect("a valid code")
    }

    /// The camera accessories' `aid`s.
    pub fn cameras(&self) -> Vec<u64> {
        camera_aids(&self.options())
    }

    /// Motion starts or stops on camera `aid`.
    pub fn motion(&self, aid: u64, on: bool) {
        self.set(aid, iid::MOTION_DETECTED, json!(on));
    }

    /// The doorbell of camera `aid` is pressed (a single press).
    pub fn ring(&self, aid: u64) {
        self.set(aid, iid::SWITCH_EVENT, json!(0));
    }

    fn set(&self, aid: u64, iid: u64, value: Value) {
        self.state.lock().expect("poisoned").values.insert((aid, iid), value.clone());
        let _ = self.changes.send(Change { aid, iid, value });
    }

    /// Closes every connection (as a reboot would), their streams with them.
    pub fn drop_connections(&self) {
        let _ = self.drops.send(None);
    }

    /// Forgets every controller (a reset).
    pub fn reset(&self) {
        let mut s = self.state.lock().expect("poisoned");
        s.controllers.clear();
        s.tries = 0;
        drop(s);
        let _ = self.drops.send(None);
    }

    /// Whether a controller with this pairing id is paired.
    pub fn knows(&self, controller: &str) -> bool {
        self.state.lock().expect("poisoned").controllers.contains_key(controller)
    }
}

fn camera_aids(o: &FakeOptions) -> Vec<u64> {
    if o.cameras <= 1 {
        vec![1]
    } else {
        (2..2 + o.cameras as u64).collect()
    }
}

fn advertised(s: &State, addr: SocketAddr) -> mdns::Service {
    let o = &s.opts;
    let txt: BTreeMap<String, String> = [
        ("c#", "1".to_string()),
        ("ff", "0".to_string()),
        ("id", o.id.clone()),
        ("md", o.model.clone()),
        ("pv", "1.1".to_string()),
        ("s#", "1".to_string()),
        ("sf", if s.controllers.is_empty() { "1" } else { "0" }.to_string()),
        ("ci", o.category.to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    mdns::Service {
        name: o.name.clone(),
        target: format!("{}.local", o.name.replace(' ', "-")),
        addrs: vec![addr.ip()],
        port: addr.port(),
        txt,
    }
}

fn end_streams_of(s: &mut State, conn: u64) {
    let mut ended = 0;
    for slot in s.streams.values_mut() {
        if slot.running.as_ref().is_some_and(|(c, _)| *c == conn) {
            if let Some((_, t)) = slot.running.take() {
                t.abort();
            }
            ended += 1;
        }
    }
    s.stats.streams_ended += ended;
}

// ---- the database ------------------------------------------------------------

fn chr(t: u32, iid: u64, perms: &[&str], format: &str, value: Value) -> Value {
    json!({ "type": format!("{t:X}"), "iid": iid, "perms": perms, "format": format, "value": value })
}

fn info_service(name: &str, model: &str, serial: &str) -> Value {
    json!({
        "type": full_type(sv::ACCESSORY_INFORMATION),
        "iid": iid::INFO,
        "characteristics": [
            json!({ "type": "14", "iid": iid::IDENTIFY, "perms": ["pw"], "format": "bool" }),
            chr(ch::MANUFACTURER, iid::MANUFACTURER, &["pr"], "string", json!("Camstead")),
            chr(ch::MODEL, iid::MODEL, &["pr"], "string", json!(model)),
            chr(ch::NAME, iid::NAME, &["pr"], "string", json!(name)),
            chr(ch::SERIAL_NUMBER, iid::SERIAL, &["pr"], "string", json!(serial)),
            chr(ch::FIRMWARE_REVISION, iid::FIRMWARE, &["pr"], "string", json!("1.0.0")),
        ],
    })
}

fn status_tlv(running: bool) -> String {
    B64.encode(TlvBuf::new().u8(1, u8::from(running)).build())
}

fn database(s: &State) -> Value {
    let o = &s.opts;
    let mut accessories = Vec::new();
    if o.cameras > 1 {
        accessories.push(json!({ "aid": 1, "services": [info_service(&o.name, &o.model, "FAKE-BRIDGE")] }));
    }
    for (i, aid) in camera_aids(o).into_iter().enumerate() {
        let name = if o.cameras > 1 {
            format!("{} {}", o.name, i + 1)
        } else {
            o.name.clone()
        };
        let mut services = vec![info_service(&name, &o.model, &format!("FAKE-{aid}"))];
        for k in 0..o.streams {
            let base = iid::STREAM_BASE + 10 * k as u64;
            let running = s.streams.get(&(aid, k)).is_some_and(|x| x.running.is_some());
            services.push(json!({
                "type": full_type(sv::RTP_STREAM_MANAGEMENT),
                "iid": base,
                "characteristics": [
                    chr(ch::STREAMING_STATUS, base + 1, &["pr", "ev"], "tlv8", json!(status_tlv(running))),
                    chr(ch::SUPPORTED_VIDEO_CONFIG, base + 2, &["pr"], "tlv8", json!(B64.encode(crate::stream_config::video_offer(&o.sizes)))),
                    chr(ch::SUPPORTED_AUDIO_CONFIG, base + 3, &["pr"], "tlv8", json!(B64.encode(crate::stream_config::audio_offer(&o.audio)))),
                    chr(ch::SUPPORTED_RTP_CONFIG, base + 4, &["pr"], "tlv8", json!(B64.encode(TlvBuf::new().u8(2, 0).build()))),
                    chr(ch::SELECTED_RTP_STREAM_CONFIG, base + 5, &["pr", "pw"], "tlv8", Value::Null),
                    chr(ch::SETUP_ENDPOINTS, base + 6, &["pr", "pw"], "tlv8", Value::Null),
                ],
            }));
        }
        services.push(json!({
            "type": "112", "iid": iid::MIC,
            "characteristics": [chr(0x11a, iid::MUTE, &["pr", "pw", "ev"], "bool", json!(false))],
        }));
        if o.speaker {
            services.push(json!({
                "type": full_type(sv::SPEAKER), "iid": iid::SPEAKER,
                "characteristics": [chr(0x11a, iid::SPEAKER_MUTE, &["pr", "pw", "ev"], "bool", json!(false))],
            }));
        }
        services.push(json!({
            "type": "85", "iid": iid::MOTION,
            "characteristics": [chr(ch::MOTION_DETECTED, iid::MOTION_DETECTED, &["pr", "ev"], "bool",
                s.values.get(&(aid, iid::MOTION_DETECTED)).cloned().unwrap_or(json!(false)))],
        }));
        if o.doorbell {
            services.push(json!({
                "type": full_type(sv::DOORBELL), "iid": iid::DOORBELL,
                "characteristics": [chr(ch::PROGRAMMABLE_SWITCH_EVENT, iid::SWITCH_EVENT, &["pr", "ev"], "uint8", Value::Null)],
            }));
        }
        accessories.push(json!({ "aid": aid, "services": services }));
    }
    json!({ "accessories": accessories })
}

/// The stream service at `iid` of a camera: its index and which
/// characteristic.
fn stream_slot(o: &FakeOptions, iid: u64) -> Option<(usize, u64)> {
    if iid < iid::STREAM_BASE {
        return None;
    }
    let k = ((iid - iid::STREAM_BASE) / 10) as usize;
    (k < o.streams).then_some((k, (iid - iid::STREAM_BASE) % 10))
}

fn read_value(s: &State, aid: u64, iid: u64) -> Option<Value> {
    if !camera_aids(&s.opts).contains(&aid) {
        return (aid == 1 && (iid::MANUFACTURER..=iid::FIRMWARE).contains(&iid)).then(|| json!(""));
    }
    if let Some((k, which)) = stream_slot(&s.opts, iid) {
        let slot = s.streams.get(&(aid, k));
        return Some(match which {
            1 => json!(status_tlv(slot.is_some_and(|x| x.running.is_some()))),
            6 => match slot.and_then(|x| x.setup.as_ref()) {
                Some((_, answer, _, _)) => json!(B64.encode(answer.answer())),
                None => Value::Null,
            },
            2 => json!(B64.encode(crate::stream_config::video_offer(&s.opts.sizes))),
            3 => json!(B64.encode(crate::stream_config::audio_offer(&s.opts.audio))),
            4 => json!(B64.encode(TlvBuf::new().u8(2, 0).build())),
            _ => Value::Null,
        });
    }
    s.values.get(&(aid, iid)).cloned()
}

// ---- the connection --------------------------------------------------------------

enum Phase {
    Plain,
    Secure {
        sealer: Sealer,
        opener: Opener,
        controller: String,
    },
}

struct Conn {
    id: u64,
    peer: SocketAddr,
    local: SocketAddr,
    phase: Phase,
    srp: Option<srp::Server>,
    session_key: Option<[u8; 64]>,
    verify: Option<(Ephemeral, [u8; 32], [u8; 32])>,
    subscribed: HashSet<(u64, u64)>,
}

async fn serve(
    mut sock: TcpStream,
    peer: SocketAddr,
    id: u64,
    state: Arc<Mutex<State>>,
    changes: broadcast::Sender<Change>,
    drops: broadcast::Sender<Option<String>>,
) -> Result<(), String> {
    let mut changes = changes.subscribe();
    let mut drops = drops.subscribe();
    let mut c = Conn {
        id,
        peer,
        local: sock.local_addr().map_err(|e| e.to_string())?,
        phase: Phase::Plain,
        srp: None,
        session_key: None,
        verify: None,
        subscribed: HashSet::new(),
    };
    let mut plain = BytesMut::new();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        tokio::select! {
            n = sock.read(&mut buf) => {
                let n = n.map_err(|e| e.to_string())?;
                if n == 0 {
                    return Ok(());
                }
                match &mut c.phase {
                    Phase::Plain => plain.extend_from_slice(&buf[..n]),
                    Phase::Secure { opener, .. } => {
                        opener.push(&buf[..n]);
                        while let Some(p) = opener.next_frame().map_err(|e| e.to_string())? {
                            plain.extend_from_slice(&p);
                        }
                    }
                }
                while let Some(req) = http::parse_request(&mut plain).map_err(|e| e.to_string())? {
                    let (resp, upgrade) = handle(&mut c, &state, &req);
                    send(&mut sock, &mut c, &resp).await?;
                    if let Some((keys, controller)) = upgrade {
                        let (sealer, opener) = keys.split();
                        c.phase = Phase::Secure { sealer, opener, controller };
                    }
                    if let Phase::Secure { controller, .. } = &c.phase
                        && !state.lock().expect("poisoned").controllers.contains_key(controller)
                    {
                        // Its pairing was just removed: the connection goes.
                        return Ok(());
                    }
                }
            }
            change = changes.recv() => {
                let Ok(change) = change else { continue };
                if c.subscribed.contains(&(change.aid, change.iid)) {
                    let body = serde_json::to_vec(&json!({ "characteristics": [
                        { "aid": change.aid, "iid": change.iid, "value": change.value }
                    ]})).expect("JSON");
                    let ev = http::response(true, 200, Some(http::JSON), &body);
                    send(&mut sock, &mut c, &ev).await?;
                    state.lock().expect("poisoned").stats.events_sent += 1;
                }
            }
            d = drops.recv() => {
                match d {
                    Ok(None) => return Ok(()),
                    Ok(Some(who)) => {
                        if matches!(&c.phase, Phase::Secure { controller, .. } if *controller == who) {
                            return Ok(());
                        }
                    }
                    Err(_) => {}
                }
            }
        }
    }
}

async fn send(sock: &mut TcpStream, c: &mut Conn, bytes: &[u8]) -> Result<(), String> {
    let wire = match &mut c.phase {
        Phase::Plain => bytes.to_vec(),
        Phase::Secure { sealer, .. } => sealer.seal(bytes),
    };
    sock.write_all(&wire).await.map_err(|e| e.to_string())
}

fn tlv_reply(t: Vec<u8>) -> Vec<u8> {
    http::response(false, 200, Some(http::TLV8), &t)
}

fn tlv_error(state: u8, e: u8) -> Vec<u8> {
    tlv_reply(TlvBuf::new().u8(tlv::STATE, state).u8(tlv::ERROR, e).build())
}

fn status(code: u16) -> Vec<u8> {
    http::response(false, code, None, b"")
}

/// One request's answer, and the session's keys when pair-verify finished.
fn handle(c: &mut Conn, state: &Arc<Mutex<State>>, req: &Request) -> (Vec<u8>, Option<(Keys, String)>) {
    let secure = matches!(c.phase, Phase::Secure { .. });
    match (req.method.as_str(), req.path()) {
        ("POST", "/pair-setup") if !secure => (pair_setup(c, state, &req.body), None),
        ("POST", "/pair-verify") if !secure => pair_verify(c, state, &req.body),
        (_, _) if !secure => (http::response(false, 470, Some(http::JSON), br#"{"status":-70401}"#), None),
        ("GET", "/accessories") => {
            let body = serde_json::to_vec(&database(&state.lock().expect("poisoned"))).expect("JSON");
            (http::response(false, 200, Some(http::JSON), &body), None)
        }
        ("GET", "/characteristics") => (get_chars(state, req), None),
        ("PUT", "/characteristics") => (put_chars(c, state, req), None),
        ("POST", "/resource") => {
            state.lock().expect("poisoned").stats.snapshots += 1;
            (http::response(false, 200, Some("image/jpeg"), &tiny_jpeg()), None)
        }
        ("POST", "/pairings") => (pairings(c, state, &req.body), None),
        _ => (status(404), None),
    }
}

fn pair_setup(c: &mut Conn, state: &Arc<Mutex<State>>, body: &[u8]) -> Vec<u8> {
    let Ok(t) = Tlv::decode(body) else { return status(400) };
    let mut s = state.lock().expect("poisoned");
    match t.u8(tlv::STATE) {
        Some(1) => {
            s.stats.pair_setups += 1;
            if !s.controllers.is_empty() {
                return tlv_error(2, code::UNAVAILABLE);
            }
            if s.tries >= s.opts.max_tries {
                return tlv_error(2, code::MAX_TRIES);
            }
            let mut salt = [0u8; 16];
            let mut b = [0u8; 32];
            crypto::random(&mut salt);
            crypto::random(&mut b);
            let server = srp::Server::new(s.opts.code.as_bytes(), &salt, &b);
            let reply = TlvBuf::new()
                .u8(tlv::STATE, 2)
                .put(tlv::SALT, server.salt())
                .put(tlv::PUBLIC_KEY, &server.public())
                .build();
            c.srp = Some(server);
            tlv_reply(reply)
        }
        Some(3) => {
            let (Some(server), Some(a), Some(m1)) = (c.srp.take(), t.get(tlv::PUBLIC_KEY), t.get(tlv::PROOF)) else {
                return tlv_error(4, code::UNKNOWN);
            };
            match server.verify(a, m1).verified {
                Some((m2, key)) => {
                    c.session_key = Some(key);
                    tlv_reply(TlvBuf::new().u8(tlv::STATE, 4).put(tlv::PROOF, &m2).build())
                }
                None => {
                    s.tries += 1;
                    s.stats.wrong_codes += 1;
                    tlv_error(4, code::AUTHENTICATION)
                }
            }
        }
        Some(5) => {
            let (Some(key), Some(sealed)) = (c.session_key.take(), t.get(tlv::ENCRYPTED_DATA)) else {
                return tlv_error(6, code::UNKNOWN);
            };
            let enc = crypto::hkdf(&key, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
            let Some(plain) = crypto::open(&enc, crypto::named_nonce("PS-Msg05"), &[], sealed) else {
                return tlv_error(6, code::AUTHENTICATION);
            };
            let Ok(sub) = Tlv::decode(&plain) else {
                return tlv_error(6, code::UNKNOWN);
            };
            let (Some(id), Some(ltpk), Some(sig)) = (sub.get(tlv::IDENTIFIER), sub.get(tlv::PUBLIC_KEY), sub.get(tlv::SIGNATURE)) else {
                return tlv_error(6, code::UNKNOWN);
            };
            let x = crypto::hkdf(&key, "Pair-Setup-Controller-Sign-Salt", "Pair-Setup-Controller-Sign-Info");
            let mut signed = x.to_vec();
            signed.extend_from_slice(id);
            signed.extend_from_slice(ltpk);
            if !crypto::verify(ltpk, &signed, sig) {
                return tlv_error(6, code::AUTHENTICATION);
            }
            let Ok(ltpk32) = <[u8; 32]>::try_from(ltpk) else {
                return tlv_error(6, code::UNKNOWN);
            };
            s.controllers.insert(String::from_utf8_lossy(id).into_owned(), (ltpk32, true));
            let acc_x = crypto::hkdf(&key, "Pair-Setup-Accessory-Sign-Salt", "Pair-Setup-Accessory-Sign-Info");
            let mut ours = acc_x.to_vec();
            ours.extend_from_slice(s.opts.id.as_bytes());
            ours.extend_from_slice(&s.ltk.public());
            let sub = TlvBuf::new()
                .put(tlv::IDENTIFIER, s.opts.id.as_bytes())
                .put(tlv::PUBLIC_KEY, &s.ltk.public())
                .put(tlv::SIGNATURE, &s.ltk.sign(&ours))
                .build();
            tlv_reply(
                TlvBuf::new()
                    .u8(tlv::STATE, 6)
                    .put(tlv::ENCRYPTED_DATA, &crypto::seal(&enc, crypto::named_nonce("PS-Msg06"), &[], &sub))
                    .build(),
            )
        }
        _ => tlv_error(2, code::UNKNOWN),
    }
}

fn pair_verify(c: &mut Conn, state: &Arc<Mutex<State>>, body: &[u8]) -> (Vec<u8>, Option<(Keys, String)>) {
    let Ok(t) = Tlv::decode(body) else { return (status(400), None) };
    let mut s = state.lock().expect("poisoned");
    match t.u8(tlv::STATE) {
        Some(1) => {
            s.stats.pair_verifies += 1;
            if s.controllers.is_empty() {
                s.stats.refused_verifies += 1;
                return (tlv_error(2, code::AUTHENTICATION), None);
            }
            let Some(ctrl_pub) = t.get(tlv::PUBLIC_KEY).and_then(|k| <[u8; 32]>::try_from(k).ok()) else {
                return (tlv_error(2, code::UNKNOWN), None);
            };
            let eph = Ephemeral::new();
            let Some(shared) = eph.agree(&ctrl_pub) else {
                return (tlv_error(2, code::UNKNOWN), None);
            };
            let mut signed = eph.public().to_vec();
            signed.extend_from_slice(s.opts.id.as_bytes());
            signed.extend_from_slice(&ctrl_pub);
            let sub = TlvBuf::new()
                .put(tlv::IDENTIFIER, s.opts.id.as_bytes())
                .put(tlv::SIGNATURE, &s.ltk.sign(&signed))
                .build();
            let key = crypto::hkdf(&shared, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info");
            let reply = TlvBuf::new()
                .u8(tlv::STATE, 2)
                .put(tlv::PUBLIC_KEY, &eph.public())
                .put(tlv::ENCRYPTED_DATA, &crypto::seal(&key, crypto::named_nonce("PV-Msg02"), &[], &sub))
                .build();
            c.verify = Some((eph, ctrl_pub, shared));
            (tlv_reply(reply), None)
        }
        Some(3) => {
            let Some((eph, ctrl_pub, shared)) = c.verify.take() else {
                return (tlv_error(4, code::UNKNOWN), None);
            };
            let key = crypto::hkdf(&shared, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info");
            let plain = t
                .get(tlv::ENCRYPTED_DATA)
                .and_then(|d| crypto::open(&key, crypto::named_nonce("PV-Msg03"), &[], d));
            let Some(sub) = plain.and_then(|p| Tlv::decode(&p).ok()) else {
                s.stats.refused_verifies += 1;
                return (tlv_error(4, code::AUTHENTICATION), None);
            };
            let (Some(id), Some(sig)) = (sub.get(tlv::IDENTIFIER), sub.get(tlv::SIGNATURE)) else {
                return (tlv_error(4, code::UNKNOWN), None);
            };
            let id = String::from_utf8_lossy(id).into_owned();
            let Some((ltpk, _)) = s.controllers.get(&id).copied() else {
                s.stats.refused_verifies += 1;
                return (tlv_error(4, code::AUTHENTICATION), None);
            };
            let mut signed = ctrl_pub.to_vec();
            signed.extend_from_slice(id.as_bytes());
            signed.extend_from_slice(&eph.public());
            if !crypto::verify(&ltpk, &signed, sig) {
                s.stats.refused_verifies += 1;
                return (tlv_error(4, code::AUTHENTICATION), None);
            }
            (
                tlv_reply(TlvBuf::new().u8(tlv::STATE, 4).build()),
                Some((Keys::accessory(&shared), id)),
            )
        }
        _ => (tlv_error(2, code::UNKNOWN), None),
    }
}

fn pairings(c: &Conn, state: &Arc<Mutex<State>>, body: &[u8]) -> Vec<u8> {
    let Ok(t) = Tlv::decode(body) else { return status(400) };
    let Phase::Secure { controller, .. } = &c.phase else {
        return status(470);
    };
    let mut s = state.lock().expect("poisoned");
    if !s.controllers.get(controller).is_some_and(|(_, admin)| *admin) {
        return tlv_error(2, code::AUTHENTICATION);
    }
    match t.u8(tlv::METHOD) {
        Some(method::REMOVE_PAIRING) => {
            let id = t
                .get(tlv::IDENTIFIER)
                .map(|i| String::from_utf8_lossy(i).into_owned())
                .unwrap_or_default();
            s.controllers.remove(&id);
            s.stats.removals += 1;
            tlv_reply(TlvBuf::new().u8(tlv::STATE, 2).build())
        }
        Some(method::LIST_PAIRINGS) => {
            let mut b = TlvBuf::new().u8(tlv::STATE, 2);
            for (i, (id, (pk, admin))) in s.controllers.iter().enumerate() {
                if i > 0 {
                    b = b.sep();
                }
                b = b
                    .put(tlv::IDENTIFIER, id.as_bytes())
                    .put(tlv::PUBLIC_KEY, pk)
                    .u8(tlv::PERMISSIONS, u8::from(*admin));
            }
            tlv_reply(b.build())
        }
        _ => tlv_error(2, code::UNKNOWN),
    }
}

fn get_chars(state: &Arc<Mutex<State>>, req: &Request) -> Vec<u8> {
    let s = state.lock().expect("poisoned");
    let mut out = Vec::new();
    for id in req.query("id").unwrap_or("").split(',') {
        let Some((a, i)) = id.split_once('.') else { continue };
        let (Ok(aid), Ok(iid)) = (a.parse::<u64>(), i.parse::<u64>()) else {
            continue;
        };
        match read_value(&s, aid, iid) {
            Some(v) => out.push(json!({ "aid": aid, "iid": iid, "value": v })),
            None => out.push(json!({ "aid": aid, "iid": iid, "status": -70409 })),
        }
    }
    let body = serde_json::to_vec(&json!({ "characteristics": out })).expect("JSON");
    http::response(false, 200, Some(http::JSON), &body)
}

fn put_chars(c: &mut Conn, state: &Arc<Mutex<State>>, req: &Request) -> Vec<u8> {
    let Ok(v) = serde_json::from_slice::<Value>(&req.body) else {
        return status(400);
    };
    let mut failed = Vec::new();
    for item in v["characteristics"].as_array().cloned().unwrap_or_default() {
        let (Some(aid), Some(iid)) = (item["aid"].as_u64(), item["iid"].as_u64()) else {
            continue;
        };
        if let Some(ev) = item["ev"].as_bool() {
            if ev {
                c.subscribed.insert((aid, iid));
                state.lock().expect("poisoned").stats.subscriptions += 1;
            } else {
                c.subscribed.remove(&(aid, iid));
            }
            continue;
        }
        let Some(raw) = item["value"].as_str().and_then(|s| B64.decode(s).ok()) else {
            continue;
        };
        // The guard ends here: the handlers lock the state themselves.
        let slot = stream_slot(&state.lock().expect("poisoned").opts, iid);
        let ok = match slot {
            Some((k, 6)) => setup_endpoints(c, state, aid, k, &raw),
            Some((k, 5)) => select(c, state, aid, k, &raw),
            _ => false,
        };
        if !ok {
            failed.push(json!({ "aid": aid, "iid": iid, "status": -70410 }));
        }
    }
    if failed.is_empty() {
        status(204)
    } else {
        let body = serde_json::to_vec(&json!({ "characteristics": failed })).expect("JSON");
        http::response(false, 207, Some(http::JSON), &body)
    }
}

fn random_params(suite: u8) -> SrtpParams {
    let mut key = vec![0u8; 16];
    let mut salt = vec![0u8; 14];
    crypto::random(&mut key);
    crypto::random(&mut salt);
    SrtpParams { suite, key, salt }
}

fn setup_endpoints(c: &Conn, state: &Arc<Mutex<State>>, aid: u64, k: usize, raw: &[u8]) -> bool {
    let Ok(req) = Endpoints::parse(raw) else { return false };
    let bind = c.local.ip();
    // Its own ports: it sends from them and hears the hub's reports there.
    let (Ok(v), Ok(a)) = (camstead_udp::bind_std((bind, 0)), camstead_udp::bind_std((bind, 0))) else {
        return false;
    };
    let _ = (v.set_nonblocking(true), a.set_nonblocking(true));
    let (Ok(v), Ok(a)) = (camstead_udp::from_std(v), camstead_udp::from_std(a)) else {
        return false;
    };
    let mut ssrc = [0u8; 8];
    crypto::random(&mut ssrc);
    let answer = Endpoints {
        session: req.session,
        status: 0,
        address: bind,
        video_port: v.local_addr().map(|x| x.port()).unwrap_or(0),
        audio_port: a.local_addr().map(|x| x.port()).unwrap_or(0),
        video_srtp: random_params(req.video_srtp.suite),
        audio_srtp: random_params(req.audio_srtp.suite),
        video_ssrc: Some(u32::from_be_bytes([ssrc[0], ssrc[1], ssrc[2], ssrc[3]])),
        audio_ssrc: Some(u32::from_be_bytes([ssrc[4], ssrc[5], ssrc[6], ssrc[7]])),
    };
    let _ = c.peer;
    let mut s = state.lock().expect("poisoned");
    let slot = s.streams.entry((aid, k)).or_insert(StreamSlot {
        setup: None,
        running: None,
    });
    slot.setup = Some((req, answer, Arc::new(v), Arc::new(a)));
    true
}

fn select(c: &Conn, state: &Arc<Mutex<State>>, aid: u64, k: usize, raw: &[u8]) -> bool {
    let Ok(sel) = Selected::parse(raw) else { return false };
    let mut s = state.lock().expect("poisoned");
    let changed = Arc::clone(state);
    let Some(slot) = s.streams.get_mut(&(aid, k)) else { return false };
    let Some((ctrl, answer, vs, as_)) = slot.setup.clone() else {
        return false;
    };
    if ctrl.session != sel.session {
        return false;
    }
    match sel.command {
        COMMAND_START => {
            if let Some((_, t)) = slot.running.take() {
                t.abort();
            }
            let task = tokio::spawn(media::send(media::Session {
                selected: sel.clone(),
                controller: ctrl,
                accessory: answer,
                video: vs,
                audio: as_,
                state: changed,
            }));
            slot.running = Some((c.id, task));
            s.stats.streams_started += 1;
            s.stats.last_size = sel.video.as_ref().map(|v| (v.size.width, v.size.height));
            s.stats.last_audio = sel.audio.as_ref().map(|a| a.choice.codec.as_u8());
            true
        }
        COMMAND_END => {
            if let Some((_, t)) = slot.running.take() {
                t.abort();
                s.stats.streams_ended += 1;
            }
            true
        }
        _ => true,
    }
}

/// A small JPEG (markers only; nothing decodes it).
pub fn tiny_jpeg() -> Vec<u8> {
    vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
    ]
}

fn count(state: &Arc<Mutex<State>>, f: impl FnOnce(&mut Stats)) {
    if let Ok(mut s) = state.lock() {
        f(&mut s.stats);
    }
}

/// The responder's socket: `at`, or on 5353 the mDNS group on `iface`
/// (shared with other responders).
fn responder_socket(at: SocketAddr, iface: IpAddr) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    if at.port() != 5353 {
        let s = camstead_udp::bind_std(at)?;
        s.set_nonblocking(true)?;
        return camstead_udp::from_std(s);
    }
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    s.bind(&SocketAddr::from(([0, 0, 0, 0], 5353)).into())?;
    let IpAddr::V4(v4) = iface else {
        return Err(std::io::Error::other("an IPv4 address for the mDNS group"));
    };
    s.join_multicast_v4(&std::net::Ipv4Addr::new(224, 0, 0, 251), &v4)?;
    s.set_nonblocking(true)?;
    camstead_udp::from_std(s.into())
}
