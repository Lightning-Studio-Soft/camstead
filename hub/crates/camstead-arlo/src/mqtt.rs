//! The MQTT 3.1.1 that Arlo's event broker speaks (OASIS MQTT 3.1.1), just
//! what a subscriber needs: CONNECT, SUBSCRIBE, PUBLISH (QoS 0 and 1), PING
//! and their answers. The broker's address comes with the session
//! (`mqttUrl`): `wss://…:8084` (the WebSocket's path `/mqtt`, subprotocol
//! `mqtt`) or `ssl://…:443` (TLS). The client id, user name and password
//! follow ha-eisenberg's `mqtt.py` (MIT): `user_<userId>_<digits>`, the user
//! id, the session's token. TLS is checked against the web's roots and
//! Arlo's domains (`camstead_cloudkeys::tls`).

use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use url::Url;

/// How long the connection and its CONNACK may take.
const CONNECT_WAIT: Duration = Duration::from_secs(10);

/// A packet, as far as a subscriber cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packet {
    Connect {
        client_id: String,
        username: String,
        password: String,
        keepalive: u16,
    },
    ConnAck {
        code: u8,
    },
    Subscribe {
        id: u16,
        topics: Vec<String>,
    },
    SubAck {
        id: u16,
        codes: Vec<u8>,
    },
    Publish {
        topic: String,
        payload: Vec<u8>,
        /// The packet id of a QoS 1 publish (to acknowledge).
        id: Option<u16>,
    },
    PubAck {
        id: u16,
    },
    PingReq,
    PingResp,
    Disconnect,
    Other(u8),
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn remaining(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            return;
        }
    }
}

impl Packet {
    pub fn encode(&self) -> Vec<u8> {
        let (first, body): (u8, Vec<u8>) = match self {
            Packet::Connect {
                client_id,
                username,
                password,
                keepalive,
            } => {
                let mut b = Vec::new();
                put_str(&mut b, "MQTT");
                b.push(4);
                // User name, password, clean session.
                b.push(0x80 | 0x40 | 0x02);
                b.extend_from_slice(&keepalive.to_be_bytes());
                put_str(&mut b, client_id);
                put_str(&mut b, username);
                put_str(&mut b, password);
                (0x10, b)
            }
            Packet::ConnAck { code } => (0x20, vec![0, *code]),
            Packet::Subscribe { id, topics } => {
                let mut b = id.to_be_bytes().to_vec();
                for t in topics {
                    put_str(&mut b, t);
                    b.push(0);
                }
                (0x82, b)
            }
            Packet::SubAck { id, codes } => {
                let mut b = id.to_be_bytes().to_vec();
                b.extend_from_slice(codes);
                (0x90, b)
            }
            Packet::Publish { topic, payload, id } => {
                let mut b = Vec::new();
                put_str(&mut b, topic);
                if let Some(i) = id {
                    b.extend_from_slice(&i.to_be_bytes());
                }
                b.extend_from_slice(payload);
                (if id.is_some() { 0x32 } else { 0x30 }, b)
            }
            Packet::PubAck { id } => (0x40, id.to_be_bytes().to_vec()),
            Packet::PingReq => (0xc0, Vec::new()),
            Packet::PingResp => (0xd0, Vec::new()),
            Packet::Disconnect => (0xe0, Vec::new()),
            Packet::Other(t) => (*t, Vec::new()),
        };
        let mut out = vec![first];
        remaining(body.len(), &mut out);
        out.extend(body);
        out
    }

    /// Takes one packet off the front of `buf`, when it's all there.
    pub fn take(buf: &mut Vec<u8>) -> Result<Option<Packet>, String> {
        if buf.len() < 2 {
            return Ok(None);
        }
        let mut len = 0usize;
        let mut shift = 0;
        let mut i = 1;
        loop {
            let Some(&b) = buf.get(i) else { return Ok(None) };
            len |= usize::from(b & 0x7f) << shift;
            i += 1;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift > 21 {
                return Err("a bad remaining length".into());
            }
        }
        if buf.len() < i + len {
            return Ok(None);
        }
        let first = buf[0];
        let body: Vec<u8> = buf[i..i + len].to_vec();
        buf.drain(..i + len);
        let str_at = |at: usize| -> Option<(String, usize)> {
            let n = usize::from(u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]));
            let s = body.get(at + 2..at + 2 + n)?;
            Some((String::from_utf8_lossy(s).to_string(), at + 2 + n))
        };
        let u16_at = |at: usize| -> Option<u16> { Some(u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?])) };
        let bad = || "a packet too short".to_string();
        Ok(Some(match first >> 4 {
            1 => {
                let (_, at) = str_at(0).ok_or_else(bad)?;
                let flags = *body.get(at + 1).ok_or_else(bad)?;
                let keepalive = u16_at(at + 2).ok_or_else(bad)?;
                let (client_id, at) = str_at(at + 4).ok_or_else(bad)?;
                let (username, at) = if flags & 0x80 != 0 {
                    str_at(at).ok_or_else(bad)?
                } else {
                    (String::new(), at)
                };
                let (password, _) = if flags & 0x40 != 0 {
                    str_at(at).ok_or_else(bad)?
                } else {
                    (String::new(), at)
                };
                Packet::Connect {
                    client_id,
                    username,
                    password,
                    keepalive,
                }
            }
            2 => Packet::ConnAck {
                code: *body.get(1).ok_or_else(bad)?,
            },
            3 => {
                let qos = (first >> 1) & 3;
                let (topic, at) = str_at(0).ok_or_else(bad)?;
                let (id, at) = if qos > 0 {
                    (Some(u16_at(at).ok_or_else(bad)?), at + 2)
                } else {
                    (None, at)
                };
                Packet::Publish {
                    topic,
                    payload: body[at..].to_vec(),
                    id,
                }
            }
            4 => Packet::PubAck {
                id: u16_at(0).ok_or_else(bad)?,
            },
            8 => {
                let id = u16_at(0).ok_or_else(bad)?;
                let mut topics = Vec::new();
                let mut at = 2;
                while at < body.len() {
                    let (t, next) = str_at(at).ok_or_else(bad)?;
                    topics.push(t);
                    at = next + 1;
                }
                Packet::Subscribe { id, topics }
            }
            9 => Packet::SubAck {
                id: u16_at(0).ok_or_else(bad)?,
                codes: body[2..].to_vec(),
            },
            12 => Packet::PingReq,
            13 => Packet::PingResp,
            14 => Packet::Disconnect,
            t => Packet::Other(t),
        }))
    }
}

/// Whether `filter` (with `+` and `#`) matches `topic`.
pub fn matches(filter: &str, topic: &str) -> bool {
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;
type Tls = tokio_rustls::client::TlsStream<TcpStream>;

enum Link {
    Ws(Box<Ws>),
    Tls(Box<Tls>),
}

/// A connection to the broker.
pub struct Client {
    link: Link,
    buf: Vec<u8>,
}

/// Why the broker connection failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MqttError {
    /// The broker refused the token (CONNACK 4 or 5).
    #[error("the event broker refused the session")]
    Refused,
    #[error("the event broker: {0}")]
    Failed(String),
}

impl Client {
    /// Connects to `url` (`wss://`, `ws://`, `ssl://`, `mqtts://`) and signs
    /// in. `tls`: what the broker's certificate must be.
    pub async fn connect(
        url: &str,
        tls: Arc<rustls::ClientConfig>,
        client_id: &str,
        username: &str,
        password: &str,
        origin: &str,
    ) -> Result<Self, MqttError> {
        let u = Url::parse(url).map_err(|_| MqttError::Failed("the broker's address didn't read".into()))?;
        let fail = |e: String| MqttError::Failed(e);
        let link = tokio::time::timeout(CONNECT_WAIT, async {
            match u.scheme() {
                "ws" | "wss" => {
                    let mut ws_url = u.clone();
                    if ws_url.path().is_empty() || ws_url.path() == "/" {
                        ws_url.set_path("/mqtt");
                    }
                    let mut req = ws_url.as_str().into_client_request().map_err(|e| fail(e.to_string()))?;
                    let h = req.headers_mut();
                    h.insert("sec-websocket-protocol", "mqtt".parse().expect("a header"));
                    if let Ok(o) = origin.parse() {
                        h.insert("origin", o);
                    }
                    let (ws, _) = tokio_tungstenite::connect_async_tls_with_config(
                        req,
                        None,
                        false,
                        Some(tokio_tungstenite::Connector::Rustls(Arc::clone(&tls))),
                    )
                    .await
                    .map_err(|e| fail(e.to_string()))?;
                    Ok(Link::Ws(Box::new(ws)))
                }
                "ssl" | "mqtts" | "tls" => {
                    let host = u.host_str().ok_or_else(|| fail("no host".into()))?.to_string();
                    let tcp = TcpStream::connect((host.as_str(), u.port().unwrap_or(443)))
                        .await
                        .map_err(|e| fail(e.to_string()))?;
                    let name = rustls::pki_types::ServerName::try_from(host).map_err(|e| fail(e.to_string()))?;
                    let s = tokio_rustls::TlsConnector::from(Arc::clone(&tls))
                        .connect(name, tcp)
                        .await
                        .map_err(|e| fail(e.to_string()))?;
                    Ok(Link::Tls(Box::new(s)))
                }
                other => Err(fail(format!("no {other}:// broker"))),
            }
        })
        .await
        .map_err(|_| fail("no answer in time".into()))??;
        let mut client = Self { link, buf: Vec::new() };
        client
            .send(&Packet::Connect {
                client_id: client_id.into(),
                username: username.into(),
                password: password.into(),
                keepalive: 60,
            })
            .await?;
        match tokio::time::timeout(CONNECT_WAIT, client.next()).await {
            Err(_) => Err(fail("no CONNACK in time".into())),
            Ok(Ok(Packet::ConnAck { code: 0 })) => Ok(client),
            Ok(Ok(Packet::ConnAck { code: 4 | 5 })) => Err(MqttError::Refused),
            Ok(Ok(p)) => Err(fail(format!("an answer that isn't CONNACK: {p:?}"))),
            Ok(Err(e)) => Err(e),
        }
    }

    pub async fn send(&mut self, p: &Packet) -> Result<(), MqttError> {
        let bytes = p.encode();
        match &mut self.link {
            Link::Ws(ws) => ws
                .send(Message::Binary(bytes.into()))
                .await
                .map_err(|e| MqttError::Failed(e.to_string())),
            Link::Tls(s) => s.write_all(&bytes).await.map_err(|e| MqttError::Failed(e.to_string())),
        }
    }

    /// The next packet from the broker.
    pub async fn next(&mut self) -> Result<Packet, MqttError> {
        loop {
            if let Some(p) = Packet::take(&mut self.buf).map_err(MqttError::Failed)? {
                return Ok(p);
            }
            match &mut self.link {
                Link::Ws(ws) => match ws.next().await {
                    Some(Ok(Message::Binary(b))) => self.buf.extend_from_slice(&b),
                    Some(Ok(Message::Close(_))) | None => return Err(MqttError::Failed("the broker closed".into())),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(MqttError::Failed(e.to_string())),
                },
                Link::Tls(s) => {
                    let mut chunk = [0u8; 8192];
                    let n = s.read(&mut chunk).await.map_err(|e| MqttError::Failed(e.to_string()))?;
                    if n == 0 {
                        return Err(MqttError::Failed("the broker closed".into()));
                    }
                    self.buf.extend_from_slice(&chunk[..n]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_round_trip() {
        for p in [
            Packet::Connect {
                client_id: "user_u1_123".into(),
                username: "u1".into(),
                password: "tok".into(),
                keepalive: 60,
            },
            Packet::ConnAck { code: 0 },
            Packet::Subscribe {
                id: 1,
                topics: vec!["u/u1/in/#".into(), "d/X1/out/cameras/C1/#".into()],
            },
            Packet::SubAck {
                id: 1,
                codes: vec![0, 0x80],
            },
            Packet::Publish {
                topic: "d/X1/out/cameras/C1/is".into(),
                payload: vec![b'{'; 300],
                id: None,
            },
            Packet::Publish {
                topic: "t".into(),
                payload: b"x".to_vec(),
                id: Some(7),
            },
            Packet::PubAck { id: 7 },
            Packet::PingReq,
            Packet::PingResp,
        ] {
            let mut buf = p.encode();
            buf.extend_from_slice(&[0xc0]);
            assert_eq!(Packet::take(&mut buf).unwrap(), Some(p.clone()));
            assert_eq!(buf, [0xc0], "the next packet's start stays");
            assert_eq!(Packet::take(&mut buf).unwrap(), None, "not all there yet");
        }
    }

    #[test]
    fn filters_match_as_mqtt_says() {
        assert!(matches("u/u1/in/#", "u/u1/in/feed/live"));
        assert!(matches("d/+/out/cameras/C1/#", "d/X1/out/cameras/C1/is"));
        assert!(!matches("d/X1/out/cameras/C1/#", "d/X1/out/cameras/C2/is"));
        assert!(matches("a/b", "a/b") && !matches("a/b", "a/b/c"));
    }
}
