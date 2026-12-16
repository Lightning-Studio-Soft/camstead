//! Tuya's message service (ADR 0067): device reports pushed to the project
//! through Apache Pulsar, read over Pulsar's WebSocket consumer API (ported
//! from tuya-connector-python's `openpulsar.py` and tuya-pulsar-sdk-java's
//! decryptors, both MIT; see NOTICE):
//!
//! - `wss://mqe.<dc>:8285/ws/v2/consumer/persistent/{accessId}/out/event/
//!   {accessId}-sub?ackTimeoutMillis=3000&subscriptionType=Failover`, with
//!   the headers `username` (the Access ID) and `password` (the hex MD5 of
//!   the Access ID and the secret's hex MD5, its characters 8 to 24).
//!   **Certificates are checked** (Tuya's SDKs turn the check off; the
//!   service's certificate is a public one for `*.tuyaus.com`).
//! - Each frame is a Pulsar message: `messageId`, `payload` (base64 of
//!   Tuya's JSON: `data`, `protocol`, `pv`, `sign`, `t`), `properties`
//!   (`em`: `aes_gcm` or `aes_ecb`). `data` is base64 of AES-128 under the
//!   secret's characters 8 to 24: GCM with a 12-byte nonce first and the
//!   tag last, or ECB with PKCS#7 padding. Every message is acknowledged
//!   (`{"messageId": …}`) once read, whatever it says.
//! - Failover: a second consumer of the same project waits until the first
//!   leaves, so one hub per project gets the events.

use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::aead::{AES_128_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::cipher::{AES_128, DecryptingKey, DecryptionContext, EncryptingKey, UnboundCipherKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use futures::{SinkExt, StreamExt};
use md5::{Digest, Md5};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use url::Url;

use crate::auth::Login;

/// The production channel (Tuya's test devices report on `event-test`).
pub const ENV: &str = "event";
const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// A WebSocket ping this often keeps the connection (the SDK's 30 s).
pub const PING_EVERY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MqError {
    /// The service refused the project's login (a wrong secret, or the
    /// message service isn't on for the project).
    #[error("Tuya's message service refused the project ({0})")]
    Refused(u16),
    #[error("Tuya's message service: {0}")]
    Failed(String),
}

/// The password Tuya's message service takes for a project.
pub fn password(access_id: &str, secret: &str) -> String {
    let inner = hex::encode(Md5::digest(secret.as_bytes()));
    let outer = hex::encode(Md5::digest(format!("{access_id}{inner}").as_bytes()));
    outer[8..24].to_string()
}

/// The consumer's address for the project at the service `base`.
pub fn consumer_url(base: &Url, access_id: &str, env: &str) -> Result<Url, MqError> {
    let path = format!("ws/v2/consumer/persistent/{access_id}/out/{env}/{access_id}-sub");
    let mut u = base.join(&path).map_err(|_| MqError::Failed("a bad address".into()))?;
    u.set_query(Some("ackTimeoutMillis=3000&subscriptionType=Failover"));
    Ok(u)
}

/// The messages' AES-128 key: the secret's characters 8 to 24.
fn key(secret: &str) -> Result<&[u8], MqError> {
    secret
        .as_bytes()
        .get(8..24)
        .ok_or_else(|| MqError::Failed("the secret is too short for Tuya's message key".into()))
}

/// Opens a message's `data` (base64) with the project's secret: `em`
/// `aes_gcm`, else ECB (the older messages, and the default).
pub fn decrypt(data_b64: &str, secret: &str, em: Option<&str>) -> Result<Vec<u8>, MqError> {
    let raw = B64
        .decode(data_b64.trim())
        .map_err(|_| MqError::Failed("a message's data isn't base64".into()))?;
    let key = key(secret)?;
    let bad = || MqError::Failed("a message didn't open with the project's key".into());
    if em == Some("aes_gcm") {
        if raw.len() < NONCE_LEN + 16 {
            return Err(bad());
        }
        let k = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, key).map_err(|_| bad())?);
        let nonce = Nonce::try_assume_unique_for_key(&raw[..NONCE_LEN]).map_err(|_| bad())?;
        let mut body = raw[NONCE_LEN..].to_vec();
        let plain = k.open_in_place(nonce, Aad::empty(), &mut body).map_err(|_| bad())?;
        return Ok(plain.to_vec());
    }
    if raw.is_empty() || !raw.len().is_multiple_of(16) {
        return Err(bad());
    }
    let k = DecryptingKey::ecb(UnboundCipherKey::new(&AES_128, key).map_err(|_| bad())?).map_err(|_| bad())?;
    let mut body = raw;
    k.decrypt(&mut body, DecryptionContext::None).map_err(|_| bad())?;
    let pad = usize::from(*body.last().ok_or_else(bad)?);
    if pad == 0 || pad > 16 || pad > body.len() || body[body.len() - pad..].iter().any(|b| usize::from(*b) != pad) {
        return Err(bad());
    }
    body.truncate(body.len() - pad);
    Ok(body)
}

/// Seals `plain` as Tuya does (the fake cloud's messages; tests): base64 of
/// GCM (`gcm`, a random nonce first) or ECB with PKCS#7.
pub fn encrypt(plain: &[u8], secret: &str, gcm: bool) -> Result<String, MqError> {
    let key = key(secret)?;
    let bad = || MqError::Failed("sealing failed".into());
    if gcm {
        let nonce: [u8; NONCE_LEN] = rand::random();
        let k = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, key).map_err(|_| bad())?);
        let mut body = plain.to_vec();
        k.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut body)
            .map_err(|_| bad())?;
        let mut out = nonce.to_vec();
        out.extend(body);
        return Ok(B64.encode(out));
    }
    let pad = 16 - plain.len() % 16;
    let mut body = plain.to_vec();
    body.extend(std::iter::repeat_n(pad as u8, pad));
    let k = EncryptingKey::ecb(UnboundCipherKey::new(&AES_128, key).map_err(|_| bad())?).map_err(|_| bad())?;
    k.encrypt(&mut body).map_err(|_| bad())?;
    Ok(B64.encode(body))
}

/// One Pulsar message as the WebSocket consumer sends it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    message_id: String,
    #[serde(default)]
    payload: String,
    #[serde(default)]
    properties: Value,
}

/// Tuya's JSON inside a message's payload.
#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(default)]
    data: String,
    #[serde(default)]
    protocol: i64,
    #[serde(default)]
    t: i64,
}

/// One message, opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Received {
    /// Tuya's protocol: 4 a device's data points, 20 a device's events
    /// (`bizCode`: online, offline, …).
    pub protocol: i64,
    /// When Tuya sent it (ms since 1970).
    pub t: i64,
    pub data: Value,
}

/// A frame of the consumer opened with the project's secret: its message
/// id (to acknowledge) and what it says (none for what doesn't read).
pub fn open(frame: &str, secret: &str) -> Option<(String, Option<Received>)> {
    let f: Frame = serde_json::from_str(frame).ok()?;
    let read = || -> Option<Received> {
        let payload = B64.decode(f.payload.trim()).ok()?;
        let env: Envelope = serde_json::from_slice(&payload).ok()?;
        let em = f.properties["em"].as_str();
        let plain = decrypt(&env.data, secret, em).ok()?;
        Some(Received {
            protocol: env.protocol,
            t: env.t,
            data: serde_json::from_slice(&plain).ok()?,
        })
    };
    Some((f.message_id.clone(), read()))
}

/// A frame as the consumer sends it, for `plain` (the fake cloud's).
pub fn frame(message_id: &str, plain: &Value, protocol: i64, t_ms: i64, secret: &str, gcm: bool) -> Result<String, MqError> {
    let data = encrypt(plain.to_string().as_bytes(), secret, gcm)?;
    let payload = json!({ "data": data, "protocol": protocol, "pv": "2.0", "sign": "", "t": t_ms });
    Ok(json!({
        "messageId": message_id,
        "payload": B64.encode(payload.to_string()),
        "properties": { "em": if gcm { "aes_gcm" } else { "aes_ecb" } },
        "publishTime": "",
        "redeliveryCount": 0,
    })
    .to_string())
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

/// A project's consumer, connected.
pub struct Consumer {
    ws: Ws,
    secret: String,
    ping: tokio::time::Interval,
}

impl Consumer {
    /// Connects to the service at `base` (`wss://…:8285/`; `ws://` for the
    /// fake) as the project; `tls` checks the service's certificate.
    pub async fn connect(base: &Url, login: &Login, tls: Arc<rustls::ClientConfig>) -> Result<Self, MqError> {
        let url = consumer_url(base, &login.access_id, ENV)?;
        let mut req = url.as_str().into_client_request().map_err(|e| MqError::Failed(e.to_string()))?;
        let h = req.headers_mut();
        h.insert(
            "username",
            login.access_id.parse().map_err(|_| MqError::Failed("a bad Access ID".into()))?,
        );
        h.insert("password", password(&login.access_id, &login.secret).parse().expect("hex"));
        let connector = (url.scheme() == "wss").then(|| tokio_tungstenite::Connector::Rustls(tls));
        let (ws, _) = tokio::time::timeout(
            CONNECT_WAIT,
            tokio_tungstenite::connect_async_tls_with_config(req, None, false, connector),
        )
        .await
        .map_err(|_| MqError::Failed("no answer in time".into()))?
        .map_err(|e| match e {
            tokio_tungstenite::tungstenite::Error::Http(r) => MqError::Refused(r.status().as_u16()),
            e => MqError::Failed(e.to_string()),
        })?;
        let mut ping = tokio::time::interval(PING_EVERY);
        ping.reset();
        Ok(Self {
            ws,
            secret: login.secret.clone(),
            ping,
        })
    }

    /// The next message (acknowledged); none for one that doesn't read.
    pub async fn next(&mut self) -> Result<Option<Received>, MqError> {
        loop {
            tokio::select! {
                m = self.ws.next() => match m {
                    None => return Err(MqError::Failed("the connection closed".into())),
                    Some(Err(e)) => return Err(MqError::Failed(e.to_string())),
                    Some(Ok(Message::Text(t))) => {
                        let Some((id, received)) = open(t.as_str(), &self.secret) else { continue };
                        self.ws
                            .send(Message::text(json!({ "messageId": id }).to_string()))
                            .await
                            .map_err(|e| MqError::Failed(e.to_string()))?;
                        return Ok(received);
                    }
                    Some(Ok(Message::Close(_))) => return Err(MqError::Failed("the service closed the connection".into())),
                    Some(Ok(_)) => {}
                },
                _ = self.ping.tick() => {
                    self.ws.send(Message::Ping(Vec::new().into())).await.map_err(|e| MqError::Failed(e.to_string()))?;
                }
            }
        }
    }

    pub async fn close(mut self) {
        let _ = self.ws.close(None).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "not-a-real-tuya-secret-000000001";

    #[test]
    fn the_password_is_the_sdks() {
        // md5("abc" + md5("secret")) = md5("abc5ebe2294ecd0e0f08eab7690d2a6ee69"), characters 8 to 24.
        let inner = hex::encode(Md5::digest(b"secret"));
        assert_eq!(inner, "5ebe2294ecd0e0f08eab7690d2a6ee69");
        let outer = hex::encode(Md5::digest(format!("abc{inner}").as_bytes()));
        assert_eq!(password("abc", "secret"), outer[8..24]);
        assert_eq!(password("abc", "secret").len(), 16);
    }

    #[test]
    fn the_consumers_address() {
        let u = consumer_url(&Url::parse("wss://mqe.tuyaus.com:8285/").unwrap(), "fakeid", ENV).unwrap();
        assert_eq!(
            u.as_str(),
            "wss://mqe.tuyaus.com:8285/ws/v2/consumer/persistent/fakeid/out/event/fakeid-sub?ackTimeoutMillis=3000&subscriptionType=Failover"
        );
    }

    #[test]
    fn messages_open_with_gcm_and_ecb_and_nothing_else() {
        let plain = json!({"devId": "vdevo1", "status": [{"code": "movement_detect_pic", "value": "x"}]});
        for gcm in [true, false] {
            let f = frame("CAMQADAA", &plain, 4, 1_700_000_000_000, SECRET, gcm).unwrap();
            let (id, r) = open(&f, SECRET).unwrap();
            assert_eq!(id, "CAMQADAA");
            let r = r.unwrap();
            assert_eq!((r.protocol, r.t), (4, 1_700_000_000_000));
            assert_eq!(r.data, plain);
            // Another project's secret: acknowledged, but nothing read.
            // (The key is the secret's characters 8 to 24: these differ there.)
            let (_, other) = open(&f, "another-project-secret-000000009").unwrap();
            assert!(other.is_none());
        }
        // The ECB key is the secret's characters 8 to 24, PKCS#7 padded:
        // 16 bytes of plain text take two blocks.
        let sealed = encrypt(b"0123456789abcdef", SECRET, false).unwrap();
        assert_eq!(B64.decode(&sealed).unwrap().len(), 32);
        assert_eq!(decrypt(&sealed, SECRET, Some("aes_ecb")).unwrap(), b"0123456789abcdef");
        assert!(decrypt("not base64!", SECRET, None).is_err());
        assert!(open("not json", SECRET).is_none());
        assert!(key("short").is_err());
    }
}
