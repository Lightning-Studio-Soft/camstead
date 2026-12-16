//! Blink's live view ("immis"), ported from blinkpy's `livestream.py`
//! (MIT, see NOTICE; no AGPL code was read): the live-view command gives
//! `immis://<address>:443/<connection>__IMDS_<serial>?client_id=<n>`; the
//! hub connects with TLS (checked against the web's roots and a name in
//! Blink's domains, `camstead_cloudkeys::tls`; blinkpy checks nothing, the
//! hub never turns it off), sends a 122-byte login header, and then:
//!
//! - every message both ways is `[type u8][sequence u32][length u32]` and
//!   its payload, big-endian;
//! - `0x00` from Blink carries MPEG-TS (H.264, AAC), read with
//!   `camstead_cloudkeys::ts`; `0x06` is the login taken, `0x08` the end;
//! - the hub sends a keepalive (`0x0a`, its own count) every 10 s and
//!   latency stats (`0x12`, 24 zero bytes, sequence 1000) every second,
//!   answers a ping (`0x10`) with `0x11` and the same sequence, and ends
//!   with `0x07`;
//! - the command is read every `polling_interval`; once Blink says it's
//!   over (about 5 minutes without a plan) the stream ends, and the hub
//!   marks it done.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use camstead_cloudkeys::session::MakerStream;
use camstead_cloudkeys::ts::TsUnits;
use camstead_cloudkeys::{FeedError, Unit};
use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info};

use crate::api::{self, Device};
use crate::auth::{Account, ApiError, AuthError};

/// Blink's own domains, which its live-view servers' certificates must name.
pub const DOMAINS: &[&str] = &["immedia-semi.com", "blink.com"];
const CONNECT_WAIT: Duration = Duration::from_secs(8);
const HANDSHAKE_WAIT: Duration = Duration::from_secs(12);
/// Nothing from Blink for this long: the stream is gone.
const SILENCE: Duration = Duration::from_secs(20);

pub const MEDIA: u8 = 0x00;
pub const ACCEPTED: u8 = 0x06;
pub const END: u8 = 0x07;
pub const ENDED: u8 = 0x08;
pub const KEEPALIVE: u8 = 0x0a;
pub const PING: u8 = 0x10;
pub const PONG: u8 = 0x11;
pub const LATENCY: u8 = 0x12;

type Tls = tokio_rustls::client::TlsStream<TcpStream>;

/// Where a live view is served, from its `immis://` link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub connection: String,
    pub client_id: u32,
}

impl Target {
    pub fn parse(server: &str) -> Option<Self> {
        let u = url::Url::parse(server.trim()).ok()?;
        if u.scheme() != "immis" {
            return None;
        }
        let host = u.host_str()?.trim_start_matches('[').trim_end_matches(']').to_string();
        let last = u.path_segments()?.next_back()?;
        let connection = last.split("__").next()?.to_string();
        let client_id = u
            .query_pairs()
            .find(|(k, _)| k == "client_id")
            .and_then(|(_, v)| v.parse().ok())
            .unwrap_or(0);
        (!host.is_empty() && !connection.is_empty()).then(|| Self {
            host,
            port: u.port().unwrap_or(443),
            connection,
            client_id,
        })
    }
}

/// A length-prefixed field of `max` bytes, zero-padded.
fn field(out: &mut Vec<u8>, s: &str, max: usize) {
    let mut b = s.as_bytes()[..s.len().min(max)].to_vec();
    b.resize(max, 0);
    out.extend_from_slice(&(max as u32).to_be_bytes());
    out.extend_from_slice(&b);
}

/// The 122-byte login header (blinkpy's `get_auth_header`): the magic,
/// the camera's serial, the client id, two fixed bytes, an empty token,
/// the connection id and a trailer.
pub fn login_header(serial: &str, client_id: u32, connection: &str) -> Vec<u8> {
    let mut h = vec![0x00, 0x00, 0x00, 0x28];
    field(&mut h, serial, 16);
    h.extend_from_slice(&client_id.to_be_bytes());
    h.extend_from_slice(&[0x01, 0x08]);
    h.extend_from_slice(&64u32.to_be_bytes());
    h.extend_from_slice(&[0u8; 64]);
    field(&mut h, connection, 16);
    h.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
    h
}

/// One message.
pub fn frame(kind: u8, sequence: u32, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(9 + payload.len());
    f.push(kind);
    f.extend_from_slice(&sequence.to_be_bytes());
    f.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    f.extend_from_slice(payload);
    f
}

/// Takes one message off the front of `buf`, when it's all there.
pub fn take_frame(buf: &mut Vec<u8>) -> Option<(u8, u32, Vec<u8>)> {
    if buf.len() < 9 {
        return None;
    }
    let len = u32::from_be_bytes([buf[5], buf[6], buf[7], buf[8]]) as usize;
    if buf.len() < 9 + len {
        return None;
    }
    let kind = buf[0];
    let seq = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let payload = buf[9..9 + len].to_vec();
    buf.drain(..9 + len);
    Some((kind, seq, payload))
}

/// The latency stats blinkpy sends every second.
fn latency() -> Vec<u8> {
    frame(LATENCY, 1000, &[0u8; 24])
}

fn feed_error(e: ApiError) -> FeedError {
    match e {
        ApiError::Auth(AuthError::Refused | AuthError::Revoked) => FeedError::Refused,
        ApiError::Auth(AuthError::Offline(m)) | ApiError::Offline(m) => FeedError::CloudDown(m),
        e => FeedError::Camera(e.to_string()),
    }
}

/// A playing live view.
pub struct ImmisStream {
    read: ReadHalf<Tls>,
    buf: Vec<u8>,
    /// The MPEG-TS in `0x00` messages, as units (shared with HLS).
    units: TsUnits,
    out: mpsc::Sender<Vec<u8>>,
    ended: watch::Receiver<Option<String>>,
    tasks: Vec<JoinHandle<()>>,
    account: Arc<Account>,
    network: u64,
    command: u64,
}

impl ImmisStream {
    /// Asks Blink for the live view of `device` and connects to it.
    pub async fn start(account: Arc<Account>, device: Device, tls: Arc<rustls::ClientConfig>) -> Result<Self, FeedError> {
        let lv = api::start_liveview(&account, &device).await.map_err(feed_error)?;
        let Some(target) = Target::parse(&lv.server) else {
            let _ = api::command_done(&account, device.network_id, lv.command_id).await;
            return Err(FeedError::Unsupported(
                "this Blink camera's older live view (RTSPS) isn't built".into(),
            ));
        };
        info!(device = device.id, command = lv.command_id, "Blink started the live view");
        match connect(&target, &device.serial, tls).await {
            Ok(tls) => Ok(Self::run(tls, account, device.network_id, lv)),
            Err(e) => {
                let _ = api::command_done(&account, device.network_id, lv.command_id).await;
                Err(e)
            }
        }
    }

    fn run(tls: Tls, account: Arc<Account>, network: u64, lv: api::LiveView) -> Self {
        let (read, write) = tokio::io::split(tls);
        let (out, rx) = mpsc::channel(16);
        let (ended_tx, ended) = watch::channel(None);
        let writer = tokio::spawn(write_loop(write, rx));
        let poll_account = Arc::clone(&account);
        let command = lv.command_id;
        let every = Duration::from_secs(lv.polling_interval.clamp(2, 60));
        let poller = tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                match api::command_running(&poll_account, network, command).await {
                    Ok(true) => {}
                    Ok(false) => {
                        let _ = ended_tx.send(Some("Blink ended the live view".into()));
                        return;
                    }
                    Err(e) => debug!("Blink's live-view command: {e}"),
                }
            }
        });
        Self {
            read,
            buf: Vec::new(),
            units: TsUnits::new(),
            out,
            ended,
            tasks: vec![writer, poller],
            account,
            network,
            command,
        }
    }
}

async fn connect(target: &Target, serial: &str, tls: Arc<rustls::ClientConfig>) -> Result<Tls, FeedError> {
    let tcp = tokio::time::timeout(CONNECT_WAIT, TcpStream::connect((target.host.as_str(), target.port)))
        .await
        .map_err(|_| FeedError::CloudDown("Blink's live-view server didn't answer".into()))?
        .map_err(|_| FeedError::CloudDown("Blink's live-view server didn't take the connection".into()))?;
    tcp.set_nodelay(true).ok();
    let name = ServerName::try_from(target.host.clone()).map_err(|_| FeedError::Camera("Blink's live-view address didn't read".into()))?;
    let mut s = tokio::time::timeout(HANDSHAKE_WAIT, tokio_rustls::TlsConnector::from(tls).connect(name, tcp))
        .await
        .map_err(|_| FeedError::CloudDown("Blink's live-view TLS: no answer in time".into()))?
        .map_err(|e| FeedError::Camera(format!("Blink's live-view TLS: {e}")))?;
    s.write_all(&login_header(serial, target.client_id, &target.connection))
        .await
        .map_err(|e| FeedError::Camera(format!("Blink's live view: {e}")))?;
    Ok(s)
}

/// Keepalives every 10 s, latency stats every second, and what `next`
/// hands over (pongs, the end).
async fn write_loop(mut w: WriteHalf<Tls>, mut rx: mpsc::Receiver<Vec<u8>>) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut n = 0u64;
    let mut seq = 0u32;
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if n.is_multiple_of(10) {
                    seq += 1;
                    if w.write_all(&frame(KEEPALIVE, seq, &[])).await.is_err() {
                        return;
                    }
                }
                n += 1;
                if w.write_all(&latency()).await.is_err() {
                    return;
                }
            }
            f = rx.recv() => match f {
                Some(f) => {
                    let end = f.first() == Some(&END);
                    if w.write_all(&f).await.is_err() || end {
                        let _ = w.flush().await;
                        if end {
                            // Blink answers with 0x08; the reader waits for it.
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                        let _ = w.shutdown().await;
                        return;
                    }
                }
                None => {
                    let _ = w.shutdown().await;
                    return;
                }
            },
        }
    }
}

#[async_trait]
impl MakerStream for ImmisStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            if let Some(u) = self.units.pop() {
                return Ok(u);
            }
            if let Some(why) = self.ended.borrow().clone() {
                return Err(FeedError::Camera(why));
            }
            let n = tokio::select! {
                r = tokio::time::timeout(SILENCE, self.read.read(&mut chunk)) => match r {
                    Err(_) => return Err(FeedError::Camera(format!("nothing from Blink for {} s", SILENCE.as_secs()))),
                    Ok(Ok(0)) | Ok(Err(_)) => return Err(FeedError::Camera("Blink closed the live view".into())),
                    Ok(Ok(n)) => n,
                },
                _ = self.ended.changed() => continue,
            };
            self.buf.extend_from_slice(&chunk[..n]);
            while let Some((kind, seq, payload)) = take_frame(&mut self.buf) {
                match kind {
                    // MPEG-TS starts with its sync byte.
                    MEDIA if payload.first() == Some(&0x47) => self.units.push(&payload),
                    ACCEPTED => debug!("Blink took the live view's login"),
                    ENDED => return Err(FeedError::Camera("Blink ended the live view".into())),
                    PING => {
                        let _ = self.out.try_send(frame(PONG, seq, &[]));
                    }
                    _ => {}
                }
            }
        }
    }

    async fn end(mut self: Box<Self>) {
        let _ = self.out.send(frame(END, 0, &[])).await;
        // Blink's answer (0x08), at most a second.
        let mut chunk = vec![0u8; 16 * 1024];
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                match self.read.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => {
                        self.buf.extend_from_slice(&chunk[..n]);
                        while let Some((kind, _, _)) = take_frame(&mut self.buf) {
                            if kind == ENDED {
                                return;
                            }
                        }
                    }
                }
            }
        })
        .await;
        for t in &self.tasks {
            t.abort();
        }
        match api::command_done(&self.account, self.network, self.command).await {
            Ok(()) => debug!(command = self.command, "Blink's live view marked done"),
            Err(e) => debug!("Blink's live view done: {e}"),
        }
    }
}

impl Drop for ImmisStream {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_and_the_login_header() {
        let t = Target::parse("immis://203.0.113.9:443/ABCDEFGHIJKML__IMDS_1234567812345678?client_id=123456").unwrap();
        assert_eq!(
            t,
            Target {
                host: "203.0.113.9".into(),
                port: 443,
                connection: "ABCDEFGHIJKML".into(),
                client_id: 123456,
            }
        );
        assert!(Target::parse("rtsps://lv2-app-prod.immedia-semi.com:443/x?client_id=208").is_none());
        let h = login_header("G8T1-SERIAL", 123456, &t.connection);
        assert_eq!(h.len(), 122);
        assert_eq!(&h[..4], &[0, 0, 0, 0x28]);
        assert_eq!(&h[4..8], &[0, 0, 0, 16]);
        assert_eq!(&h[8..19], b"G8T1-SERIAL");
        assert_eq!(&h[24..28], &123456u32.to_be_bytes());
        assert_eq!(&h[28..30], &[1, 8]);
        assert_eq!(&h[30..34], &[0, 0, 0, 64]);
        assert!(h[34..98].iter().all(|b| *b == 0), "no token");
        assert_eq!(&h[98..102], &[0, 0, 0, 16]);
        assert_eq!(&h[102..115], b"ABCDEFGHIJKML");
        assert_eq!(&h[118..], &[0, 0, 0, 1]);
    }

    #[test]
    fn messages_come_apart() {
        let mut buf = frame(PING, 7, &[]);
        buf.extend(frame(MEDIA, 8, &[0x47; 188]));
        buf.extend_from_slice(&[0x0a, 0, 0]);
        assert_eq!(take_frame(&mut buf), Some((PING, 7, vec![])));
        let (k, s, p) = take_frame(&mut buf).unwrap();
        assert_eq!((k, s, p.len()), (MEDIA, 8, 188));
        assert_eq!(take_frame(&mut buf), None, "not all there yet");
        assert_eq!(latency().len(), 33);
        assert_eq!(&latency()[..9], &[0x12, 0, 0, 0x03, 0xe8, 0, 0, 0, 0x18]);
    }
}
