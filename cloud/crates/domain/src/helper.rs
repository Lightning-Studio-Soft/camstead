//! `GET /v1/helper`: where a helper's rendezvous lives, so a hub or a phone
//! needs a single helper URL (ADR 0014). Hosted, the HTTP and WebSocket APIs
//! are separate API Gateway endpoints; a self-hosted helper serves both.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperInfo {
    /// WebSocket URL; clients add `?role=hub` or `?role=device`.
    pub rendezvous_url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_round_trips() {
        let raw = include_str!("../../../../contracts/fixtures/signaling/helper.json");
        let info: HelperInfo = serde_json::from_str(raw).unwrap();
        assert_eq!(info.rendezvous_url, "wss://rendezvous.mycamstead.com");
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            serde_json::from_str::<serde_json::Value>(raw).unwrap()
        );
    }
}
