//! A maker's camera as a WebRTC peer of the hub (feature `webrtc`), for
//! video through the maker's cloud: the hub is a receive-only str0m client
//! ([`rtc`]) on either side of the offer, reaching the camera directly or
//! through the maker's TURN relay ([`stun`], [`turn`]), signalled by the
//! maker's own servers or as a viewer of an Amazon Kinesis Video Streams
//! channel the maker signed ([`kvs`]). SimpliSafe's newer cameras (ADR
//! 0068) and Wyze's (ADR 0070) stream this way. `sender` (feature
//! `testing`) is the fakes' camera: a str0m sender of a test pattern and an
//! Opus tone.
//!
//! Written for SimpliSafe (ADR 0068) and shared since Wyze (ADR 0070); the
//! Kinesis messages as AWS documents them.

pub mod kvs;
pub mod rtc;
#[cfg(feature = "testing")]
pub mod sender;
pub mod stun;
pub mod turn;

use serde_json::Value;

/// The hub's user agent on a maker's signalling sockets.
pub const USER_AGENT: &str = concat!("Camstead-Hub/", env!("CARGO_PKG_VERSION"));

/// A STUN or TURN server for a live view.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct IceServer {
    pub urls: Vec<String>,
    pub username: String,
    pub credential: String,
}

impl std::fmt::Debug for IceServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IceServer").field("urls", &self.urls).finish_non_exhaustive()
    }
}

impl IceServer {
    /// An ICE server as JavaScript's `RTCIceServer` writes it (`urls`, a
    /// string or a list; `username`; `credential`), or with `url` and
    /// `password` as some makers do.
    pub fn from_json(v: &Value) -> Option<Self> {
        let urls = match v.get("urls").or_else(|| v.get("url")).unwrap_or(&Value::Null) {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            _ => Vec::new(),
        };
        (!urls.is_empty()).then(|| Self {
            urls,
            username: v["username"].as_str().unwrap_or_default().to_string(),
            credential: v["credential"].as_str().or(v["password"].as_str()).unwrap_or_default().to_string(),
        })
    }
}

/// A signalling socket's error in words that never show its address (a
/// signed one carries credentials).
pub fn ws_error(e: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error as E;
    match e {
        E::Http(r) => format!("refused ({})", r.status()),
        E::Io(e) => e.kind().to_string(),
        E::ConnectionClosed | E::AlreadyClosed => "closed".into(),
        _ => "failed".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ice_servers_either_way() {
        let a = IceServer::from_json(&json!({"urls": ["turn:192.0.2.1:3478"], "username": "u", "credential": "c"})).unwrap();
        assert_eq!((a.urls.len(), a.username.as_str(), a.credential.as_str()), (1, "u", "c"));
        let b = IceServer::from_json(&json!({"url": "stun:stun.example:443"})).unwrap();
        assert_eq!(b.urls, ["stun:stun.example:443"]);
        let c = IceServer::from_json(&json!({"url": "turn:x", "username": "u", "password": "secret-cred"})).unwrap();
        assert_eq!(c.credential, "secret-cred");
        assert!(IceServer::from_json(&json!({"username": "u"})).is_none());
        assert!(!format!("{c:?}").contains("secret-cred"), "never printed");
    }
}
