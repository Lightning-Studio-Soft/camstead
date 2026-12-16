//! Push relay (`contracts/push.md`): `POST /v1/relay/push`.

use serde::{Deserialize, Serialize};

/// The hub id header.
pub const HUB_HEADER: &str = "x-camstead-hub";
/// base64url Ed25519 over [`push_signing_input`].
pub const SIGNATURE_HEADER: &str = "x-camstead-signature";
/// Unix seconds; must be within ±300 s of the server clock.
pub const TIMESTAMP_HEADER: &str = "x-camstead-timestamp";
/// Prefix of the signature input.
pub const PUSH_PREFIX: &str = "camstead-push:";

/// The exact bytes a hub signs for `POST /v1/relay/push`:
/// `camstead-push:<timestamp>:<hex SHA-256 of the raw body>`, where
/// `timestamp` is the `X-Camstead-Timestamp` value as sent (unix seconds).
/// Signing the timestamp means a captured request can't be replayed after
/// the ±300 s window.
pub fn push_signing_input(timestamp: &str, body: &[u8]) -> String {
    use sha2::Digest as _;
    format!(
        "{PUSH_PREFIX}{timestamp}:{}",
        hex::encode(sha2::Sha256::digest(body))
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRequest {
    pub messages: Vec<PushMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PushProvider {
    Fcm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PushPriority {
    #[default]
    High,
    Normal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushMessage {
    pub provider: PushProvider,
    pub token: String,
    #[serde(default)]
    pub priority: PushPriority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapse_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_seconds: Option<u32>,
    /// base64url `ephemeralPublicKey(32) || nonce(12) || ChaCha20-Poly1305(...)`
    /// (contracts/push.md).
    pub ciphertext: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushStatus {
    Sent,
    /// The hub must drop this token.
    InvalidToken,
    RateLimited,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushResult {
    pub status: PushStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushResponse {
    pub results: Vec<PushResult>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn signing_input_covers_timestamp_and_body() {
        assert_eq!(
            push_signing_input("1759608912", b"abc"),
            "camstead-push:1759608912:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(
            push_signing_input("1759608913", b"abc"),
            push_signing_input("1759608912", b"abc")
        );
    }

    #[test]
    fn contract_shapes() {
        let req: PushRequest = serde_json::from_value(json!({ "messages": [{
            "provider": "fcm", "token": "t", "priority": "high",
            "collapseKey": "camera-1", "ttlSeconds": 600, "ciphertext": "AA"
        }]}))
        .unwrap();
        assert_eq!(req.messages[0].ttl_seconds, Some(600));
        let resp = PushResponse {
            results: vec![
                PushResult {
                    status: PushStatus::Sent,
                },
                PushResult {
                    status: PushStatus::InvalidToken,
                },
            ],
        };
        assert_eq!(
            serde_json::to_value(resp).unwrap(),
            json!({ "results": [{ "status": "sent" }, { "status": "invalid_token" }] })
        );
    }
}
