//! Home Assistant's WebSocket API (`/api/websocket`): the handshake with the
//! long-lived access token, commands answered by id, and subscriptions
//! whose events come under the command's id until it's unsubscribed.
//!
//! One connection per server, read by one task: results go to the
//! command that asked, events to their subscription; a ping every 30 s
//! (HA answers `pong`), and a connection that answers nothing for 75 s is
//! closed. When it ends, every waiting command fails and every
//! subscription's stream ends, so its users connect again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use tracing::{debug, info};

use crate::client::Error;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How long things take on the socket; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct WsTiming {
    pub connect: Duration,
    pub command: Duration,
    pub ping: Duration,
    pub stall: Duration,
}

impl Default for WsTiming {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            command: Duration::from_secs(15),
            ping: Duration::from_secs(30),
            stall: Duration::from_secs(75),
        }
    }
}

enum Out {
    /// A command: its message (the id is set by the task) and where its
    /// result goes; `events`: a subscription's.
    Call {
        message: Value,
        result: oneshot::Sender<Result<Value, Error>>,
        events: Option<mpsc::Sender<Value>>,
        id: oneshot::Sender<u64>,
    },
    /// A message with no answer awaited (`unsubscribe_events`).
    Send(Value),
}

/// One authenticated connection.
pub struct Conn {
    tx: mpsc::Sender<Out>,
    version: String,
    timing: WsTiming,
    closed: Arc<std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn").field("version", &self.version).finish_non_exhaustive()
    }
}

/// A subscription's events, until it's dropped (then unsubscribed) or the
/// connection ends (`next` gives `None`).
pub struct Subscription {
    pub id: u64,
    rx: mpsc::Receiver<Value>,
    tx: mpsc::Sender<Out>,
}

impl Subscription {
    pub async fn next(&mut self) -> Option<Value> {
        self.rx.recv().await
    }

    /// The command's own channel, for commands sent on the same session
    /// (`camera/webrtc/candidate`).
    pub fn conn_tx(&self) -> Sender {
        Sender { tx: self.tx.clone() }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self
            .tx
            .try_send(Out::Send(json!({ "type": "unsubscribe_events", "subscription": self.id })));
    }
}

/// Sends messages on a connection without awaiting their answers.
#[derive(Clone)]
pub struct Sender {
    tx: mpsc::Sender<Out>,
}

impl Sender {
    pub async fn send(&self, message: Value) -> bool {
        self.tx.send(Out::Send(message)).await.is_ok()
    }
}

/// Why the handshake failed.
fn handshake_error(e: tungstenite::Error) -> Error {
    match e {
        tungstenite::Error::Http(resp) => match resp.status().as_u16() {
            401 => Error::Refused,
            // A banned address gets 403 on everything, the WebSocket too.
            403 => Error::Banned,
            404 => Error::NotFound("the WebSocket API (is `api:` or `default_config:` on?)".into()),
            s => Error::Status(s),
        },
        tungstenite::Error::Io(io) if io.kind() == std::io::ErrorKind::ConnectionRefused => Error::Unreachable,
        tungstenite::Error::Tls(_) => Error::Tls,
        other => Error::Offline(other.to_string().lines().next().unwrap_or_default().to_string()),
    }
}

impl Conn {
    /// Opens `ws_base/api/websocket` and logs in with `token`. `auth_invalid`
    /// is [`Error::Refused`]: the caller holds the token.
    pub async fn open(ws_base: &str, token: &str, tls: Arc<rustls::ClientConfig>, timing: WsTiming) -> Result<Self, Error> {
        let url = format!("{ws_base}/api/websocket");
        let req = url
            .as_str()
            .into_client_request()
            .map_err(|e| Error::Bad(format!("WebSocket request: {e}")))?;
        let connector = url.starts_with("wss://").then(|| Connector::Rustls(tls));
        let open = tokio_tungstenite::connect_async_tls_with_config(req, None, false, connector);
        let (mut ws, _) = tokio::time::timeout(timing.connect, open)
            .await
            .map_err(|_| Error::Offline("Home Assistant didn't open its WebSocket in time".into()))?
            .map_err(handshake_error)?;
        let mut version = String::new();
        let deadline = tokio::time::Instant::now() + timing.connect;
        loop {
            let m = tokio::time::timeout_at(deadline, ws.next())
                .await
                .map_err(|_| Error::Offline("Home Assistant's WebSocket said nothing".into()))?;
            let text = match m {
                Some(Ok(Message::Text(t))) => t.to_string(),
                Some(Ok(Message::Close(_))) | None => return Err(Error::Offline("Home Assistant closed its WebSocket".into())),
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(handshake_error(e)),
            };
            let v: Value = serde_json::from_str(&text).map_err(|_| Error::Bad("a WebSocket message that isn't JSON".into()))?;
            match v["type"].as_str() {
                Some("auth_required") => {
                    version = v["ha_version"].as_str().unwrap_or_default().to_string();
                    ws.send(Message::text(json!({ "type": "auth", "access_token": token }).to_string()))
                        .await
                        .map_err(|e| Error::Offline(format!("sending the token: {}", short(&e))))?;
                }
                Some("auth_ok") => {
                    if let Some(v2) = v["ha_version"].as_str() {
                        version = v2.to_string();
                    }
                    break;
                }
                Some("auth_invalid") => return Err(Error::Refused),
                _ => continue,
            }
        }
        let (tx, rx) = mpsc::channel(64);
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        tokio::spawn(run(ws, rx, timing, Arc::clone(&closed)));
        debug!(version = %version, "Home Assistant: WebSocket logged in");
        Ok(Self {
            tx,
            version,
            timing,
            closed,
        })
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed) || self.tx.is_closed()
    }

    async fn submit(
        &self,
        message: Value,
        events: Option<mpsc::Sender<Value>>,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, Error>>), Error> {
        let (result, rx) = oneshot::channel();
        let (id_tx, id_rx) = oneshot::channel();
        self.tx
            .send(Out::Call {
                message,
                result,
                events,
                id: id_tx,
            })
            .await
            .map_err(|_| closed())?;
        let id = id_rx.await.map_err(|_| closed())?;
        Ok((id, rx))
    }

    /// A command and its result (`result` of the answer).
    pub async fn call(&self, message: Value) -> Result<Value, Error> {
        let what = message["type"].as_str().unwrap_or_default().to_string();
        let (_, rx) = self.submit(message, None).await?;
        tokio::time::timeout(self.timing.command, rx)
            .await
            .map_err(|_| Error::Offline(format!("Home Assistant didn't answer {what} in time")))?
            .map_err(|_| closed())?
    }

    /// A subscribing command: once HA has taken it, its events.
    pub async fn subscribe(&self, message: Value) -> Result<Subscription, Error> {
        let what = message["type"].as_str().unwrap_or_default().to_string();
        let (events_tx, events_rx) = mpsc::channel(256);
        let (id, rx) = self.submit(message, Some(events_tx)).await?;
        let sub = Subscription {
            id,
            rx: events_rx,
            tx: self.tx.clone(),
        };
        tokio::time::timeout(self.timing.command, rx)
            .await
            .map_err(|_| Error::Offline(format!("Home Assistant didn't answer {what} in time")))?
            .map_err(|_| closed())??;
        Ok(sub)
    }
}

fn closed() -> Error {
    Error::Offline("Home Assistant's WebSocket closed".into())
}

fn short(e: &tungstenite::Error) -> String {
    match e {
        tungstenite::Error::Io(io) => io.kind().to_string(),
        tungstenite::Error::Tls(_) => "TLS".into(),
        other => other.to_string().lines().next().unwrap_or_default().to_string(),
    }
}

/// A command HA answered with `success: false`.
fn command_error(v: &Value) -> Error {
    let code = v["error"]["code"].as_str().unwrap_or_default();
    let message = v["error"]["message"].as_str().unwrap_or_default();
    match code {
        "unauthorized" => Error::Refused,
        "not_found" => Error::NotFound(message.into()),
        _ => Error::Command {
            code: code.into(),
            message: message.into(),
        },
    }
}

struct Pending {
    result: Option<oneshot::Sender<Result<Value, Error>>>,
    events: Option<mpsc::Sender<Value>>,
}

/// The connection's one reader and writer.
async fn run(mut ws: Ws, mut rx: mpsc::Receiver<Out>, timing: WsTiming, closed: Arc<std::sync::atomic::AtomicBool>) {
    let next_id = AtomicU64::new(1);
    let pending: Mutex<HashMap<u64, Pending>> = Mutex::new(HashMap::new());
    let mut tick = tokio::time::interval(timing.ping);
    tick.tick().await;
    let mut heard = tokio::time::Instant::now();
    let why = loop {
        tokio::select! {
            out = rx.recv() => match out {
                None => break "nobody uses it".to_string(),
                Some(Out::Call { mut message, result, events, id }) => {
                    let n = next_id.fetch_add(1, Ordering::Relaxed);
                    message["id"] = json!(n);
                    pending.lock().expect("poisoned").insert(n, Pending { result: Some(result), events });
                    let _ = id.send(n);
                    if let Err(e) = ws.send(Message::text(message.to_string())).await {
                        break format!("sending: {}", short(&e));
                    }
                }
                Some(Out::Send(mut message)) => {
                    let n = next_id.fetch_add(1, Ordering::Relaxed);
                    message["id"] = json!(n);
                    if message["type"] == "unsubscribe_events"
                        && let Some(sub) = message["subscription"].as_u64()
                    {
                        pending.lock().expect("poisoned").remove(&sub);
                    }
                    if let Err(e) = ws.send(Message::text(message.to_string())).await {
                        break format!("sending: {}", short(&e));
                    }
                }
            },
            m = ws.next() => {
                heard = tokio::time::Instant::now();
                match m {
                    None | Some(Ok(Message::Close(_))) => break "Home Assistant closed it".to_string(),
                    Some(Err(e)) => break format!("cut ({})", short(&e)),
                    Some(Ok(Message::Text(t))) => dispatch(t.as_str(), &pending),
                    Some(Ok(_)) => {}
                }
            }
            _ = tick.tick() => {
                if heard.elapsed() > timing.stall {
                    break format!("nothing for {} s", timing.stall.as_secs());
                }
                let n = next_id.fetch_add(1, Ordering::Relaxed);
                if ws.send(Message::text(json!({ "id": n, "type": "ping" }).to_string())).await.is_err() {
                    break "ping failed".to_string();
                }
            }
        }
    };
    closed.store(true, Ordering::Relaxed);
    let _ = ws.close(None).await;
    // Every waiting command fails; every subscription's stream ends.
    let left: Vec<Pending> = pending.lock().expect("poisoned").drain().map(|(_, p)| p).collect();
    for p in left {
        if let Some(r) = p.result {
            let _ = r.send(Err(closed_with(&why)));
        }
    }
    info!("Home Assistant: WebSocket ended ({why})");
}

fn closed_with(why: &str) -> Error {
    Error::Offline(format!("Home Assistant's WebSocket ended: {why}"))
}

/// One message (or a coalesced array of them) to whoever waits for it.
fn dispatch(text: &str, pending: &Mutex<HashMap<u64, Pending>>) {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let messages = match v {
        Value::Array(a) => a,
        one => vec![one],
    };
    for m in messages {
        let Some(id) = m["id"].as_u64() else { continue };
        match m["type"].as_str() {
            Some("result") => {
                let mut map = pending.lock().expect("poisoned");
                let Some(p) = map.get_mut(&id) else { continue };
                let answer = if m["success"].as_bool() == Some(true) {
                    Ok(m["result"].clone())
                } else {
                    Err(command_error(&m))
                };
                let failed = answer.is_err();
                if let Some(r) = p.result.take() {
                    let _ = r.send(answer);
                }
                // A plain command is done; a subscription stays for its events.
                if p.events.is_none() || failed {
                    map.remove(&id);
                }
            }
            Some("event") => {
                let tx = pending.lock().expect("poisoned").get(&id).and_then(|p| p.events.clone());
                if let Some(tx) = tx
                    && tx.try_send(m["event"].clone()).is_err()
                {
                    debug!(subscription = id, "Home Assistant: an event dropped (its reader is behind)");
                }
            }
            // `pong`, and anything else.
            _ => {}
        }
    }
}

/// Whether Home Assistant answers at `ws_base`, without a token: its
/// WebSocket's first message, `auth_required`, names its version. Closing
/// then is a plain disconnect, never a failed login.
pub async fn hello(ws_base: &str, tls: Arc<rustls::ClientConfig>, wait: Duration) -> Result<String, Error> {
    let url = format!("{ws_base}/api/websocket");
    let req = url
        .as_str()
        .into_client_request()
        .map_err(|e| Error::Bad(format!("WebSocket request: {e}")))?;
    let connector = url.starts_with("wss://").then(|| Connector::Rustls(tls));
    let open = tokio_tungstenite::connect_async_tls_with_config(req, None, false, connector);
    let (mut ws, _) = tokio::time::timeout(wait, open)
        .await
        .map_err(|_| Error::Offline("no answer in time".into()))?
        .map_err(handshake_error)?;
    let first = tokio::time::timeout(wait, ws.next()).await;
    let _ = ws.close(None).await;
    match first {
        Ok(Some(Ok(Message::Text(t)))) => {
            let v: Value = serde_json::from_str(t.as_str()).map_err(|_| Error::Bad("not Home Assistant".into()))?;
            if v["type"] == "auth_required" {
                Ok(v["ha_version"].as_str().unwrap_or_default().to_string())
            } else {
                Err(Error::Bad("not Home Assistant's WebSocket".into()))
            }
        }
        _ => Err(Error::Bad("not Home Assistant's WebSocket".into())),
    }
}
