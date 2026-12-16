//! Rendezvous frames (`contracts/signaling.md`). Every frame is a JSON text
//! frame `{ "type": "...", ... }`; unknown types decode as `Unknown` and are
//! ignored.
//!
//! The server forwards `envelope` objects untouched (it never verifies
//! them: they are signed end to end), so it keeps them as raw JSON.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Timestamp;

/// Prefix of the hub's `hello` signature input: `camstead-rv-hub:<nonce>`.
pub const HUB_HELLO_PREFIX: &str = "camstead-rv-hub:";
/// Prefix of an envelope's signature input.
pub const ENVELOPE_PREFIX: &str = "camstead-rv:";

/// The bytes a hub signs to answer a challenge (UTF-8 of
/// `camstead-rv-hub:` followed by the nonce exactly as sent, base64url).
pub fn hub_hello_message(nonce: &str) -> String {
    format!("{HUB_HELLO_PREFIX}{nonce}")
}

/// The bytes an endpoint signs for an envelope:
/// `camstead-rv:<sessionId>:<seq>:<body>`.
pub fn envelope_message(session_id: &str, seq: u64, body: &str) -> String {
    format!("{ENVELOPE_PREFIX}{session_id}:{seq}:{body}")
}

/// Frames a hub or a device sends to the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ClientFrame {
    /// Hub → server, answering `challenge`.
    Hello {
        hub_id: String,
        public_key: String,
        signature: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    /// Device → server: open a session with a hub.
    Connect {
        hub_id: String,
        session_id: String,
        envelope: Value,
    },
    /// Either side → server: a message for the other end of a session.
    Signal {
        session_id: String,
        envelope: Value,
    },
    Ping,
    Pong,
    /// Any other `type` (ignored).
    #[serde(other)]
    Unknown,
}

/// Frames the server sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ServerFrame {
    /// Server → hub, first frame on `/v1/hub`.
    Challenge {
        nonce: String,
    },
    /// Server → hub: `hello` accepted.
    Ready,
    Pong,
    /// Server → hub: a device opened a session.
    Connect {
        session_id: String,
        envelope: Value,
    },
    /// Server → either side: the other end's message.
    Signal {
        session_id: String,
        envelope: Value,
    },
    /// Server → hub: its owner's plan may have changed; the hub asks
    /// `GET /v1/homes/plan` (contracts/homes.md §9). Carries nothing else.
    /// Hubs from before it ignore it (an unknown type).
    Plan,
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        code: String,
    },
}

impl ServerFrame {
    pub fn error(code: &str) -> Self {
        ServerFrame::Error {
            session_id: None,
            code: code.to_string(),
        }
    }

    pub fn session_error(session_id: &str, code: &str) -> Self {
        ServerFrame::Error {
            session_id: Some(session_id.to_string()),
            code: code.to_string(),
        }
    }
}

/// Error codes in `error` frames.
pub mod codes {
    /// The device asked for a hub that isn't connected (contract).
    pub const HUB_OFFLINE: &str = "hub_offline";
    /// A hub id came back with a different public key (contract); closed.
    pub const HUB_KEY_MISMATCH: &str = "hub_key_mismatch";
    /// `hello` signature didn't verify, or the key isn't 32 bytes; closed.
    pub const BAD_SIGNATURE: &str = "bad_signature";
    /// Not JSON, or a known type with missing/invalid fields.
    pub const BAD_FRAME: &str = "bad_frame";
    /// More than 64 KiB.
    pub const FRAME_TOO_LARGE: &str = "frame_too_large";
    /// More than 20 frames in one second; the frame was dropped.
    pub const RATE_LIMITED: &str = "rate_limited";
    /// A hub frame before `hello` was accepted.
    pub const NOT_READY: &str = "not_ready";
    /// `signal` for a session the server doesn't know (expired, or the
    /// other side left).
    pub const UNKNOWN_SESSION: &str = "unknown_session";
    /// `connect` reused a session id that belongs to another connection.
    pub const SESSION_TAKEN: &str = "session_taken";
    /// The frame isn't allowed on this endpoint (e.g. `hello` on `/v1/device`).
    pub const WRONG_ENDPOINT: &str = "wrong_endpoint";
    /// The same hub connected again; this older connection is closed.
    pub const REPLACED: &str = "replaced";
}

/// An end-to-end signed envelope (only the endpoints read or verify it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub from: String,
    pub seq: u64,
    pub sent_at: Timestamp,
    /// base64url of the UTF-8 JSON body.
    pub body: String,
    /// base64url Ed25519 over [`envelope_message`].
    pub signature: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn client_frames_decode_and_unknown_types_are_ignored() {
        let hello: ClientFrame = serde_json::from_value(json!({
            "type": "hello", "hubId": "h", "publicKey": "k", "signature": "s", "version": "0.1.0"
        }))
        .unwrap();
        assert!(matches!(hello, ClientFrame::Hello { ref hub_id, .. } if hub_id == "h"));
        let connect: ClientFrame = serde_json::from_value(json!({
            "type": "connect", "hubId": "h", "sessionId": "s", "envelope": { "seq": 1 }
        }))
        .unwrap();
        assert!(
            matches!(connect, ClientFrame::Connect { ref envelope, .. } if envelope["seq"] == 1)
        );
        let other: ClientFrame =
            serde_json::from_value(json!({ "type": "future-thing", "x": 1 })).unwrap();
        assert_eq!(other, ClientFrame::Unknown);
        assert_eq!(
            serde_json::from_value::<ClientFrame>(json!({ "type": "ping" })).unwrap(),
            ClientFrame::Ping
        );
    }

    #[test]
    fn server_frames_match_the_contract() {
        assert_eq!(
            serde_json::to_value(ServerFrame::Challenge { nonce: "n".into() }).unwrap(),
            json!({ "type": "challenge", "nonce": "n" })
        );
        assert_eq!(
            serde_json::to_value(ServerFrame::Ready).unwrap(),
            json!({ "type": "ready" })
        );
        assert_eq!(
            serde_json::to_value(ServerFrame::error(codes::HUB_KEY_MISMATCH)).unwrap(),
            json!({ "type": "error", "code": "hub_key_mismatch" })
        );
        assert_eq!(
            serde_json::to_value(ServerFrame::session_error("s1", codes::HUB_OFFLINE)).unwrap(),
            json!({ "type": "error", "sessionId": "s1", "code": "hub_offline" })
        );
        assert_eq!(
            serde_json::to_value(ServerFrame::Signal {
                session_id: "s".into(),
                envelope: json!({ "seq": 2 })
            })
            .unwrap(),
            json!({ "type": "signal", "sessionId": "s", "envelope": { "seq": 2 } })
        );
        assert_eq!(
            serde_json::to_value(ServerFrame::Plan).unwrap(),
            json!({ "type": "plan" })
        );
    }

    #[test]
    fn signing_inputs() {
        assert_eq!(hub_hello_message("abc"), "camstead-rv-hub:abc");
        assert_eq!(
            envelope_message("s1", 3, "Ym9keQ"),
            "camstead-rv:s1:3:Ym9keQ"
        );
    }
}
