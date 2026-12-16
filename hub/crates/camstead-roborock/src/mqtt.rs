//! A small MQTT 3.1.1 client over TLS, as much as Roborock's broker needs
//! (go2rtc's `pkg/mqtt`, MIT, rewritten): CONNECT with the account's
//! derived login, SUBSCRIBE at QoS 1, PUBLISH at QoS 1, the broker's
//! PUBLISHes read (and acknowledged), pings. The packets' codec is shared
//! with the fake broker.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::time::Duration;

use bytes::{Buf, BufMut, Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex, broadcast};
use tracing::debug;

pub const CONNECT: u8 = 0x10;
pub const CONNACK: u8 = 0x20;
pub const PUBLISH: u8 = 0x30;
pub const PUBACK: u8 = 0x40;
pub const SUBSCRIBE: u8 = 0x80;
pub const SUBACK: u8 = 0x90;
pub const PINGREQ: u8 = 0xc0;
pub const PINGRESP: u8 = 0xd0;
pub const DISCONNECT: u8 = 0xe0;

const KEEP_ALIVE: Duration = Duration::from_secs(60);
const WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the broker refused the login")]
    Refused,
    #[error("{0}")]
    Failed(String),
}

fn put_len(out: &mut BytesMut, mut n: usize) {
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.put_u8(b);
        if n == 0 {
            break;
        }
    }
}

fn put_str(out: &mut BytesMut, s: &[u8]) {
    out.put_u16(u16::try_from(s.len()).unwrap_or(u16::MAX));
    out.put_slice(s);
}

/// A packet: its first byte and body.
pub fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut out = BytesMut::with_capacity(body.len() + 5);
    out.put_u8(first);
    put_len(&mut out, body.len());
    out.put_slice(body);
    out.to_vec()
}

pub fn connect(client_id: &str, user: &str, password: &str) -> Vec<u8> {
    let mut b = BytesMut::new();
    put_str(&mut b, b"MQTT");
    b.put_u8(4);
    // user name, password, clean session
    b.put_u8(0xc2);
    b.put_u16(u16::try_from(KEEP_ALIVE.as_secs()).unwrap_or(60));
    put_str(&mut b, client_id.as_bytes());
    put_str(&mut b, user.as_bytes());
    put_str(&mut b, password.as_bytes());
    packet(CONNECT, &b)
}

pub fn subscribe(id: u16, topic: &str) -> Vec<u8> {
    let mut b = BytesMut::new();
    b.put_u16(id);
    put_str(&mut b, topic.as_bytes());
    b.put_u8(1);
    packet(SUBSCRIBE | 0x02, &b)
}

pub fn publish(id: u16, topic: &str, payload: &[u8]) -> Vec<u8> {
    let mut b = BytesMut::new();
    put_str(&mut b, topic.as_bytes());
    b.put_u16(id);
    b.put_slice(payload);
    packet(PUBLISH | 0x02, &b)
}

/// A PUBLISH's topic, packet id (QoS 1) and payload.
pub fn read_publish(first: u8, body: &[u8]) -> Option<(String, Option<u16>, Bytes)> {
    let mut b = body;
    if b.len() < 2 {
        return None;
    }
    let n = usize::from(b.get_u16());
    if b.len() < n {
        return None;
    }
    let topic = String::from_utf8_lossy(&b[..n]).into_owned();
    b.advance(n);
    let id = if (first >> 1) & 3 > 0 {
        if b.len() < 2 {
            return None;
        }
        Some(b.get_u16())
    } else {
        None
    };
    Some((topic, id, Bytes::copy_from_slice(b)))
}

/// Reads one packet: its first byte and body.
pub async fn read_packet<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<(u8, Vec<u8>)> {
    let first = r.read_u8().await?;
    let mut len = 0usize;
    let mut mult = 1usize;
    for _ in 0..4 {
        let b = r.read_u8().await?;
        len += usize::from(b & 0x7f) * mult;
        if b & 0x80 == 0 {
            let mut body = vec![0u8; len.min(1 << 20)];
            r.read_exact(&mut body).await?;
            return Ok((first, body));
        }
        mult *= 128;
    }
    Err(std::io::Error::other("a packet's length doesn't read"))
}

type Writer = Box<dyn AsyncWrite + Send + Unpin>;

/// A connection to the broker. Dropping the last handle disconnects.
pub struct Mqtt {
    /// Shared with the reader (its acknowledgements) and the pinger.
    writer: Arc<Mutex<Writer>>,
    next_id: AtomicU16,
    publishes: broadcast::Sender<(String, Bytes)>,
    closed: Arc<AtomicBool>,
    reader: tokio::task::JoinHandle<()>,
    pinger: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for Mqtt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mqtt").finish_non_exhaustive()
    }
}

impl Mqtt {
    /// Logs in on an open stream (TLS to Roborock's broker, or a fake's).
    pub async fn start<S>(stream: S, client_id: &str, user: &str, password: &str) -> Result<Arc<Self>, Error>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (mut rd, mut wr) = tokio::io::split(stream);
        let io = |e: std::io::Error| Error::Failed(format!("the broker: {}", e.kind()));
        tokio::time::timeout(WAIT, wr.write_all(&connect(client_id, user, password)))
            .await
            .map_err(|_| Error::Failed("the broker stopped reading".into()))?
            .map_err(io)?;
        let (first, body) = tokio::time::timeout(WAIT, read_packet(&mut rd))
            .await
            .map_err(|_| Error::Failed("the broker didn't answer the login".into()))?
            .map_err(io)?;
        match (first & 0xf0, body.get(1)) {
            (CONNACK, Some(0)) => {}
            (CONNACK, Some(4 | 5)) => return Err(Error::Refused),
            (CONNACK, Some(rc)) => return Err(Error::Failed(format!("the broker answered {rc}"))),
            _ => return Err(Error::Failed("the broker's answer isn't MQTT".into())),
        }
        let (publishes, _) = broadcast::channel(256);
        let closed = Arc::new(AtomicBool::new(false));
        let writer: Arc<Mutex<Writer>> = Arc::new(Mutex::new(Box::new(wr)));
        let reader = {
            let (tx, closed, writer) = (publishes.clone(), Arc::clone(&closed), Arc::clone(&writer));
            tokio::spawn(async move {
                loop {
                    let Ok((first, body)) = read_packet(&mut rd).await else { break };
                    match first & 0xf0 {
                        PUBLISH => {
                            if let Some((topic, id, payload)) = read_publish(first, &body) {
                                if let Some(id) = id {
                                    let _ = writer.lock().await.write_all(&packet(PUBACK, &id.to_be_bytes())).await;
                                }
                                let _ = tx.send((topic, payload));
                            }
                        }
                        DISCONNECT => break,
                        _ => {}
                    }
                }
                closed.store(true, Ordering::SeqCst);
                debug!("Roborock's MQTT connection closed");
            })
        };
        let pinger = {
            let (writer, closed) = (Arc::clone(&writer), Arc::clone(&closed));
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(KEEP_ALIVE / 2);
                tick.tick().await;
                loop {
                    tick.tick().await;
                    if writer.lock().await.write_all(&packet(PINGREQ, &[])).await.is_err() {
                        closed.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            })
        };
        Ok(Arc::new(Self {
            writer,
            next_id: AtomicU16::new(1),
            publishes,
            closed,
            reader,
            pinger,
        }))
    }

    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn id(&self) -> u16 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if id == 0 { self.next_id.fetch_add(1, Ordering::SeqCst) } else { id }
    }

    async fn send(&self, b: &[u8]) -> Result<(), Error> {
        if self.closed() {
            return Err(Error::Failed("the broker's connection closed".into()));
        }
        tokio::time::timeout(WAIT, async { self.writer.lock().await.write_all(b).await })
            .await
            .map_err(|_| Error::Failed("the broker stopped reading".into()))?
            .map_err(|e| Error::Failed(format!("the broker: {}", e.kind())))
    }

    pub async fn subscribe(&self, topic: &str) -> Result<(), Error> {
        self.send(&subscribe(self.id(), topic)).await
    }

    pub async fn publish(&self, topic: &str, payload: &[u8]) -> Result<(), Error> {
        self.send(&publish(self.id(), topic, payload)).await
    }

    /// Every PUBLISH the broker sends from now on.
    pub fn messages(&self) -> broadcast::Receiver<(String, Bytes)> {
        self.publishes.subscribe()
    }
}

impl Drop for Mqtt {
    fn drop(&mut self) {
        self.reader.abort();
        self.pinger.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_read_back() {
        let p = publish(7, "rr/m/i/u/x/d", b"hello");
        let first = p[0];
        assert_eq!(first, 0x32);
        let (topic, id, payload) = read_publish(first, &p[2..]).unwrap();
        assert_eq!((topic.as_str(), id, &payload[..]), ("rr/m/i/u/x/d", Some(7), &b"hello"[..]));
        let mut long = BytesMut::new();
        put_len(&mut long, 321);
        assert_eq!(&long[..], &[0xc1, 0x02]);
    }
}
