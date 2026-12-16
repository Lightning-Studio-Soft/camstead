//! One encrypted HAP connection to an accessory: pair-verify, then HTTP
//! requests one at a time over the encrypted session, with the
//! accessory's `EVENT/1.0` notifications handed to whoever listens. A
//! stream the accessory sends lasts as long as the connection that started
//! it (HAP ends a camera's streams when their controller's connection
//! closes), so one connection serves an accessory's events, pictures and
//! streams.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::BytesMut;
use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::{broadcast, oneshot, watch};
use tracing::debug;

use crate::accessories::{self, CharValue, Database};
use crate::http::{self, Response};
use crate::pairing::{self, PairError, Pairing};
use crate::secure::Sealer;

/// How long a TCP connection and pair-verify may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// How long an answer may take.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConnError {
    #[error("the connection to the camera closed: {0}")]
    Closed(String),
    #[error("the camera didn't answer in time")]
    Timeout,
    #[error("the camera answered HTTP {0}")]
    Status(u16),
    #[error("the camera's answer made no sense: {0}")]
    Protocol(String),
}

/// A connected, verified, encrypted session.
#[derive(Clone)]
pub struct Connection {
    inner: Arc<Inner>,
}

struct Inner {
    host: String,
    peer: SocketAddr,
    local: IpAddr,
    writer: tokio::sync::Mutex<(OwnedWriteHalf, Sealer)>,
    /// One request at a time: HAP answers in order, and so does this.
    turn: tokio::sync::Mutex<()>,
    waiting: Arc<Mutex<Option<oneshot::Sender<Response>>>>,
    events: broadcast::Sender<Vec<CharValue>>,
    closed: Arc<watch::Sender<Option<String>>>,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Connection {
    /// Connects to `addr` and verifies the pairing.
    pub async fn open(addr: SocketAddr, pairing: &Pairing) -> Result<Self, PairError> {
        let mut stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| PairError::Io(format!("no answer from {addr}")))??;
        let _ = stream.set_nodelay(true);
        let local = stream.local_addr()?.ip();
        let host = addr.to_string();
        let keys = tokio::time::timeout(CONNECT_TIMEOUT, pairing::pair_verify(&mut stream, &host, pairing))
            .await
            .map_err(|_| PairError::Io("pair-verify took too long".into()))??;
        let (mut read, write) = stream.into_split();
        let (sealer, mut opener) = keys.split();
        let (events, _) = broadcast::channel(64);
        let (closed, _) = watch::channel(None);
        let closed = Arc::new(closed);
        let waiting: Arc<Mutex<Option<oneshot::Sender<Response>>>> = Arc::new(Mutex::new(None));
        let reader = {
            let (events, closed, waiting) = (events.clone(), Arc::clone(&closed), Arc::clone(&waiting));
            tokio::spawn(async move {
                let mut plain = BytesMut::new();
                let mut chunk = vec![0u8; 16 * 1024];
                let why = 'read: loop {
                    let n = match read.read(&mut chunk).await {
                        Ok(0) => break 'read "the camera closed it".to_string(),
                        Ok(n) => n,
                        Err(e) => break 'read e.to_string(),
                    };
                    opener.push(&chunk[..n]);
                    loop {
                        match opener.next_frame() {
                            Ok(Some(p)) => plain.extend_from_slice(&p),
                            Ok(None) => break,
                            Err(e) => break 'read e.to_string(),
                        }
                    }
                    loop {
                        match http::parse_response(&mut plain) {
                            Ok(Some(r)) if r.event => match accessories::values(&r.body) {
                                Ok(v) => {
                                    let _ = events.send(v);
                                }
                                Err(e) => debug!("an event that didn't read: {e}"),
                            },
                            Ok(Some(r)) => {
                                let slot = waiting.lock().expect("poisoned").take();
                                match slot {
                                    Some(tx) => {
                                        let _ = tx.send(r);
                                    }
                                    None => debug!(status = r.status, "an answer nobody asked for"),
                                }
                            }
                            Ok(None) => break,
                            Err(e) => break 'read e.to_string(),
                        }
                    }
                };
                debug!("HomeKit connection ended: {why}");
                waiting.lock().expect("poisoned").take();
                closed.send_replace(Some(why));
            })
        };
        Ok(Self {
            inner: Arc::new(Inner {
                host,
                peer: addr,
                local,
                writer: tokio::sync::Mutex::new((write, sealer)),
                turn: tokio::sync::Mutex::new(()),
                waiting,
                events,
                closed,
                reader,
            }),
        })
    }

    pub fn peer(&self) -> SocketAddr {
        self.inner.peer
    }

    /// This side's address on the connection: where the camera can send
    /// its streams.
    pub fn local_ip(&self) -> IpAddr {
        self.inner.local
    }

    /// Why it closed, once it has.
    pub fn closed(&self) -> Option<String> {
        self.inner.closed.borrow().clone()
    }

    /// Resolves when the connection closes, with why.
    pub fn on_close(&self) -> impl std::future::Future<Output = String> + Send + 'static {
        let mut rx = self.inner.closed.subscribe();
        async move {
            loop {
                if let Some(why) = rx.borrow_and_update().clone() {
                    return why;
                }
                if rx.changed().await.is_err() {
                    return "the connection was dropped".into();
                }
            }
        }
    }

    /// The accessory's notifications.
    pub fn events(&self) -> broadcast::Receiver<Vec<CharValue>> {
        self.inner.events.subscribe()
    }

    /// Ends the connection (its streams with it).
    pub async fn close(&self) {
        let mut w = self.inner.writer.lock().await;
        let _ = w.0.shutdown().await;
        self.inner.reader.abort();
        self.inner.closed.send_replace(Some("closed by the hub".into()));
    }

    /// One request; its answer. A request that isn't answered in time ends
    /// the connection (what it did is unknown).
    pub async fn request(
        &self,
        method: &str,
        target: &str,
        content_type: Option<&str>,
        body: &[u8],
        wait: Duration,
    ) -> Result<Response, ConnError> {
        let _turn = self.inner.turn.lock().await;
        if let Some(why) = self.closed() {
            return Err(ConnError::Closed(why));
        }
        let (tx, rx) = oneshot::channel();
        *self.inner.waiting.lock().expect("poisoned") = Some(tx);
        {
            let mut w = self.inner.writer.lock().await;
            let bytes = http::request(method, target, &self.inner.host, content_type, body);
            let sealed = w.1.seal(&bytes);
            if let Err(e) = w.0.write_all(&sealed).await {
                return Err(ConnError::Closed(e.to_string()));
            }
        }
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(r)) => Ok(r),
            Ok(Err(_)) => Err(ConnError::Closed(self.closed().unwrap_or_else(|| "no answer".into()))),
            Err(_) => {
                self.close().await;
                Err(ConnError::Timeout)
            }
        }
    }

    async fn ok(&self, method: &str, target: &str, content_type: Option<&str>, body: &[u8]) -> Result<Response, ConnError> {
        let r = self.request(method, target, content_type, body, REQUEST_TIMEOUT).await?;
        if !(200..300).contains(&r.status) {
            return Err(ConnError::Status(r.status));
        }
        Ok(r)
    }

    /// The accessory database.
    pub async fn accessories(&self) -> Result<Database, ConnError> {
        let r = self.ok("GET", "/accessories", None, b"").await?;
        Database::parse(&r.body).map_err(ConnError::Protocol)
    }

    /// Characteristics' values (`aid.iid` each).
    pub async fn read(&self, ids: &[(u64, u64)]) -> Result<Vec<CharValue>, ConnError> {
        let list: Vec<String> = ids.iter().map(|(a, i)| format!("{a}.{i}")).collect();
        let r = self
            .ok("GET", &format!("/characteristics?id={}", list.join(",")), None, b"")
            .await?;
        accessories::values(&r.body).map_err(ConnError::Protocol)
    }

    /// A TLV8 characteristic's value.
    pub async fn read_tlv(&self, aid: u64, iid: u64) -> Result<Vec<u8>, ConnError> {
        let v = self.read(&[(aid, iid)]).await?;
        v.iter()
            .find(|c| c.aid == aid && c.iid == iid)
            .and_then(|c| c.value.as_ref())
            .and_then(accessories::tlv_value)
            .ok_or_else(|| ConnError::Protocol(format!("no TLV8 value for {aid}.{iid}")))
    }

    /// Writes characteristics (`{"aid","iid","value"}` or `"ev"` each).
    /// Fails when the accessory says any of them failed.
    pub async fn write(&self, items: Vec<Value>) -> Result<(), ConnError> {
        let body = serde_json::to_vec(&json!({ "characteristics": items })).expect("JSON");
        let r = self.ok("PUT", "/characteristics", Some(http::JSON), &body).await?;
        if r.status == 207 {
            let bad: Vec<CharValue> = accessories::values(&r.body)
                .unwrap_or_default()
                .into_iter()
                .filter(|c| c.status.unwrap_or(0) != 0)
                .collect();
            if !bad.is_empty() {
                return Err(ConnError::Protocol(format!(
                    "the camera refused {}",
                    bad.iter()
                        .map(|c| format!("{}.{} ({})", c.aid, c.iid, c.status.unwrap_or(0)))
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
        }
        Ok(())
    }

    /// Writes a TLV8 characteristic.
    pub async fn write_tlv(&self, aid: u64, iid: u64, value: &[u8]) -> Result<(), ConnError> {
        use base64::Engine as _;
        let v = base64::engine::general_purpose::STANDARD.encode(value);
        self.write(vec![json!({ "aid": aid, "iid": iid, "value": v })]).await
    }

    /// Notifications on (or off) for characteristics.
    pub async fn subscribe(&self, ids: &[(u64, u64)], on: bool) -> Result<(), ConnError> {
        if ids.is_empty() {
            return Ok(());
        }
        self.write(ids.iter().map(|(a, i)| json!({ "aid": a, "iid": i, "ev": on })).collect())
            .await
    }

    /// A JPEG of what accessory `aid` sees, about `width`×`height`.
    pub async fn snapshot(&self, aid: u64, width: u32, height: u32) -> Result<Vec<u8>, ConnError> {
        let body = serde_json::to_vec(&json!({
            "aid": aid, "resource-type": "image", "image-width": width, "image-height": height,
        }))
        .expect("JSON");
        let r = self
            .request("POST", "/resource", Some(http::JSON), &body, Duration::from_secs(15))
            .await?;
        if r.status != 200 {
            return Err(ConnError::Status(r.status));
        }
        Ok(r.body)
    }

    /// Removes the hub's pairing from the accessory.
    pub async fn remove_pairing(&self, pairing: &Pairing) -> Result<(), PairError> {
        let r = self
            .ok("POST", "/pairings", Some(http::TLV8), &pairing::remove_request(pairing))
            .await
            .map_err(|e| PairError::Io(e.to_string()))?;
        pairing::removed(&r.body)
    }
}
