//! A Wyze camera at home (ADR 0082, ADR 0060's keys from the maker's
//! cloud): its TUTK UID, ENR, MAC and address come from the device list the
//! hub already reads ([`keys_of`]); the hub reaches the camera at that
//! address only, over IOTC and DTLS (`camstead-tutk`), and its video and
//! sound stay on the home network. Ported from go2rtc's
//! `pkg/wyze/client.go` (MIT): after the AV login, Wyze's "K" commands in
//! HL messages:
//!
//! - K10000 → K10001: the camera's challenge and its status (1: a fixed
//!   key, 3: the ENR's first 16 bytes, 6: XXTEA twice with both halves);
//! - K10002 → K10003: the answer, a session id, video and sound on; the
//!   camera's info (whether it has sound) in the answer's JSON;
//! - K10056 (K10052 on the doorbells and outdoor cameras' older format):
//!   the resolution (HD, 2K on the 2K models, the floodlight's own) and bit
//!   rate, or 360p for the sub stream;
//! - K10010 → K10011: a channel on or off (type 3 is the speaker).
//!
//! Only cameras the device list marks with DTLS are spoken to (go2rtc's
//! rule): older firmware without it, and Wyze's Gwell-made cameras, stay on
//! Wyze's cloud (ADR 0070).

use std::net::IpAddr;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use camstead_cloudkeys::{FeedError, Unit, UnitSource};
use camstead_tutk::av::{Av, AvError, command_hl};
use camstead_tutk::iotc::{self, IotcError, Target};
use camstead_tutk::units::Units;
use camstead_tutk::{codec, hl, xxtea};
use serde_json::Value;
use tracing::debug;

pub const K_AUTH: u16 = 10000;
pub const K_CHALLENGE: u16 = 10001;
pub const K_CHALLENGE_RESP: u16 = 10002;
pub const K_AUTH_RESULT: u16 = 10003;
pub const K_CONTROL: u16 = 10010;
pub const K_CONTROL_RESP: u16 = 10011;
pub const K_RES_DB: u16 = 10052;
pub const K_RES_DB_RESP: u16 = 10053;
pub const K_RES: u16 = 10056;
pub const K_RES_RESP: u16 = 10057;

pub const MEDIA_VIDEO: u8 = 1;
pub const MEDIA_AUDIO: u8 = 2;
pub const MEDIA_SPEAKER: u8 = 3;

pub const FRAME_1080P: u8 = 0;
pub const FRAME_360P: u8 = 1;
pub const FRAME_2K: u8 = 3;
pub const FRAME_FLOODLIGHT: u8 = 4;
pub const BITRATE_MAX: u16 = 0xf0;
pub const BITRATE_SD: u16 = 0x3c;

/// How long reaching the camera at home may take before the cloud is tried.
pub const REACH: Duration = Duration::from_secs(5);

/// What reaching a camera at home needs, from the device list. Never
/// printed or stored: kept in memory, read again from Wyze.
#[derive(Clone, PartialEq, Eq)]
pub struct LocalKeys {
    pub uid: String,
    pub enr: String,
    pub mac: String,
    pub ip: IpAddr,
}

impl std::fmt::Debug for LocalKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalKeys").field("ip", &self.ip).finish_non_exhaustive()
    }
}

/// An address on the home network: private, link-local or loopback (the
/// tests' fakes). Nothing else is ever reached.
pub fn home_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

/// Models that never speak TUTK: Wyze's Gwell-made cameras and the Pan v4
/// (Agora).
fn never_tutk(model: &str) -> bool {
    model.starts_with("GW_") || model.eq_ignore_ascii_case("HL_PAN4")
}

/// A device's keys for home, when the list says it speaks TUTK with DTLS
/// at a home address (go2rtc reads `enr`, and `p2p_id`, `ip` and `dtls`
/// from `device_params`).
pub fn keys_of(v: &Value) -> Option<LocalKeys> {
    let p = &v["device_params"];
    let one = |x: &Value| x.as_i64() == Some(1) || x.as_str() == Some("1");
    if !one(&p["dtls"]) {
        return None;
    }
    let model = v["product_model"].as_str().unwrap_or_default();
    if never_tutk(model) {
        return None;
    }
    let text = |x: &Value| x.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let uid = text(&p["p2p_id"])?;
    let enr = text(&v["enr"])?;
    let mac = text(&v["mac"])?;
    let ip: IpAddr = text(&p["ip"])?.parse().ok()?;
    if !home_address(ip) || uid.len() > 64 || enr.len() > 256 {
        return None;
    }
    Some(LocalKeys { uid, enr, mac, ip })
}

pub fn k10000() -> Vec<u8> {
    // 137 µ-law, 138 A-law, 140 16-bit PCM: the sound the hub takes.
    hl::message(K_AUTH, br#"{"cameraInfo":{"audioEncoderList":[137,138,140]}}"#)
}

/// K10001's status and challenge.
pub fn parse_k10001(hl_msg: &[u8]) -> Option<(u8, [u8; 16])> {
    let (cmd, payload) = hl::parse(hl_msg)?;
    if cmd != K_CHALLENGE || payload.len() < 17 {
        return None;
    }
    Some((payload[0], payload[1..17].try_into().ok()?))
}

/// The answer to the challenge (go2rtc's `generateChallengeResponse`).
pub fn challenge_response(challenge: &[u8; 16], enr: &str, status: u8) -> [u8; 16] {
    let pad16 = |s: &[u8]| {
        let mut k = [0u8; 16];
        let n = s.len().min(16);
        k[..n].copy_from_slice(&s[..n]);
        k
    };
    let e = enr.as_bytes();
    let (input, key): (Vec<u8>, [u8; 16]) = match status {
        3 => (challenge.to_vec(), pad16(e)),
        6 => {
            let first = if e.len() >= 16 {
                xxtea::decrypt(challenge, &e[..16]).unwrap_or_else(|| challenge.to_vec())
            } else {
                challenge.to_vec()
            };
            let second = if e.len() > 16 {
                pad16(&e[16..e.len().min(32)])
            } else {
                *b"FFFFFFFFFFFFFFFF"
            };
            (first, second)
        }
        _ => (challenge.to_vec(), *b"FFFFFFFFFFFFFFFF"),
    };
    let out = xxtea::decrypt(&input, &key).unwrap_or_default();
    let mut r = [0u8; 16];
    let n = out.len().min(16);
    r[..n].copy_from_slice(&out[..n]);
    r
}

pub fn k10002(response: &[u8; 16], session: [u8; 4], video: bool, audio: bool) -> Vec<u8> {
    let mut p = response.to_vec();
    p.extend_from_slice(&session);
    p.push(u8::from(video));
    p.push(u8::from(audio));
    hl::message(K_CHALLENGE_RESP, &p)
}

pub fn k10010(media: u8, on: bool) -> Vec<u8> {
    hl::message(K_CONTROL, &[media, if on { 1 } else { 2 }])
}

pub fn k10052(frame_size: u8, bitrate: u16) -> Vec<u8> {
    let mut p = bitrate.to_le_bytes().to_vec();
    p.extend_from_slice(&[frame_size + 1, 0, 0, 0]);
    hl::message(K_RES_DB, &p)
}

pub fn k10056(frame_size: u8, bitrate: u16) -> Vec<u8> {
    let mut p = vec![frame_size + 1];
    p.extend_from_slice(&bitrate.to_le_bytes());
    p.extend_from_slice(&[0, 0]);
    hl::message(K_RES, &p)
}

/// The doorbells and outdoor cameras with the older resolution command.
pub fn doorbell_resolution(model: &str) -> bool {
    matches!(model, "WYZEDB3" | "WVOD1" | "HL_WCO2" | "WYZEC1")
}

pub fn is_2k(model: &str) -> bool {
    matches!(model, "HL_CAM3P" | "HL_PANP" | "HL_CAM4" | "HL_DB2" | "HL_CFL2")
}

/// The resolution command for `main` (HD, or the model's best) or the sub
/// stream (360p), and the answer it waits for.
pub fn resolution(model: &str, main: bool) -> (Vec<u8>, u16) {
    let (size, bitrate) = if !main {
        (FRAME_360P, BITRATE_SD)
    } else if model == "HL_CFL2" {
        (FRAME_FLOODLIGHT, BITRATE_MAX)
    } else if is_2k(model) {
        (FRAME_2K, BITRATE_MAX)
    } else {
        (FRAME_1080P, BITRATE_MAX)
    };
    if doorbell_resolution(model) {
        (k10052(size, bitrate), K_RES_DB_RESP)
    } else {
        (k10056(size, bitrate), K_RES_RESP)
    }
}

fn answers(cmd: u16) -> impl Fn(&[u8]) -> bool {
    move |d: &[u8]| command_hl(d).and_then(hl::parse).is_some_and(|(c, _)| c == cmd)
}

/// What failed reaching the camera at home, for the frame source.
pub fn feed_error(e: AvError) -> FeedError {
    match e {
        AvError::Iotc(IotcError::NoAnswer) => FeedError::Camera("it didn't answer at home".into()),
        AvError::Dtls(_) => FeedError::Camera("it refused the keys from Wyze".into()),
        AvError::Login => FeedError::Camera("it refused the login".into()),
        other => FeedError::Camera(other.to_string()),
    }
}

/// A logged-in session with a camera at home.
pub struct Session {
    pub av: Arc<Av>,
    /// The camera said it has sound (K10003).
    pub audio: bool,
}

/// Reaches the camera at `port` (32761 at home), logs in and answers the
/// challenge.
pub async fn connect(keys: &LocalKeys, port: u16, timeout: Duration) -> Result<Session, AvError> {
    let target = Target {
        ip: keys.ip,
        port,
        uid: keys.uid.clone(),
        auth: iotc::auth_key(&keys.enr, &keys.mac),
    };
    let av = Av::connect(&target, &keys.enr, timeout).await?;
    let challenge = av.command(&k10000(), answers(K_CHALLENGE), timeout).await?;
    let (status, c) = command_hl(&challenge).and_then(parse_k10001).ok_or(AvError::Login)?;
    let response = challenge_response(&c, &keys.enr, status);
    let result = av
        .command(&k10002(&response, rand::random(), true, true), answers(K_AUTH_RESULT), timeout)
        .await?;
    let info = command_hl(&result)
        .and_then(hl::parse)
        .and_then(|(_, p)| {
            p.iter()
                .position(|b| *b == b'{')
                .and_then(|i| serde_json::from_slice::<Value>(&p[i..]).ok())
        })
        .unwrap_or(Value::Null);
    if info["connectionRes"].as_str().is_some_and(|r| r != "1") {
        return Err(AvError::Login);
    }
    let audio = info["cameraInfo"]["channelRequestResult"]["audio"]
        .as_str()
        .is_none_or(|a| a == "1");
    debug!(cc51 = av.cc51(), two_way = av.two_way(), audio, "wyze: at home");
    Ok(Session { av: Arc::new(av), audio })
}

/// The sound a camera sends, which its speaker takes back (go2rtc's rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Voice {
    pub codec: u8,
    pub rate: u32,
}

/// What a camera's local sessions share: the newest one (talk joins it)
/// and the sound it sends.
#[derive(Default)]
pub struct Shared {
    pub session: Mutex<Weak<Av>>,
    pub voice: Mutex<Option<Voice>>,
}

/// A stream from a camera at home, as the frame source's feed.
pub struct LocalSource {
    av: Arc<Av>,
    units: Units,
    shared: Arc<Shared>,
}

impl LocalSource {
    pub fn new(session: Session, shared: Arc<Shared>) -> Self {
        *shared.session.lock().expect("poisoned") = Arc::downgrade(&session.av);
        Self {
            av: session.av,
            units: Units::default(),
            shared,
        }
    }

    pub fn av(&self) -> &Arc<Av> {
        &self.av
    }
}

/// A stream nobody reads any more ends the camera's session: without the
/// close the camera keeps sending (awake, a battery camera draining) until
/// its own timeout. Not while talk still holds the session.
impl Drop for LocalSource {
    fn drop(&mut self) {
        if Arc::strong_count(&self.av) > 1 {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
        let av = Arc::clone(&self.av);
        rt.spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(2), av.close()).await;
            // The close leaves before the session's tasks stop with it.
            tokio::time::sleep(Duration::from_millis(200)).await;
        });
    }
}

#[async_trait]
impl UnitSource for LocalSource {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            let p = self.av.next_frame().await.map_err(feed_error)?;
            if p.channel == camstead_tutk::frame::CHANNEL_AUDIO && matches!(p.codec, codec::PCMU | codec::PCMA | codec::PCML) {
                let rate = codec::audio_params(p.flags).0;
                *self.shared.voice.lock().expect("poisoned") = Some(Voice { codec: p.codec, rate });
            }
            if let Some(u) = self.units.convert(&p) {
                return Ok(u);
            }
        }
    }
}

/// Opens `main` or the sub stream of a camera at home.
pub async fn open(keys: &LocalKeys, model: &str, main: bool, port: u16, shared: Arc<Shared>) -> Result<LocalSource, FeedError> {
    let session = connect(keys, port, REACH).await.map_err(feed_error)?;
    let (cmd, answer) = resolution(model, main);
    // As go2rtc: a camera that doesn't confirm still streams.
    if let Err(e) = session.av.command(&cmd, answers(answer), Duration::from_secs(3)).await {
        debug!("wyze: the resolution wasn't confirmed: {e}");
    }
    Ok(LocalSource::new(session, shared))
}

/// Talk through a camera at home: 8 kHz from the hub, in the camera's own
/// sound format (G.711 as is; 16-bit PCM at its rate).
pub struct Talk {
    av: Arc<Av>,
    voice: Voice,
    pending: Vec<i16>,
    sent_us: u64,
    open: bool,
}

impl Talk {
    /// The camera's speaker opened on `av`.
    pub async fn open(av: Arc<Av>, voice: Voice) -> Result<Self, AvError> {
        av.open_speaker(&k10010(MEDIA_SPEAKER, true), answers(K_CONTROL_RESP), Duration::from_secs(5))
            .await?;
        Ok(Self {
            av,
            voice,
            pending: Vec::new(),
            sent_us: 0,
            open: true,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        8000
    }

    /// 8 kHz samples, sent in 20 ms frames.
    pub async fn send(&mut self, samples: &[i16]) -> Result<(), AvError> {
        self.pending.extend_from_slice(samples);
        while self.pending.len() >= 160 {
            let piece: Vec<i16> = self.pending.drain(..160).collect();
            // To the camera's rate: each sample repeated (16 kHz) or as is.
            let factor = (self.voice.rate / 8000).max(1) as usize;
            let up: Vec<i16> = piece.iter().flat_map(|s| std::iter::repeat_n(*s, factor)).collect();
            let payload: Vec<u8> = match self.voice.codec {
                codec::PCMU => up.iter().map(|s| codec::ulaw(*s)).collect(),
                codec::PCMA => up.iter().map(|s| camstead_cloudkeys::sound::alaw(*s)).collect(),
                _ => up.iter().flat_map(|s| s.to_le_bytes()).collect(),
            };
            self.av
                .send_audio(self.voice.codec, self.voice.rate, false, self.sent_us as u32, &payload)
                .await?;
            self.sent_us += 20_000;
        }
        Ok(())
    }

    pub async fn close(&mut self) {
        if self.open {
            self.open = false;
            self.av.close_speaker(Some(&k10010(MEDIA_SPEAKER, false))).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn device(model: &str, ip: &str, dtls: i64) -> Value {
        json!({"mac": "FAKE0000CAM1", "enr": "fake-enr-0001", "product_model": model, "product_type": "Camera",
               "device_params": {"p2p_id": "FAKEUID0000000000001", "ip": ip, "dtls": dtls}})
    }

    #[test]
    fn keys_only_for_dtls_cameras_at_home() {
        let k = keys_of(&device("WYZE_CAKP2JFUS", "192.168.1.20", 1)).unwrap();
        assert_eq!(
            (k.uid.as_str(), k.ip.to_string().as_str()),
            ("FAKEUID0000000000001", "192.168.1.20")
        );
        assert!(
            !format!("{k:?}").contains("fake-enr") && !format!("{k:?}").contains("FAKEUID"),
            "never printed"
        );
        assert!(keys_of(&device("WYZE_CAKP2JFUS", "192.168.1.20", 0)).is_none(), "no DTLS");
        assert!(keys_of(&device("WYZE_CAKP2JFUS", "203.0.113.9", 1)).is_none(), "not at home");
        assert!(keys_of(&device("GW_GC1", "192.168.1.20", 1)).is_none(), "Gwell");
        assert!(keys_of(&device("HL_PAN4", "10.0.0.2", 1)).is_none(), "Agora");
        assert!(keys_of(&device("HL_CAM4", "fe80::1", 1)).is_some());
        let mut none = device("HL_CAM4", "10.0.0.2", 1);
        none["enr"] = json!("");
        assert!(keys_of(&none).is_none());
    }

    #[test]
    fn resolutions_by_model() {
        let (cmd, a) = resolution("HL_CAM4", true);
        assert_eq!(
            (hl::parse(&cmd).unwrap().0, a, hl::parse(&cmd).unwrap().1[0]),
            (K_RES, K_RES_RESP, FRAME_2K + 1)
        );
        let (cmd, a) = resolution("WYZEDB3", true);
        assert_eq!((hl::parse(&cmd).unwrap().0, a), (K_RES_DB, K_RES_DB_RESP));
        assert_eq!(hl::parse(&cmd).unwrap().1[2], FRAME_1080P + 1);
        let (cmd, _) = resolution("HL_CFL2", true);
        assert_eq!(hl::parse(&cmd).unwrap().1[0], FRAME_FLOODLIGHT + 1);
        let (cmd, _) = resolution("WYZE_CAKP2JFUS", false);
        assert_eq!(hl::parse(&cmd).unwrap().1, &[FRAME_360P + 1, 0x3c, 0, 0, 0]);
    }

    #[test]
    fn challenge_answers_by_status() {
        let c: [u8; 16] = *b"0123456789abcdef";
        let enr = "ENR0123456789ABCDEFGHIJKLMNOPQRSTUV";
        assert_eq!(
            challenge_response(&c, enr, 1).to_vec(),
            xxtea::decrypt(&c, b"FFFFFFFFFFFFFFFF").unwrap()
        );
        assert_eq!(
            challenge_response(&c, enr, 3).to_vec(),
            xxtea::decrypt(&c, &enr.as_bytes()[..16]).unwrap()
        );
        let first = xxtea::decrypt(&c, &enr.as_bytes()[..16]).unwrap();
        assert_eq!(
            challenge_response(&c, enr, 6).to_vec(),
            xxtea::decrypt(&first, &enr.as_bytes()[16..32]).unwrap()
        );
        assert_eq!(
            challenge_response(&c, "short", 9),
            challenge_response(&c, "other", 1),
            "unknown: the fixed key"
        );
    }

    #[test]
    fn home_addresses() {
        for ip in [
            "10.1.2.3",
            "172.16.0.1",
            "192.168.0.9",
            "169.254.1.1",
            "127.0.0.1",
            "fd00::5",
            "fe80::9",
        ] {
            assert!(home_address(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "192.0.2.10", "2001:db8::1", "100.64.0.1"] {
            assert!(!home_address(ip.parse().unwrap()), "{ip}");
        }
    }
}
