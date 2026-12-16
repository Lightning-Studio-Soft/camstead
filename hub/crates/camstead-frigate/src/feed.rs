//! Frigate's WebSocket (`/ws`): what it publishes on MQTT, without a broker
//! (its `frigate/` prefix left out). One connection per server, read by one
//! task while any camera listens; each message to every listener.
//!
//! A message is `{"topic": …, "payload": …}`; the `events` payload is
//! itself JSON in a string (`{"type": "new"|"update"|"end", "before",
//! "after"}`), and `<camera>/motion` is `ON` or `OFF`.

use std::sync::Arc;

use futures::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use tracing::info;

use crate::api::{Error, Server, Timing};

type Ws = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// What one message says, for the cameras.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// A tracked object (or a sound) began, changed or ended.
    Event {
        id: String,
        camera: String,
        label: String,
        ended: bool,
    },
    /// A camera's motion, on or off.
    Motion { camera: String, on: bool },
}

/// One message's meaning, if it has one for the hub.
pub fn parse(text: &str) -> Option<Said> {
    let v: Value = serde_json::from_str(text).ok()?;
    let topic = v["topic"].as_str()?;
    if topic == "events" {
        let payload: Value = match &v["payload"] {
            Value::String(s) => serde_json::from_str(s).ok()?,
            other => other.clone(),
        };
        let after = &payload["after"];
        let kind = payload["type"].as_str().unwrap_or_default();
        return Some(Said::Event {
            id: after["id"].as_str()?.to_string(),
            camera: after["camera"].as_str()?.to_string(),
            label: after["label"].as_str().unwrap_or("motion").to_string(),
            ended: kind == "end" || !after["end_time"].is_null() && after["end_time"].as_f64().is_some(),
        });
    }
    let camera = topic.strip_suffix("/motion")?;
    if camera.contains('/') {
        return None;
    }
    let on = match &v["payload"] {
        Value::String(s) => s.eq_ignore_ascii_case("on"),
        Value::Bool(b) => *b,
        _ => return None,
    };
    Some(Said::Motion {
        camera: camera.to_string(),
        on,
    })
}

/// Opens `/ws` with the server's token (none without a login).
async fn connect(server: &Server) -> Result<Ws, Error> {
    let token = server.token().await?;
    let url = format!("{}/ws", server.endpoint().ws_base());
    let mut req = url
        .as_str()
        .into_client_request()
        .map_err(|e| Error::Bad(format!("WebSocket request: {e}")))?;
    if let Some(t) = &token {
        let v = tungstenite::http::HeaderValue::from_str(&format!("Bearer {t}")).map_err(|_| Error::Bad("the token".into()))?;
        req.headers_mut().insert("authorization", v);
    }
    let connector = url.starts_with("wss://").then(|| Connector::Rustls(server.tls()));
    let open = tokio_tungstenite::connect_async_tls_with_config(req, None, false, connector);
    match tokio::time::timeout(server.timing().request, open).await {
        Err(_) => Err(Error::Offline("Frigate didn't open its WebSocket in time".into())),
        Ok(Ok((ws, _))) => Ok(ws),
        Ok(Err(tungstenite::Error::Http(resp))) => match resp.status().as_u16() {
            401 | 403 => {
                if let Some(t) = &token {
                    server.token_refused(t).await;
                }
                Err(Error::Offline("Frigate refused the WebSocket's token".into()))
            }
            s => Err(Error::Status(s)),
        },
        Ok(Err(tungstenite::Error::Io(e))) if e.kind() == std::io::ErrorKind::ConnectionRefused => Err(Error::Unreachable),
        Ok(Err(_)) if server.trust().refused() => Err(Error::CertChanged),
        Ok(Err(e)) => Err(Error::Offline(format!(
            "WebSocket: {}",
            e.to_string().lines().next().unwrap_or_default()
        ))),
    }
}

/// A server's feed, shared by its cameras.
#[derive(Default)]
pub struct Feed {
    slot: tokio::sync::Mutex<Option<broadcast::WeakSender<Arc<Said>>>>,
}

impl Feed {
    /// A receiver of the server's messages, connecting if none runs.
    pub async fn subscribe(&self, server: &Server) -> Result<broadcast::Receiver<Arc<Said>>, Error> {
        let mut slot = self.slot.lock().await;
        if let Some(tx) = slot.as_ref().and_then(broadcast::WeakSender::upgrade) {
            return Ok(tx.subscribe());
        }
        // A token Frigate stopped taking: forgotten, logged in again once.
        let ws = match connect(server).await {
            Err(Error::Offline(m)) if m.contains("token") => connect(server).await?,
            r => r?,
        };
        let (tx, rx) = broadcast::channel(256);
        *slot = Some(tx.downgrade());
        let host = server.endpoint().base();
        info!(frigate = %host, "Frigate's WebSocket: subscribed");
        tokio::spawn(read(ws, tx, server.timing(), host));
        Ok(rx)
    }

    pub async fn feeding(&self) -> bool {
        self.slot.lock().await.as_ref().and_then(broadcast::WeakSender::upgrade).is_some()
    }
}

async fn read(mut ws: Ws, tx: broadcast::Sender<Arc<Said>>, timing: Timing, host: String) {
    let mut tick = tokio::time::interval(timing.ping);
    tick.tick().await;
    let mut heard = tokio::time::Instant::now();
    let why = loop {
        if tx.receiver_count() == 0 {
            break "nobody listens".to_string();
        }
        tokio::select! {
            m = ws.next() => {
                heard = tokio::time::Instant::now();
                match m {
                    None | Some(Ok(Message::Close(_))) => break "Frigate closed it".into(),
                    Some(Err(e)) => break format!("cut ({})", e.to_string().lines().next().unwrap_or_default()),
                    Some(Ok(Message::Text(t))) => {
                        if let Some(said) = parse(t.as_str()) {
                            let _ = tx.send(Arc::new(said));
                        }
                    }
                    Some(Ok(_)) => {}
                }
            }
            _ = tick.tick() => {
                if heard.elapsed() > timing.stall {
                    break format!("nothing for {} s", timing.stall.as_secs());
                }
                if ws.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break "ping failed".into();
                }
            }
        }
    };
    let _ = ws.close(None).await;
    info!(frigate = %host, "Frigate's WebSocket: ended ({why})");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_read_as_frigate_sends_them() {
        let new = r#"{"topic":"events","payload":"{\"type\":\"new\",\"before\":{},\"after\":{\"id\":\"1760000000.1-abc\",\"camera\":\"front_door\",\"label\":\"person\",\"end_time\":null}}"}"#;
        assert_eq!(
            parse(new),
            Some(Said::Event {
                id: "1760000000.1-abc".into(),
                camera: "front_door".into(),
                label: "person".into(),
                ended: false
            })
        );
        let end = r#"{"topic":"events","payload":"{\"type\":\"end\",\"after\":{\"id\":\"x\",\"camera\":\"yard\",\"label\":\"car\",\"end_time\":1760000009.5}}"}"#;
        assert!(matches!(parse(end), Some(Said::Event { ended: true, .. })));
        assert_eq!(
            parse(r#"{"topic":"yard/motion","payload":"ON"}"#),
            Some(Said::Motion {
                camera: "yard".into(),
                on: true
            })
        );
        assert_eq!(parse(r#"{"topic":"yard/person","payload":"1"}"#), None);
        assert_eq!(parse(r#"{"topic":"stats","payload":"{}"}"#), None);
        assert_eq!(parse("not json"), None);
    }
}
