//! IOTC, TUTK's session layer, as the DTLS cameras speak it (ported from
//! go2rtc's `pkg/tutk/dtls/conn_dtls.go`, MIT), to the camera's own
//! address on the home network and nowhere else.
//!
//! Two forms, tried at once, and the camera answers one:
//!
//! - **Plain** (TransCode): a discovery (`0x0601`, the UID and the auth key
//!   from the ENR and the MAC), the camera's answer (`0x0602`), a session
//!   request (`0x0402`, `0x0404`); then data (`0x0407` out, `0x0408` in)
//!   carries DTLS for channel 0 (the hub is the DTLS client) and channel 1
//!   (the talk channel, the camera is the client). Every packet goes
//!   through [`crate::transcode::encode_blob`]. The camera's keepalives
//!   (`0x0428`) are answered (`0x0427`).
//! - **CC51** (newer Wyze firmware, go2rtc's "HMAC-SHA1"): `51 cc` packets,
//!   a discovery with a ticket, DTLS in `0x1502` packets, keepalives
//!   `0x1202`; each packet ends with HMAC-SHA1 over its header, keyed with
//!   the UID and the auth key. No TransCode.
//!
//! The session id is eight bytes of the clock (go2rtc's), or the camera's
//! (CC51).

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use aws_lc_rs::hmac;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::debug;

use crate::dtls::conn::Datagrams;
use crate::transcode;

pub const DISCO_REQ: u16 = 0x0601;
pub const DISCO_RES: u16 = 0x0602;
pub const SESSION_REQ: u16 = 0x0402;
pub const SESSION_RES: u16 = 0x0404;
pub const DATA_TX: u16 = 0x0407;
pub const DATA_RX: u16 = 0x0408;
pub const KEEPALIVE_REQ: u16 = 0x0427;
pub const KEEPALIVE_RES: u16 = 0x0428;

pub const CC51_MAGIC: [u8; 2] = [0x51, 0xcc];
pub const CC51_DISCO: u16 = 0x1002;
pub const CC51_KEEPALIVE: u16 = 0x1202;
pub const CC51_DTLS: u16 = 0x1502;
pub const CC51_PACKET: usize = 52;
pub const CC51_HEADER: usize = 28;
pub const CC51_AUTH: usize = 20;
pub const CC51_KEEPALIVE_SIZE: usize = 48;

/// The SDK versions go2rtc announces: 4.2.1.1 (plain), 4.3.8.0 (CC51).
const SDK_42: [u8; 4] = [0x01, 0x01, 0x02, 0x04];
const SDK_43: [u8; 4] = [0x00, 0x08, 0x03, 0x04];

const DISCO_BODY: usize = 72;
const SESSION_BODY: usize = 36;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IotcError {
    #[error("the camera didn't answer on the home network")]
    NoAnswer,
    #[error("{0}")]
    Io(String),
    #[error("the session closed")]
    Closed,
}

fn io(e: std::io::Error) -> IotcError {
    IotcError::Io(e.to_string())
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

/// The auth key a camera checks in the discovery (go2rtc's
/// `CalculateAuthKey`): the first six bytes of SHA-256(ENR ‖ MAC in upper
/// case), base64 with `+`, `/` and `=` written `Z`, `9` and `A`.
pub fn auth_key(enr: &str, mac: &str) -> String {
    use base64::Engine as _;
    let mut data = enr.as_bytes().to_vec();
    data.extend_from_slice(mac.to_uppercase().as_bytes());
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &data);
    base64::engine::general_purpose::STANDARD
        .encode(&hash.as_ref()[..6])
        .replace('+', "Z")
        .replace('/', "9")
        .replace('=', "A")
}

/// The DTLS PSK from the ENR (go2rtc's `DerivePSK`): SHA-256 of the ENR,
/// cut at its first zero byte and padded with zeros to 32 bytes, as the
/// SDK reads it as a C string.
pub fn psk(enr: &str) -> [u8; 32] {
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, enr.as_bytes());
    let h = hash.as_ref();
    let n = h.iter().position(|b| *b == 0).unwrap_or(32);
    let mut out = [0u8; 32];
    out[..n].copy_from_slice(&h[..n]);
    out
}

/// A session id from the clock, as go2rtc makes it.
pub fn session_id() -> [u8; 8] {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    nanos.to_le_bytes()
}

// ---------------------------------------------------------------- packets

/// The plain discovery (`stage` 1 with the auth key, then 2).
pub fn disco(uid: &str, sid: &[u8; 8], stage: u8, auth: &str) -> Vec<u8> {
    let mut b = vec![0u8; 16 + DISCO_BODY];
    b[..4].copy_from_slice(&[0x04, 0x02, 0x1a, 0x02]);
    b[4..6].copy_from_slice(&(DISCO_BODY as u16).to_le_bytes());
    b[8..10].copy_from_slice(&DISCO_REQ.to_le_bytes());
    b[10..12].copy_from_slice(&0x0021u16.to_le_bytes());
    let body = &mut b[16..];
    let n = uid.len().min(20);
    body[..n].copy_from_slice(&uid.as_bytes()[..n]);
    body[36..40].copy_from_slice(&SDK_42);
    body[40..48].copy_from_slice(sid);
    body[48] = stage;
    if stage == 1 {
        let n = auth.len().min(DISCO_BODY - 58);
        body[58..58 + n].copy_from_slice(&auth.as_bytes()[..n]);
    }
    b
}

/// What a discovery carries: (UID, session id, stage, auth key).
pub fn parse_disco(b: &[u8]) -> Option<(String, [u8; 8], u8, String)> {
    if b.len() < 16 + DISCO_BODY || u16le(b, 8) != DISCO_REQ {
        return None;
    }
    let body = &b[16..];
    let text = |s: &[u8]| String::from_utf8_lossy(s.split(|c| *c == 0).next().unwrap_or_default()).into_owned();
    Some((
        text(&body[..20]),
        body[40..48].try_into().ok()?,
        body[48],
        text(&body[58..DISCO_BODY]),
    ))
}

/// The session request.
pub fn session(uid: &str, sid: &[u8; 8], now_secs: u32) -> Vec<u8> {
    let mut b = vec![0u8; 16 + SESSION_BODY];
    b[..4].copy_from_slice(&[0x04, 0x02, 0x1a, 0x02]);
    b[4..6].copy_from_slice(&(SESSION_BODY as u16).to_le_bytes());
    b[8..10].copy_from_slice(&SESSION_REQ.to_le_bytes());
    b[10..12].copy_from_slice(&0x0033u16.to_le_bytes());
    let body = &mut b[16..];
    let n = uid.len().min(20);
    body[..n].copy_from_slice(&uid.as_bytes()[..n]);
    body[20..28].copy_from_slice(sid);
    body[32..36].copy_from_slice(&now_secs.to_le_bytes());
    b
}

/// A data packet on `channel` (`cmd`: [`DATA_TX`] from the hub,
/// [`DATA_RX`] from the camera).
pub fn data(cmd: u16, seq: u16, sid: &[u8; 8], channel: u8, payload: &[u8]) -> Vec<u8> {
    let body = 12 + payload.len();
    let mut b = vec![0u8; 16 + body];
    b[..4].copy_from_slice(&[0x04, 0x02, 0x1a, 0x0b]);
    b[4..6].copy_from_slice(&(body as u16).to_le_bytes());
    b[6..8].copy_from_slice(&seq.to_le_bytes());
    b[8..10].copy_from_slice(&cmd.to_le_bytes());
    b[10..12].copy_from_slice(&0x0021u16.to_le_bytes());
    b[12..14].copy_from_slice(&sid[..2]);
    b[14] = channel;
    b[15] = 0x01;
    b[16..20].copy_from_slice(&0x0000_000cu32.to_le_bytes());
    b[20..28].copy_from_slice(sid);
    b[28..].copy_from_slice(payload);
    b
}

/// The hub's answer to a camera's keepalive: its 8 bytes back.
pub fn keepalive(cmd: u16, echo: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 24];
    b[..4].copy_from_slice(&[0x04, 0x02, 0x1a, 0x0a]);
    b[4..6].copy_from_slice(&8u16.to_le_bytes());
    b[8..10].copy_from_slice(&cmd.to_le_bytes());
    b[10..12].copy_from_slice(&0x0021u16.to_le_bytes());
    let n = echo.len().min(8);
    b[16..16 + n].copy_from_slice(&echo[..n]);
    b
}

/// HMAC-SHA1 over `data`, keyed with the UID and the auth key (CC51).
pub fn cc51_hmac(uid: &str, auth: &str, data: &[u8]) -> [u8; 20] {
    let mut k = uid.as_bytes().to_vec();
    k.extend_from_slice(auth.as_bytes());
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &k);
    hmac::sign(&key, data).as_ref().try_into().expect("20 bytes")
}

/// A CC51 discovery (`seq` 0 first, then 2 with the camera's ticket; the
/// camera answers with `response` set).
pub fn cc51_disco(seq: u16, ticket: u16, sid: &[u8; 8], response: bool, uid: &str, auth: &str) -> Vec<u8> {
    let mut b = vec![0u8; CC51_PACKET];
    b[..2].copy_from_slice(&CC51_MAGIC);
    b[4..6].copy_from_slice(&CC51_DISCO.to_le_bytes());
    b[6..8].copy_from_slice(&0x0028u16.to_le_bytes());
    if response {
        b[8..10].copy_from_slice(&0xffffu16.to_le_bytes());
    }
    b[12..14].copy_from_slice(&seq.to_le_bytes());
    b[14..16].copy_from_slice(&ticket.to_le_bytes());
    b[16..24].copy_from_slice(sid);
    b[24..28].copy_from_slice(&SDK_43);
    b[28] = 0x1d;
    let mac = cc51_hmac(uid, auth, &b[..32]);
    b[32..52].copy_from_slice(&mac);
    b
}

/// A CC51 keepalive.
pub fn cc51_keepalive(counter: u32, sid: &[u8; 8], uid: &str, auth: &str) -> Vec<u8> {
    let mut b = vec![0u8; CC51_KEEPALIVE_SIZE];
    b[..2].copy_from_slice(&CC51_MAGIC);
    b[4..6].copy_from_slice(&CC51_KEEPALIVE.to_le_bytes());
    b[6..8].copy_from_slice(&0x0024u16.to_le_bytes());
    b[16..20].copy_from_slice(&counter.to_le_bytes());
    b[20..28].copy_from_slice(sid);
    let mac = cc51_hmac(uid, auth, &b[..28]);
    b[28..48].copy_from_slice(&mac);
    b
}

/// DTLS for `channel` in a CC51 packet.
pub fn cc51_data(channel: u8, ticket: u16, sid: &[u8; 8], payload: &[u8], uid: &str, auth: &str) -> Vec<u8> {
    let size = (16 + payload.len() + CC51_AUTH) as u16;
    let mut b = vec![0u8; CC51_HEADER + payload.len() + CC51_AUTH];
    b[..2].copy_from_slice(&CC51_MAGIC);
    b[4..6].copy_from_slice(&CC51_DTLS.to_le_bytes());
    b[6..8].copy_from_slice(&size.to_le_bytes());
    b[12..14].copy_from_slice(&(0x0010u16 | (u16::from(channel) << 8)).to_le_bytes());
    b[14..16].copy_from_slice(&ticket.to_le_bytes());
    b[16..24].copy_from_slice(sid);
    b[24..28].copy_from_slice(&1u32.to_le_bytes());
    b[CC51_HEADER..CC51_HEADER + payload.len()].copy_from_slice(payload);
    let mac = cc51_hmac(uid, auth, &b[..CC51_HEADER]);
    b[CC51_HEADER + payload.len()..].copy_from_slice(&mac);
    b
}

/// A CC51 packet's command, if it is one.
pub fn cc51_cmd(b: &[u8]) -> Option<u16> {
    (b.len() >= 12 && b[..2] == CC51_MAGIC).then(|| u16le(b, 4))
}

// ---------------------------------------------------------------- session

/// Where a camera is, and what its discovery needs.
#[derive(Clone)]
pub struct Target {
    pub ip: IpAddr,
    pub port: u16,
    pub uid: String,
    /// From [`auth_key`].
    pub auth: String,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The UID and the key reach the camera; they're never printed.
        f.debug_struct("Target")
            .field("ip", &self.ip)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

struct Inner {
    socket: Arc<UdpSocket>,
    peer: Mutex<SocketAddr>,
    cc51: bool,
    sid: [u8; 8],
    ticket: u16,
    uid: String,
    auth: String,
    seq: AtomicU16,
    ka: AtomicU32,
    channels: Mutex<[Option<mpsc::Sender<Vec<u8>>>; 2]>,
    heard: Mutex<Instant>,
}

impl Inner {
    fn peer(&self) -> SocketAddr {
        *self.peer.lock().expect("poisoned")
    }

    async fn write_raw(&self, b: &[u8]) -> Result<(), IotcError> {
        self.socket.send_to(b, self.peer()).await.map(|_| ()).map_err(io)
    }

    async fn write_dtls(&self, channel: u8, payload: &[u8]) -> Result<(), IotcError> {
        if self.cc51 {
            self.write_raw(&cc51_data(channel, self.ticket, &self.sid, payload, &self.uid, &self.auth))
                .await
        } else {
            let seq = self.seq.fetch_add(1, Ordering::Relaxed);
            self.write_raw(&transcode::encode_blob(&data(DATA_TX, seq, &self.sid, channel, payload)))
                .await
        }
    }
}

/// One IOTC session with a camera.
pub struct Session {
    inner: Arc<Inner>,
    reader: JoinHandle<()>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

/// Writes one channel's DTLS datagrams into the session.
struct Channel {
    inner: Arc<Inner>,
    channel: u8,
}

#[async_trait]
impl Datagrams for Channel {
    async fn send(&self, datagram: &[u8]) -> std::io::Result<()> {
        self.inner
            .write_dtls(self.channel, datagram)
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))
    }
}

/// Reads datagrams from `ip` only, until `until`; each decoded with `plain`.
async fn read_from(socket: &UdpSocket, ip: IpAddr, until: Instant, buf: &mut [u8]) -> Option<(usize, SocketAddr)> {
    loop {
        let left = until.checked_duration_since(Instant::now())?;
        match tokio::time::timeout(left, socket.recv_from(buf)).await {
            Ok(Ok((n, from))) if from.ip() == ip && n >= 16 => return Some((n, from)),
            Ok(Ok(_)) => continue,
            Ok(Err(_)) | Err(_) => return None,
        }
    }
}

impl Session {
    /// Finds the camera at its address (both forms), and opens a session.
    pub async fn connect(t: &Target, timeout: Duration) -> Result<Self, IotcError> {
        let bind: SocketAddr = if t.ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().expect("an address");
        let socket = Arc::new(camstead_udp::bind(bind).await.map_err(io)?);
        let peer = SocketAddr::new(t.ip, t.port);
        let mut sid = session_id();
        let plain = transcode::encode_blob(&disco(&t.uid, &sid, 1, &t.auth));
        let cc51 = cc51_disco(0, 0, &sid, false, &t.uid, &t.auth);
        let deadline = Instant::now() + timeout;
        let mut buf = vec![0u8; 2048];
        let (form, from, ticket) = loop {
            if Instant::now() >= deadline {
                return Err(IotcError::NoAnswer);
            }
            socket.send_to(&plain, peer).await.map_err(io)?;
            socket.send_to(&cc51, peer).await.map_err(io)?;
            let Some((n, from)) = read_from(&socket, t.ip, (Instant::now() + Duration::from_millis(100)).min(deadline), &mut buf).await
            else {
                continue;
            };
            let b = &buf[..n];
            if cc51_cmd(b) == Some(CC51_DISCO) && n >= CC51_PACKET {
                sid.copy_from_slice(&b[16..24]);
                break (true, from, u16le(b, 14));
            }
            let d = transcode::decode_blob(b);
            if u16le(&d, 8) == DISCO_RES {
                break (false, from, 0);
            }
        };
        let inner = Arc::new(Inner {
            socket: Arc::clone(&socket),
            peer: Mutex::new(from),
            cc51: form,
            sid,
            ticket,
            uid: t.uid.clone(),
            auth: t.auth.clone(),
            seq: AtomicU16::new(0),
            ka: AtomicU32::new(0),
            channels: Mutex::new([None, None]),
            heard: Mutex::new(Instant::now()),
        });
        // The rest of the discovery, then the session.
        if form {
            let next = cc51_disco(2, ticket, &sid, false, &t.uid, &t.auth);
            write_and_wait(&inner, &next, deadline, |b| {
                cc51_cmd(b) == Some(CC51_DISCO) && b.len() >= CC51_PACKET && u16le(b, 8) == 0xffff && u16le(b, 12) == 3
            })
            .await?;
        } else {
            inner.write_raw(&transcode::encode_blob(&disco(&t.uid, &sid, 2, &t.auth))).await?;
            tokio::time::sleep(Duration::from_millis(100)).await;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as u32)
                .unwrap_or(0);
            let req = transcode::encode_blob(&session(&t.uid, &sid, now));
            write_and_wait(&inner, &req, deadline, |b| {
                let d = transcode::decode_blob(b);
                d.len() >= 16 && u16le(&d, 8) == SESSION_RES
            })
            .await?;
        }
        debug!(cc51 = form, "tutk: the camera answered at home");
        let reader = tokio::spawn(read_loop(Arc::clone(&inner)));
        Ok(Self { inner, reader })
    }

    /// Whether the camera spoke CC51.
    pub fn cc51(&self) -> bool {
        self.inner.cc51
    }

    /// The camera's address (its port as it answered).
    pub fn peer(&self) -> SocketAddr {
        self.inner.peer()
    }

    /// How long since the camera last sent anything.
    pub fn idle(&self) -> Duration {
        self.inner.heard.lock().expect("poisoned").elapsed()
    }

    /// Channel `channel`'s DTLS datagrams: where to write them, and the
    /// camera's (a second call replaces the first's).
    pub fn channel(&self, channel: u8) -> (Arc<dyn Datagrams>, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel(512);
        self.inner.channels.lock().expect("poisoned")[usize::from(channel & 1)] = Some(tx);
        (
            Arc::new(Channel {
                inner: Arc::clone(&self.inner),
                channel,
            }),
            rx,
        )
    }
}

async fn write_and_wait(inner: &Inner, req: &[u8], deadline: Instant, ok: impl Fn(&[u8]) -> bool) -> Result<(), IotcError> {
    let mut buf = vec![0u8; 2048];
    let ip = inner.peer().ip();
    loop {
        if Instant::now() >= deadline {
            return Err(IotcError::NoAnswer);
        }
        inner.write_raw(req).await?;
        let until = (Instant::now() + Duration::from_secs(1)).min(deadline);
        while let Some((n, from)) = read_from(&inner.socket, ip, until, &mut buf).await {
            if ok(&buf[..n]) {
                *inner.peer.lock().expect("poisoned") = from;
                return Ok(());
            }
        }
    }
}

async fn read_loop(inner: Arc<Inner>) {
    let mut buf = vec![0u8; 2048];
    let ip = inner.peer().ip();
    loop {
        let Ok((n, from)) = inner.socket.recv_from(&mut buf).await else {
            break;
        };
        if from.ip() != ip || n < 12 {
            continue;
        }
        {
            let mut p = inner.peer.lock().expect("poisoned");
            if p.port() != from.port() {
                *p = from;
            }
        }
        *inner.heard.lock().expect("poisoned") = Instant::now();
        let b = &buf[..n];
        let route = |channel: u8, payload: &[u8]| {
            let tx = inner.channels.lock().expect("poisoned")[usize::from(channel & 1)].clone();
            if let Some(tx) = tx {
                let _ = tx.try_send(payload.to_vec());
            }
        };
        if inner.cc51 {
            match cc51_cmd(b) {
                Some(CC51_KEEPALIVE) if n >= CC51_KEEPALIVE_SIZE => {
                    let c = inner.ka.fetch_add(2, Ordering::Relaxed).wrapping_add(2);
                    let _ = inner.write_raw(&cc51_keepalive(c, &inner.sid, &inner.uid, &inner.auth)).await;
                }
                Some(CC51_DTLS) if n >= CC51_HEADER + CC51_AUTH => {
                    let channel = (u16le(b, 12) >> 8) as u8;
                    route(channel, &b[CC51_HEADER..n - CC51_AUTH]);
                }
                _ => {}
            }
            continue;
        }
        let d = transcode::decode_blob(b);
        if d.len() < 16 {
            continue;
        }
        match u16le(&d, 8) {
            KEEPALIVE_RES if d.len() >= 24 => {
                let _ = inner
                    .write_raw(&transcode::encode_blob(&keepalive(KEEPALIVE_REQ, &d[16..24])))
                    .await;
            }
            DATA_RX if d.len() > 28 => route(d[14], &d[28..]),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("../tests/vectors/keys.rs");

    #[test]
    fn keys_match_go2rtc() {
        for (enr, mac, want) in AUTH_KEYS {
            assert_eq!(auth_key(enr, mac), *want);
            assert_eq!(auth_key(enr, &mac.to_lowercase()), *want, "the MAC is upper-cased");
        }
        for (enr, want) in PSKS {
            assert_eq!(hex::encode(psk(enr)), *want);
        }
        // One of them is cut at a zero byte, the other whole.
        assert!(PSKS[0].1.ends_with("00000000"));
    }

    #[test]
    fn packets_read_back() {
        let sid = [1, 2, 3, 4, 5, 6, 7, 8];
        let d = disco("FAKEUID0000000000001", &sid, 1, "mCoxh9vz");
        assert_eq!(parse_disco(&d), Some(("FAKEUID0000000000001".into(), sid, 1, "mCoxh9vz".into())));
        assert_eq!(transcode::decode_blob(&transcode::encode_blob(&d)), d);
        let p = data(DATA_TX, 3, &sid, 1, b"dtls");
        assert_eq!((p[14], &p[28..]), (1, &b"dtls"[..]));
        // A data packet's TransCode covers 48 bytes after its header.
        let long = data(DATA_TX, 3, &sid, 0, &[9u8; 200]);
        assert_eq!(&transcode::encode_blob(&long)[64..], &long[64..]);
        let c = cc51_data(1, 77, &sid, b"dtls", "UID", "KEY");
        assert_eq!(cc51_cmd(&c), Some(CC51_DTLS));
        assert_eq!((u16le(&c, 12) >> 8) as u8, 1);
        assert_eq!(&c[CC51_HEADER..CC51_HEADER + 4], b"dtls");
        assert_eq!(&c[c.len() - 20..], &cc51_hmac("UID", "KEY", &c[..CC51_HEADER]));
        let k = cc51_disco(0, 0, &sid, false, "UID", "KEY");
        assert_eq!((k.len(), &k[32..52]), (CC51_PACKET, &cc51_hmac("UID", "KEY", &k[..32])[..]));
        assert!(
            !format!(
                "{:?}",
                Target {
                    ip: [10, 77, 0, 2].into(),
                    port: 1,
                    uid: "SECRETUID".into(),
                    auth: "KEY".into()
                }
            )
            .contains("SECRET")
        );
    }
}
