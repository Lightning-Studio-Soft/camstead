//! One console: its API client, the streams of its cameras, and the event
//! feed its cameras share (one events WebSocket and one devices WebSocket,
//! read by one task while any camera listens).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use tracing::{debug, info, warn};

use crate::client::{API_PREFIX, Client, Error};
use crate::events::{Frame, parse};
use crate::protect::Streams;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub const EVENTS_PATH: &str = "/v1/subscribe/events";
pub const DEVICES_PATH: &str = "/v1/subscribe/devices";

pub struct Console {
    pub client: Client,
    feed: tokio::sync::Mutex<Option<broadcast::WeakSender<Arc<Frame>>>>,
    /// The devices socket was refused once (an older Protect): not asked again.
    no_devices: std::sync::atomic::AtomicBool,
}

impl Console {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            feed: tokio::sync::Mutex::new(None),
            no_devices: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The camera's RTSP links (`rtsps://…`), with the high and medium ones
    /// turned on if they weren't (`POST …/rtsps-stream`): the hub plays high
    /// as main and medium (else low) as sub.
    pub async fn streams(&self, camera: &str) -> Result<Streams, Error> {
        let path = format!("/v1/cameras/{camera}/rtsps-stream");
        let have: Streams = self.client.get(&path).await?;
        let missing: Vec<&str> = [("high", &have.high), ("medium", &have.medium)]
            .into_iter()
            .filter(|(_, link)| link.is_none())
            .map(|(q, _)| q)
            .collect();
        if missing.is_empty() {
            return Ok(have);
        }
        info!(console = %self.client.endpoint().host, camera, qualities = ?missing, "turning on the camera's RTSP streams in Protect");
        let made: Streams = self.client.post(&path, &json!({ "qualities": missing })).await?;
        Ok(Streams {
            high: have.high.or(made.high),
            medium: have.medium.or(made.medium),
            low: have.low.or(made.low),
        })
    }

    /// A receiver of the console's frames, starting the feed if none runs.
    /// Fails when the events socket can't be opened (a refused key, the
    /// console unreachable).
    pub async fn subscribe(&self) -> Result<broadcast::Receiver<Arc<Frame>>, Error> {
        let mut slot = self.feed.lock().await;
        if let Some(tx) = slot.as_ref().and_then(broadcast::WeakSender::upgrade) {
            return Ok(tx.subscribe());
        }
        let events = connect(&self.client, EVENTS_PATH).await?;
        let devices = if self.no_devices.load(std::sync::atomic::Ordering::Relaxed) {
            None
        } else {
            match connect(&self.client, DEVICES_PATH).await {
                Ok(ws) => Some(ws),
                Err(e) if e.is_auth() => return Err(e),
                Err(Error::NotFound(_)) => {
                    self.no_devices.store(true, std::sync::atomic::Ordering::Relaxed);
                    warn!(console = %self.client.endpoint().host, "the console has no devices subscription; camera states come from each subscription's read");
                    None
                }
                Err(e) => {
                    warn!(console = %self.client.endpoint().host, "devices subscription not open ({e}); events only");
                    None
                }
            }
        };
        let (tx, rx) = broadcast::channel(256);
        *slot = Some(tx.downgrade());
        let host = self.client.endpoint().host.clone();
        info!(console = %host, devices = devices.is_some(), "Protect events: subscribed");
        tokio::spawn(read(events, devices, tx, self.client.timing(), host));
        Ok(rx)
    }

    /// Whether a feed runs now (tests).
    pub async fn feeding(&self) -> bool {
        self.feed.lock().await.as_ref().and_then(broadcast::WeakSender::upgrade).is_some()
    }
}

/// Opens one of the integration API's WebSockets with the key.
async fn connect(client: &Client, path: &str) -> Result<Ws, Error> {
    client.check_guard()?;
    client.pace().await;
    let url = format!("{}{API_PREFIX}{path}", client.endpoint().ws_base());
    let mut req = url
        .as_str()
        .into_client_request()
        .map_err(|e| Error::Bad(format!("WebSocket request: {e}")))?;
    let key = tungstenite::http::HeaderValue::from_str(client.api_key()).map_err(|_| Error::Refused)?;
    req.headers_mut().insert("X-API-KEY", key);
    let connector = Connector::Rustls(client.tls());
    let open = tokio_tungstenite::connect_async_tls_with_config(req, None, false, Some(connector));
    match tokio::time::timeout(client.timing().request, open).await {
        Err(_) => Err(Error::Offline("the console didn't open its event subscription in time".into())),
        Ok(Ok((ws, _))) => {
            client.accepted();
            Ok(ws)
        }
        Ok(Err(tungstenite::Error::Http(resp))) => match resp.status().as_u16() {
            401 | 403 => {
                client.refused();
                Err(Error::Refused)
            }
            404 => Err(Error::NotFound(path.into())),
            429 => Err(Error::Busy),
            s => Err(Error::Status {
                status: s,
                message: "the event subscription".into(),
            }),
        },
        Ok(Err(tungstenite::Error::Io(e))) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            Err(Error::Unreachable(client.endpoint().base()))
        }
        Ok(Err(e)) => {
            if client.pin_refused() {
                Err(Error::CertChanged)
            } else {
                Err(Error::Offline(format!("event subscription: {}", short(&e))))
            }
        }
    }
}

/// A WebSocket error without anything it carried.
fn short(e: &tungstenite::Error) -> String {
    match e {
        tungstenite::Error::Io(io) => io.kind().to_string(),
        tungstenite::Error::Tls(_) => "TLS".into(),
        other => other.to_string().lines().next().unwrap_or_default().to_string(),
    }
}

enum Got {
    Events(Option<Result<Message, tungstenite::Error>>),
    Devices(Option<Result<Message, tungstenite::Error>>),
    Tick,
}

/// Reads both sockets until one ends, goes quiet past `stall` (pings every
/// `ping`, so a live one always answers), or nobody listens; each frame
/// goes to every subscriber. When it returns, the sender is gone and every
/// camera's stream ends: the hub subscribes again.
async fn read(mut events: Ws, mut devices: Option<Ws>, tx: broadcast::Sender<Arc<Frame>>, timing: crate::client::Timing, host: String) {
    let mut tick = tokio::time::interval(timing.ping);
    tick.tick().await;
    let mut heard_events = Instant::now();
    let mut heard_devices = Instant::now();
    let why = loop {
        if tx.receiver_count() == 0 {
            break "nobody listens".to_string();
        }
        let got = tokio::select! {
            m = events.next() => Got::Events(m),
            m = async {
                match devices.as_mut() {
                    Some(d) => d.next().await,
                    None => std::future::pending().await,
                }
            } => Got::Devices(m),
            _ = tick.tick() => Got::Tick,
        };
        let now = Instant::now();
        match got {
            Got::Tick => {
                if now.duration_since(heard_events) > timing.stall {
                    break format!("events: nothing for {} s", timing.stall.as_secs());
                }
                if devices.is_some() && now.duration_since(heard_devices) > timing.stall {
                    break format!("devices: nothing for {} s", timing.stall.as_secs());
                }
                if events.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break "events: ping failed".to_string();
                }
                if let Some(d) = devices.as_mut()
                    && d.send(Message::Ping(Vec::new().into())).await.is_err()
                {
                    break "devices: ping failed".to_string();
                }
            }
            Got::Events(m) => {
                heard_events = now;
                if let Err(why) = handle("events", m, &tx, &host) {
                    break why;
                }
            }
            Got::Devices(m) => {
                heard_devices = now;
                if let Err(why) = handle("devices", m, &tx, &host) {
                    break why;
                }
            }
        }
    };
    let _ = events.close(None).await;
    if let Some(mut d) = devices {
        let _ = d.close(None).await;
    }
    info!(console = %host, "Protect events: ended ({why})");
}

/// One message from a socket: a text frame goes to the subscribers; a
/// close or an error ends the feed (`Err`: why).
fn handle(
    which: &str,
    m: Option<Result<Message, tungstenite::Error>>,
    tx: &broadcast::Sender<Arc<Frame>>,
    host: &str,
) -> Result<(), String> {
    match m {
        None | Some(Ok(Message::Close(_))) => Err(format!("{which}: the console closed it")),
        Some(Err(e)) => Err(format!("{which}: cut ({})", short(&e))),
        Some(Ok(Message::Text(text))) => {
            match parse(text.as_str()) {
                Some(frame) => {
                    let _ = tx.send(Arc::new(frame));
                }
                None => debug!(console = %host, which, "Protect frame not used"),
            }
            Ok(())
        }
        // Pongs and pings say it's alive; tungstenite answers pings itself.
        Some(Ok(_)) => Ok(()),
    }
}

/// The consoles cameras use, one per address and key. Held weakly: a
/// console lives while a camera holds it.
#[derive(Default)]
pub struct Consoles {
    map: Mutex<HashMap<String, Weak<Console>>>,
}

impl Consoles {
    pub fn get(&self, key: &str) -> Option<Arc<Console>> {
        let mut map = self.map.lock().expect("poisoned");
        map.retain(|_, c| c.strong_count() > 0);
        map.get(key).and_then(Weak::upgrade)
    }

    /// `console` for `key`, unless another got there first.
    pub fn insert(&self, key: String, console: Console) -> Arc<Console> {
        let mut map = self.map.lock().expect("poisoned");
        if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
            return existing;
        }
        let console = Arc::new(console);
        map.insert(key, Arc::downgrade(&console));
        console
    }

    pub fn live(&self) -> usize {
        self.map.lock().expect("poisoned").values().filter(|c| c.strong_count() > 0).count()
    }
}
