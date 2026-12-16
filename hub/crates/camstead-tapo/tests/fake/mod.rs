//! A fake Tapo camera and a fake H200 hub (ADR 0059), shared by
//! `tests/driver.rs` and `examples/fake_tapo.rs`:
//!
//! - the local API over HTTPS with a certificate made for each run: the
//!   plain, secure (`encrypt_type` 3) or TPAP login with the password
//!   checked as the real ones check it, `securePassthrough` with its tag and
//!   sequence numbers, TPAP's AES-128-CCM channel, `multipleRequest` and a
//!   hub's `controlChild`; the replies shaped from pytapo's reading of
//!   them. Too many wrong passwords block logins (`-40404`, `sec_left`).
//! - the stream on its own port: Digest with the password's hash
//!   (`encrypt_type="3"`: SHA-256), the key exchange, MPEG-TS parts
//!   encrypted as go2rtc decrypts them, made from `tests/fixtures`' test
//!   pattern (ffmpeg) with Tapo's stream types; `talk` and the picture now.
//! - a doorbell's press: a UDP packet to the hub's port.
//!
//! Nothing comes from a real device: ids, names and addresses are made up.
#![allow(dead_code)]

pub mod api;
pub mod stream;

#[path = "../../../camstead-onvif/tests/support/fake_onvif.rs"]
pub mod onvif;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_tapo::ts::{Demuxer, stream_type};

/// The fake's TP-Link password.
pub const PASSWORD: &str = "tapo-cloud-pw-QA";

/// How the device takes its login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    Plain,
    Secure,
    Tpap,
}

/// A camera: the device itself, or one behind the hub.
#[derive(Debug, Clone)]
pub struct Camera {
    pub id: String,
    pub name: String,
    pub model: String,
    pub battery: bool,
    pub doorbell: bool,
    pub ptz: bool,
    pub light: bool,
    pub siren: bool,
    pub h265: bool,
}

impl Camera {
    /// A wired pan and tilt camera with a spotlight and a siren.
    pub fn wired() -> Self {
        Self {
            id: "FAKE-TAPO-CAMERA-0001".into(),
            name: "Porch".into(),
            model: "C520WS".into(),
            battery: false,
            doorbell: false,
            ptz: true,
            light: true,
            siren: true,
            h265: false,
        }
    }

    /// A battery camera behind a hub.
    pub fn battery(n: u32) -> Self {
        Self {
            id: format!("FAKE-TAPO-CHILD-{n:04}"),
            name: format!("Garden {n}"),
            model: "C420".into(),
            battery: true,
            doorbell: false,
            ptz: false,
            light: false,
            siren: true,
            h265: false,
        }
    }

    /// A battery doorbell behind a hub.
    pub fn doorbell(n: u32) -> Self {
        Self {
            id: format!("FAKE-TAPO-CHILD-{n:04}"),
            name: "Front door".into(),
            model: "D230".into(),
            battery: true,
            doorbell: true,
            ptz: false,
            light: false,
            siren: false,
            h265: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// The address both servers listen on.
    pub bind: String,
    pub api_port: u16,
    pub stream_port: u16,
    pub password: String,
    pub login: Login,
    /// The stream's challenge asks for SHA-256 (`encrypt_type="3"`).
    pub stream_sha256: bool,
    /// ...and takes only MD5 (firmware pytapo met).
    pub md5_only: bool,
    /// The device itself (a hub's own name and model when `hub` is set).
    pub device: Camera,
    /// A hub, with these cameras behind it.
    pub hub: Option<Vec<Camera>>,
    /// Wrong passwords before logins are blocked, and for how long.
    pub max_failures: u32,
    pub block_secs: u64,
    /// The picture the stream answers for "now".
    pub picture: Vec<u8>,
    /// How long a battery camera takes to wake.
    pub wake: Duration,
    /// Where a doorbell's press goes (the hub's port).
    pub doorbell_port: u16,
}

impl Config {
    pub fn camera() -> Self {
        Self {
            bind: "127.0.0.1".into(),
            api_port: 0,
            stream_port: 0,
            password: PASSWORD.into(),
            login: Login::Secure,
            stream_sha256: true,
            md5_only: false,
            device: Camera::wired(),
            hub: None,
            max_failures: 5,
            block_secs: 1800,
            picture: fake_jpeg(),
            wake: Duration::from_millis(300),
            doorbell_port: 20005,
        }
    }

    /// An H200 with a battery camera and a doorbell.
    pub fn hub() -> Self {
        Self {
            device: Camera {
                id: "FAKE-TAPO-HUB-0001".into(),
                name: "Hub".into(),
                model: "H200".into(),
                battery: false,
                doorbell: false,
                ptz: false,
                light: false,
                siren: true,
                h265: false,
            },
            hub: Some(vec![Camera::battery(1), Camera::doorbell(2)]),
            ..Self::camera()
        }
    }
}

/// Bytes that start and end like a JPEG (tests); QA gives a real one.
pub fn fake_jpeg() -> Vec<u8> {
    let mut v = vec![0xff, 0xd8, 0xff, 0xe0];
    v.extend_from_slice(b"camstead fake tapo picture");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

/// One unit of the fixture's stream, its time from the start (90 kHz).
#[derive(Debug, Clone)]
pub struct Frame {
    pub video: bool,
    pub at: u64,
    pub data: Vec<u8>,
}

/// The fixture's frames, and how long it lasts (it plays in a loop).
#[derive(Debug, Clone)]
pub struct Pattern {
    pub frames: Vec<Frame>,
    pub length: u64,
    pub video_type: u8,
}

impl Pattern {
    pub fn load(h265: bool) -> Self {
        let ts: &[u8] = if h265 {
            include_bytes!("../fixtures/pattern_h265.ts")
        } else {
            include_bytes!("../fixtures/pattern_h264.ts")
        };
        let mut demux = Demuxer::new();
        let mut pes = demux.push(ts);
        pes.extend(demux.flush());
        let video_type = if h265 { stream_type::H265 } else { stream_type::H264 };
        let first = pes
            .iter()
            .filter(|p| p.stream_type == video_type)
            .filter_map(|p| p.decode_time())
            .min()
            .unwrap_or(0);
        let mut frames: Vec<Frame> = pes
            .into_iter()
            .filter(|p| p.stream_type == video_type || p.stream_type == stream_type::PRIVATE)
            .map(|p| Frame {
                video: p.stream_type == video_type,
                at: p.decode_time().unwrap_or(first).saturating_sub(first),
                data: p.data,
            })
            .collect();
        frames.sort_by_key(|f| f.at);
        let last = frames.iter().filter(|f| f.video).map(|f| f.at).max().unwrap_or(0);
        Self {
            frames,
            length: last + 9000,
            video_type,
        }
    }
}

/// Everything the fake keeps and counts; tests read it.
#[derive(Debug, Default)]
pub struct State {
    /// Every login-phase request.
    pub login_requests: u32,
    /// Requests that carried something made from the password (a plain
    /// login, a secure login's proof, a TPAP share, a stream's Digest).
    pub password_tries: u32,
    pub refusals: u32,
    pub failures: u32,
    pub blocked_until: Option<tokio::time::Instant>,
    pub stream_logins: u32,
    pub stream_refusals: u32,
    /// Streams playing now, and ever.
    pub viewers: u32,
    pub previews: u32,
    pub talk_bytes: usize,
    pub talks: u32,
    pub pictures: u32,
    /// By camera id ("" is the device itself).
    pub presets: HashMap<String, Vec<(u32, String)>>,
    pub privacy: HashMap<String, bool>,
    pub light: HashMap<String, bool>,
    pub siren: HashMap<String, bool>,
    pub moves: Vec<(String, i32, i32)>,
    pub calibrations: u32,
    /// (camera id, method) of every request.
    pub calls: Vec<(String, String)>,
    /// How often each battery camera woke (a stream, a picture, a request
    /// through its hub).
    pub wakes: HashMap<String, u32>,
    pub(crate) sessions: HashMap<String, api::Session>,
    pub(crate) pending: Option<api::Pending>,
}

pub struct Shared {
    pub cfg: Mutex<Config>,
    pub state: Mutex<State>,
    pub pattern: Pattern,
    pub pattern265: Pattern,
}

impl Shared {
    pub fn cfg(&self) -> Config {
        self.cfg.lock().unwrap().clone()
    }

    /// The camera `id` names ("": the device).
    pub fn camera(&self, id: &str) -> Option<Camera> {
        let cfg = self.cfg();
        if id.is_empty() || id == cfg.device.id {
            return Some(cfg.device.clone());
        }
        cfg.hub.as_ref()?.iter().find(|c| c.id == id).cloned()
    }

    pub fn blocked(&self) -> Option<u64> {
        let st = self.state.lock().unwrap();
        let until = st.blocked_until?;
        let now = tokio::time::Instant::now();
        (until > now).then(|| (until - now).as_secs().max(1))
    }

    /// A wrong password: counted, and logins blocked after too many.
    pub fn failed(&self) {
        let cfg = self.cfg();
        let mut st = self.state.lock().unwrap();
        st.failures += 1;
        st.refusals += 1;
        if st.failures >= cfg.max_failures {
            st.blocked_until = Some(tokio::time::Instant::now() + Duration::from_secs(cfg.block_secs));
            st.failures = 0;
        }
    }

    pub fn woke(&self, id: &str) {
        if self.camera(id).is_some_and(|c| c.battery) {
            *self.state.lock().unwrap().wakes.entry(id.to_string()).or_default() += 1;
        }
    }
}

/// A running fake device.
pub struct Fake {
    pub api: SocketAddr,
    pub stream: SocketAddr,
    pub shared: Arc<Shared>,
    pub fingerprint: String,
}

impl Fake {
    pub async fn start(cfg: Config) -> Self {
        let shared = Arc::new(Shared {
            cfg: Mutex::new(cfg.clone()),
            state: Mutex::new(State::default()),
            pattern: Pattern::load(false),
            pattern265: Pattern::load(true),
        });
        {
            let mut st = shared.state.lock().unwrap();
            let mut cams = vec![cfg.device.clone()];
            cams.extend(cfg.hub.clone().unwrap_or_default());
            for c in cams {
                let id = if c.id == cfg.device.id { String::new() } else { c.id.clone() };
                if c.ptz {
                    st.presets.insert(id.clone(), vec![(1, "Door".into())]);
                }
                st.privacy.insert(id.clone(), false);
                st.light.insert(id.clone(), false);
                st.siren.insert(id, false);
            }
        }
        let (api, fingerprint) = api::serve(Arc::clone(&shared), &format!("{}:{}", cfg.bind, cfg.api_port)).await;
        let stream = stream::serve(Arc::clone(&shared), &format!("{}:{}", cfg.bind, cfg.stream_port)).await;
        Self {
            api,
            stream,
            shared,
            fingerprint,
        }
    }

    /// The address the hub is given: `host:port` of the local API.
    pub fn host(&self) -> String {
        self.api.to_string()
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared.state.lock().unwrap()
    }

    /// The doorbell's button: a UDP packet from the device's address to the
    /// hub's port (Tapo Control's 20005).
    pub fn ring(&self) {
        let cfg = self.shared.cfg();
        let socket = camstead_udp::bind_std((cfg.bind.as_str(), 0)).unwrap();
        let _ = socket.send_to(b"\x00\x01tapo-doorbell", ("127.0.0.1", cfg.doorbell_port));
    }

    pub fn set_password(&self, password: &str) {
        self.shared.cfg.lock().unwrap().password = password.to_string();
    }
}
