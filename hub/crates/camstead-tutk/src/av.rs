//! The AV layer on a DTLS camera (ported from go2rtc's
//! `pkg/tutk/dtls/conn_dtls.go`, MIT): once IOTC has a session and DTLS
//! runs on its channel 0, the hub logs in (two login packets, `admin` and
//! the ENR), acknowledges what it receives every 100 ms, sends IOCtrl
//! commands (Wyze's `HL` messages) and reads frames ([`crate::frame`]).
//!
//! Talk: after the camera is told to open its speaker (Wyze's K10010 with
//! media type 3), the camera opens DTLS on channel 1 as the client
//! (`TLS_PSK_WITH_AES_128_CBC_SHA256`), the hub answers as the server,
//! answers the camera's login, and sends sound frames there.
//!
//! Messages start with a little-endian magic: `0x2100` the login's answer,
//! `0x7000` and `0x1000` commands, `0x000c` (the protocol version) a
//! counted message, `0x0009` an acknowledgement; anything starting with a
//! media channel (`0x03`, `0x05`, `0x07`) is a frame's packet.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::debug;

use crate::dtls::conn::{self, DtlsReceiver, DtlsSender};
use crate::dtls::{Config, DtlsError, Role, Suite};
use crate::frame::{self, CHANNEL_AUDIO, CHANNEL_IVIDEO, CHANNEL_PVIDEO, PROTO_VERSION, Packet, Reassembler};
use crate::iotc::{self, IotcError, Session, Target};

pub const LOGIN1: u16 = 0x0000;
pub const LOGIN2: u16 = 0x2000;
pub const LOGIN_RES: u16 = 0x2100;
pub const IOCTRL: u16 = 0x7000;
pub const CHANNEL_MSG: u16 = 0x1000;
pub const ACK: u16 = 0x0009;
/// The capabilities the login announces (go2rtc's).
pub const CAPS: u32 = 0x001f_07fb;

/// How long a stream may go without a frame before it's over.
const FRAME_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AvError {
    #[error(transparent)]
    Iotc(#[from] IotcError),
    #[error(transparent)]
    Dtls(#[from] DtlsError),
    #[error("the camera didn't answer the login")]
    Login,
    #[error("the camera didn't answer a command in time")]
    Timeout,
    #[error("the camera sent nothing for {0} s")]
    Silent(u64),
    #[error("the camera has no speaker channel")]
    NoSpeaker,
    #[error("the connection closed")]
    Closed,
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

/// A login packet (`magic` [`LOGIN1`], 570 bytes, flags 1; or [`LOGIN2`],
/// 572 bytes, flags 0, its id one more).
pub fn login(magic: u16, size: usize, flags: u16, id: [u8; 4], enr: &str) -> Vec<u8> {
    let mut b = vec![0u8; size];
    b[..2].copy_from_slice(&magic.to_le_bytes());
    b[2..4].copy_from_slice(&PROTO_VERSION.to_le_bytes());
    b[16..18].copy_from_slice(&((size - 24) as u16).to_le_bytes());
    b[18..20].copy_from_slice(&flags.to_le_bytes());
    b[20..24].copy_from_slice(&id);
    b[24..29].copy_from_slice(b"admin");
    let n = enr.len().min(256);
    b[280..280 + n].copy_from_slice(&enr.as_bytes()[..n]);
    b[540..544].copy_from_slice(&4u32.to_le_bytes());
    b[552..556].copy_from_slice(&CAPS.to_le_bytes());
    b
}

/// What a login packet says: (magic, id, user, password).
pub fn parse_login(b: &[u8]) -> Option<(u16, [u8; 4], String, String)> {
    if b.len() < 556 {
        return None;
    }
    let text = |s: &[u8]| String::from_utf8_lossy(s.split(|c| *c == 0).next().unwrap_or_default()).into_owned();
    Some((u16le(b, 0), b[20..24].try_into().ok()?, text(&b[24..280]), text(&b[280..540])))
}

/// The login's answer (the camera's to the hub, and the hub's to the
/// camera on the talk channel): `checksum` echoes the login's id.
pub fn login_response(checksum: u32, two_way: bool) -> Vec<u8> {
    let mut b = vec![0u8; 60];
    b[..2].copy_from_slice(&LOGIN_RES.to_le_bytes());
    b[2..4].copy_from_slice(&PROTO_VERSION.to_le_bytes());
    b[4] = 0x10;
    b[16..20].copy_from_slice(&0x24u32.to_le_bytes());
    b[20..24].copy_from_slice(&checksum.to_le_bytes());
    b[29] = 0x01;
    b[31] = u8::from(two_way);
    b[36..40].copy_from_slice(&0x04u32.to_le_bytes());
    b[40..44].copy_from_slice(&CAPS.to_le_bytes());
    b[54..56].copy_from_slice(&3u16.to_le_bytes());
    b[56..58].copy_from_slice(&2u16.to_le_bytes());
    b
}

/// An IOCtrl command carrying `payload` (an HL message).
pub fn ioctl(av_seq: u32, seq_cmd: u16, payload: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 40 + payload.len()];
    b[..2].copy_from_slice(&PROTO_VERSION.to_le_bytes());
    b[2..4].copy_from_slice(&PROTO_VERSION.to_le_bytes());
    b[4..8].copy_from_slice(&av_seq.to_le_bytes());
    b[16..18].copy_from_slice(&IOCTRL.to_le_bytes());
    b[18..20].copy_from_slice(&seq_cmd.to_le_bytes());
    b[20..24].copy_from_slice(&1u32.to_le_bytes());
    b[24..28].copy_from_slice(&((payload.len() + 4) as u32).to_le_bytes());
    b[28..32].copy_from_slice(&u32::from(seq_cmd).to_le_bytes());
    b[37] = 0x01;
    b[40..].copy_from_slice(payload);
    b
}

/// An acknowledgement.
pub fn ack(av_seq: u32, rx_start: u16, rx_end: u16, flags: u16, ts: u16) -> Vec<u8> {
    let mut b = vec![0u8; 24];
    b[..2].copy_from_slice(&ACK.to_le_bytes());
    b[2..4].copy_from_slice(&PROTO_VERSION.to_le_bytes());
    b[4..8].copy_from_slice(&av_seq.to_le_bytes());
    b[8..10].copy_from_slice(&rx_start.to_le_bytes());
    b[10..12].copy_from_slice(&rx_end.to_le_bytes());
    b[12..14].copy_from_slice(&flags.to_le_bytes());
    b[16..20].copy_from_slice(&(u32::from(flags) << 16).to_le_bytes());
    b[20..22].copy_from_slice(&ts.to_le_bytes());
    b
}

/// The HL message in a command from the camera (go2rtc's `extractHL`).
pub fn command_hl(data: &[u8]) -> Option<&[u8]> {
    crate::hl::find(data, 32).or_else(|| (data.len() >= 36 && data[16] == 0).then(|| crate::hl::find(data, 36)).flatten())
}

#[derive(Default)]
struct Counters {
    av_seq: u32,
    seq_cmd: u16,
    flags: u16,
    rx_start: u16,
    rx_end: u16,
    rx_init: bool,
}

impl Counters {
    fn new() -> Self {
        Self {
            rx_start: 0xffff,
            rx_end: 0xffff,
            ..Self::default()
        }
    }

    fn ack(&mut self) -> Vec<u8> {
        self.flags = self.flags.wrapping_add(1);
        let ts = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
            & 0xffff) as u16;
        let a = ack(self.av_seq, self.rx_start, self.rx_end, self.flags, ts);
        self.av_seq = self.av_seq.wrapping_add(1);
        if self.rx_init {
            self.rx_start = self.rx_end;
        }
        a
    }

    fn ioctl(&mut self, payload: &[u8]) -> Vec<u8> {
        let m = ioctl(self.av_seq, self.seq_cmd, payload);
        self.av_seq = self.av_seq.wrapping_add(1);
        self.seq_cmd = self.seq_cmd.wrapping_add(1);
        m
    }
}

struct Speaker {
    tx: DtlsSender,
    _rx: DtlsReceiver,
    seq: u32,
    frame_no: u32,
}

/// A logged-in AV connection to a camera.
pub struct Av {
    session: Arc<Session>,
    tx: DtlsSender,
    counters: Arc<Mutex<Counters>>,
    cmds: tokio::sync::Mutex<mpsc::Receiver<Vec<u8>>>,
    frames: tokio::sync::Mutex<mpsc::Receiver<Packet>>,
    two_way: bool,
    psk: [u8; 32],
    speaker: tokio::sync::Mutex<Option<Speaker>>,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Av {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl Av {
    /// IOTC to the camera's address, DTLS on channel 0, and the login, each
    /// within `timeout`.
    pub async fn connect(target: &Target, enr: &str, timeout: Duration) -> Result<Self, AvError> {
        let session = Arc::new(Session::connect(target, timeout).await?);
        let psk = iotc::psk(enr);
        let (out, inbound) = session.channel(0);
        let (tx, mut rx) = conn::connect(
            Config::new(Role::Client, Suite::EcdhePskChacha20, psk.to_vec()),
            out,
            inbound,
            timeout,
        )
        .await?;
        debug!(cc51 = session.cc51(), "tutk: DTLS up");
        let counters = Arc::new(Mutex::new(Counters::new()));
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<Vec<u8>>(64);
        let (frame_tx, frame_rx) = mpsc::channel::<Packet>(256);
        let c = Arc::clone(&counters);
        let reader = tokio::spawn(async move {
            let mut frames = Reassembler::default();
            while let Some(d) = rx.recv().await {
                if d.len() < 2 {
                    continue;
                }
                match u16le(&d, 0) {
                    LOGIN_RES | IOCTRL | CHANNEL_MSG => {
                        let _ = cmd_tx.try_send(d);
                    }
                    PROTO_VERSION => {
                        if d.len() >= 8 {
                            let seq = u16le(&d, 4);
                            let mut c = c.lock().expect("poisoned");
                            c.rx_init = true;
                            if c.rx_end == 0xffff || seq > c.rx_end {
                                c.rx_end = seq;
                            }
                        }
                        let _ = cmd_tx.try_send(d);
                    }
                    ACK => {}
                    _ if matches!(d[0], CHANNEL_AUDIO | CHANNEL_IVIDEO | CHANNEL_PVIDEO) => {
                        if let Some(p) = frames.push(&d)
                            && frame_tx.try_send(p).is_err()
                            && frame_tx.is_closed()
                        {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        });
        // The login: two packets, the second's id one more.
        let id = (iotc::session_id()[..4]).try_into().expect("4 bytes");
        let first = login(LOGIN1, 570, 0x0001, id, enr);
        let mut id2: [u8; 4] = id;
        id2[0] = id2[0].wrapping_add(1);
        let second = login(LOGIN2, 572, 0x0000, id2, enr);
        let deadline = tokio::time::Instant::now() + timeout;
        let mut two_way = None;
        while two_way.is_none() {
            tx.send(first.clone()).await?;
            tokio::time::sleep(Duration::from_millis(10)).await;
            tx.send(second.clone()).await?;
            let until = (tokio::time::Instant::now() + Duration::from_secs(1)).min(deadline);
            while let Ok(Some(d)) = tokio::time::timeout_at(until, cmd_rx.recv()).await {
                if d.len() >= 32 && u16le(&d, 0) == LOGIN_RES {
                    two_way = Some(d[31] == 1);
                    break;
                }
            }
            if two_way.is_none() && tokio::time::Instant::now() >= deadline {
                reader.abort();
                return Err(AvError::Login);
            }
        }
        let a = counters.lock().expect("poisoned").ack();
        tx.send(a).await?;
        let (t, c) = (tx.clone(), Arc::clone(&counters));
        let acks = tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(100));
            loop {
                tick.tick().await;
                let a = c.lock().expect("poisoned").ack();
                if t.send(a).await.is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            session,
            tx,
            counters,
            cmds: tokio::sync::Mutex::new(cmd_rx),
            frames: tokio::sync::Mutex::new(frame_rx),
            two_way: two_way.unwrap_or(false),
            psk,
            speaker: tokio::sync::Mutex::new(None),
            tasks: vec![reader, acks],
        })
    }

    /// Whether the camera's login said it takes sound back.
    pub fn two_way(&self) -> bool {
        self.two_way
    }

    pub fn cc51(&self) -> bool {
        self.session.cc51()
    }

    /// Sends an IOCtrl command (an HL message) without waiting.
    pub async fn send_command(&self, payload: &[u8]) -> Result<(), AvError> {
        let m = self.counters.lock().expect("poisoned").ioctl(payload);
        Ok(self.tx.send(m).await?)
    }

    /// Sends an IOCtrl command, again every second, until the camera
    /// answers one that `matches` (or `timeout`): that answer.
    pub async fn command(&self, payload: &[u8], matches: impl Fn(&[u8]) -> bool, timeout: Duration) -> Result<Vec<u8>, AvError> {
        let m = self.counters.lock().expect("poisoned").ioctl(payload);
        let deadline = tokio::time::Instant::now() + timeout;
        let mut cmds = self.cmds.lock().await;
        loop {
            self.tx.send(m.clone()).await?;
            let until = (tokio::time::Instant::now() + Duration::from_secs(1)).min(deadline);
            loop {
                match tokio::time::timeout_at(until, cmds.recv()).await {
                    Ok(Some(d)) => {
                        let a = self.counters.lock().expect("poisoned").ack();
                        self.tx.send(a).await?;
                        if matches(&d) {
                            return Ok(d);
                        }
                    }
                    Ok(None) => return Err(AvError::Closed),
                    Err(_) => break,
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(AvError::Timeout);
            }
        }
    }

    /// The next whole frame, or an error once the camera has sent nothing
    /// for 10 s.
    pub async fn next_frame(&self) -> Result<Packet, AvError> {
        let mut frames = self.frames.lock().await;
        match tokio::time::timeout(FRAME_WAIT, frames.recv()).await {
            Ok(Some(p)) => Ok(p),
            Ok(None) => Err(AvError::Closed),
            Err(_) => Err(AvError::Silent(FRAME_WAIT.as_secs())),
        }
    }

    /// Opens the speaker channel: `open` (the maker's command to open the
    /// speaker) is sent and answered, then the camera's DTLS client on
    /// channel 1 is answered as the server, then its login.
    pub async fn open_speaker(&self, open: &[u8], answered: impl Fn(&[u8]) -> bool, timeout: Duration) -> Result<(), AvError> {
        if !self.two_way {
            return Err(AvError::NoSpeaker);
        }
        let mut speaker = self.speaker.lock().await;
        if speaker.is_some() {
            return Ok(());
        }
        // Listening before the camera is told, so its hello isn't lost.
        let (out, inbound) = self.session.channel(1);
        self.command(open, answered, timeout).await?;
        let cfg = Config::new(Role::Server, Suite::PskAes128CbcSha256, self.psk.to_vec());
        let (tx, mut rx) = conn::connect(cfg, out, inbound, timeout).await?;
        let req = tokio::time::timeout(timeout, rx.recv())
            .await
            .map_err(|_| AvError::Login)?
            .ok_or(AvError::Closed)?;
        if req.len() < 24 {
            return Err(AvError::Login);
        }
        let checksum = u32::from_le_bytes(req[20..24].try_into().expect("4 bytes"));
        let answer = login_response(checksum, true);
        tx.send(answer.clone()).await?;
        // The camera may ask again: answered again.
        if let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
            tx.send(answer).await?;
        }
        debug!("tutk: the camera's speaker is open");
        *speaker = Some(Speaker {
            tx,
            _rx: rx,
            seq: 0,
            frame_no: 0,
        });
        Ok(())
    }

    /// One frame of sound to the speaker (`timestamp_us` from 0 at the
    /// first).
    pub async fn send_audio(&self, codec_id: u8, rate: u32, stereo: bool, timestamp_us: u32, payload: &[u8]) -> Result<(), AvError> {
        let mut speaker = self.speaker.lock().await;
        let s = speaker.as_mut().ok_or(AvError::NoSpeaker)?;
        s.seq = s.seq.wrapping_add(1);
        s.frame_no = s.frame_no.wrapping_add(1);
        let f = frame::audio_out(s.seq, s.frame_no, timestamp_us, codec_id, rate, stereo, payload);
        Ok(s.tx.send(f).await?)
    }

    /// Closes the speaker channel (`close`: the maker's command, sent
    /// without waiting).
    pub async fn close_speaker(&self, close: Option<&[u8]>) {
        if let Some(c) = close {
            let _ = self.send_command(c).await;
        }
        if let Some(s) = self.speaker.lock().await.take() {
            s.tx.close().await;
        }
    }

    pub async fn close(&self) {
        self.close_speaker(None).await;
        self.tx.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages() {
        let l = login(LOGIN1, 570, 1, [1, 2, 3, 4], "fake-enr");
        assert_eq!(l.len(), 570);
        assert_eq!(parse_login(&l), Some((LOGIN1, [1, 2, 3, 4], "admin".into(), "fake-enr".into())));
        let r = login_response(0x0403_0201, true);
        assert_eq!(
            (u16le(&r, 0), r[31], u32::from_le_bytes(r[20..24].try_into().unwrap())),
            (LOGIN_RES, 1, 0x0403_0201)
        );
        let m = ioctl(5, 2, &crate::hl::message(10000, b"{}"));
        assert_eq!(u16le(&m, 16), IOCTRL);
        assert_eq!(command_hl(&m).and_then(crate::hl::parse), Some((10000, &b"{}"[..])));
        let a = ack(9, 0xffff, 3, 2, 0x1234);
        assert_eq!((u16le(&a, 0), u16le(&a, 10), u16le(&a, 20)), (ACK, 3, 0x1234));
        let mut c = Counters::new();
        c.ack();
        assert_eq!(c.av_seq, 1);
        c.ioctl(b"x");
        assert_eq!((c.av_seq, c.seq_cmd), (2, 1));
    }
}
