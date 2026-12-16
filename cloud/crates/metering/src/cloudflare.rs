//! Cloudflare Realtime TURN (checked against developers.cloudflare.com on
//! 2026-10-09):
//!
//! - Generate: `POST https://rtc.live.cloudflare.com/v1/turn/keys/{keyId}/credentials/generate-ice-servers`,
//!   `Authorization: Bearer <key API token>`, body
//!   `{"ttl": <seconds, at most 48 h>, "customIdentifier": "<tag>"}`,
//!   `201` with `{"iceServers": [{stun}, {urls, username, credential}]}`.
//!   The identifier is at most 32 ASCII characters (docs of 2026-12-14), so
//!   a hub goes by its [`tag`]. The older `/credentials/generate` answers
//!   `iceServers` as one object; both shapes are accepted.
//! - Revoke: `POST …/credentials/{username}/revoke`, `204`. Billing stops
//!   at once and the allocation drops shortly after.
//! - Usage: GraphQL `callsTurnUsageAdaptiveGroups` ([`crate::usage`]).
//!
//! The TURN key's token and the analytics token never reach a log line.

use std::time::Duration;

use async_trait::async_trait;
use camstead_domain::turn::IceServer;
use camstead_platform::error::ApiError;
use camstead_relay::turn::TurnProvider;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::usage::{CloudflareAnalytics, tag, truncate};

pub const CLOUDFLARE_RTC_BASE: &str = "https://rtc.live.cloudflare.com";

/// SSM `/camstead/<env>/cloudflare/turn`.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudflareConfig {
    pub account_id: String,
    pub key_id: String,
    pub key_token: String,
    pub analytics_token: String,
}

impl std::fmt::Debug for CloudflareConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudflareConfig")
            .field("account_id", &self.account_id)
            .field("key_id", &self.key_id)
            .field("key_token", &"<redacted>")
            .field("analytics_token", &"<redacted>")
            .finish()
    }
}

fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl CloudflareConfig {
    /// Parses the SSM value; the error names the problem, never a secret.
    pub fn parse(raw: &str) -> Result<Self, String> {
        // serde's message can quote a value: never pass it on.
        let cfg: Self = serde_json::from_str(raw).map_err(|_| {
            "not the expected JSON {accountId, keyId, keyToken, analyticsToken}".to_string()
        })?;
        let token =
            |t: &str| !t.is_empty() && t.len() <= 1024 && t.chars().all(|c| c.is_ascii_graphic());
        for (name, ok) in [
            ("accountId", plain(cfg.account_id.trim())),
            ("keyId", plain(cfg.key_id.trim())),
            ("keyToken", token(cfg.key_token.trim())),
            ("analyticsToken", token(cfg.analytics_token.trim())),
        ] {
            if !ok {
                return Err(format!("{name} is missing or malformed"));
            }
        }
        Ok(Self {
            account_id: cfg.account_id.trim().to_string(),
            key_id: cfg.key_id.trim().to_string(),
            key_token: cfg.key_token.trim().to_string(),
            analytics_token: cfg.analytics_token.trim().to_string(),
        })
    }

    pub fn turn(&self) -> Result<CloudflareTurn, ApiError> {
        CloudflareTurn::new(&self.key_id, &self.key_token)
    }

    pub fn analytics(&self) -> Result<CloudflareAnalytics, ApiError> {
        CloudflareAnalytics::new(&self.account_id, &self.analytics_token)
    }
}

pub struct CloudflareTurn {
    http: reqwest::Client,
    base: String,
    key_id: String,
    key_token: String,
}

impl std::fmt::Debug for CloudflareTurn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudflareTurn")
            .field("base", &self.base)
            .field("key_id", &self.key_id)
            .field("key_token", &"<redacted>")
            .finish()
    }
}

impl CloudflareTurn {
    pub fn new(key_id: &str, key_token: &str) -> Result<Self, ApiError> {
        Self::with_base(key_id, key_token, CLOUDFLARE_RTC_BASE)
    }

    /// With another host (tests point it at a mock server).
    pub fn with_base(key_id: &str, key_token: &str, base: &str) -> Result<Self, ApiError> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .map_err(ApiError::internal)?,
            base: base.trim_end_matches('/').to_string(),
            key_id: key_id.to_string(),
            key_token: key_token.to_string(),
        })
    }

    fn url(&self, rest: &str) -> String {
        format!(
            "{}/v1/turn/keys/{}/credentials/{rest}",
            self.base, self.key_id
        )
    }
}

/// The TURN entries of a generate answer (an array, or the single object
/// `/credentials/generate` returns), without STUN entries (the cloud lists
/// its own STUN first) and without port-53 URLs, which browsers block and
/// which only make ICE wait for a timeout.
pub fn turn_entries(answer: &Value) -> Vec<IceServer> {
    let servers: Vec<Value> = match &answer["iceServers"] {
        Value::Array(a) => a.clone(),
        o @ Value::Object(_) => vec![o.clone()],
        _ => vec![],
    };
    servers
        .into_iter()
        .filter_map(|s| {
            let username = s["username"].as_str()?.to_string();
            let credential = s["credential"].as_str()?.to_string();
            let urls: Vec<String> = match &s["urls"] {
                Value::String(u) => vec![u.clone()],
                Value::Array(a) => a
                    .iter()
                    .filter_map(|u| u.as_str().map(String::from))
                    .collect(),
                _ => vec![],
            };
            let urls: Vec<String> = urls
                .into_iter()
                .filter(|u| u.starts_with("turn:") || u.starts_with("turns:"))
                .filter(|u| !u.split('?').next().unwrap_or(u).ends_with(":53"))
                .collect();
            (!urls.is_empty()).then_some(IceServer {
                urls,
                username: Some(username),
                credential: Some(credential),
            })
        })
        .collect()
}

#[async_trait]
impl TurnProvider for CloudflareTurn {
    async fn credentials(
        &self,
        identifier: &str,
        ttl_secs: u32,
    ) -> Result<Vec<IceServer>, ApiError> {
        let resp = self
            .http
            .post(self.url("generate-ice-servers"))
            .bearer_auth(&self.key_token)
            .json(&json!({ "ttl": ttl_secs, "customIdentifier": tag(identifier) }))
            .send()
            .await
            .map_err(|e| ApiError::provider(format!("cloudflare turn: {e}")))?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(ApiError::provider(format!(
                "cloudflare turn {status}: {}",
                truncate(&body)
            )));
        }
        let answer: Value = serde_json::from_str(&body)
            .map_err(|e| ApiError::provider(format!("cloudflare turn answer: {e}")))?;
        let servers = turn_entries(&answer);
        if servers.is_empty() {
            return Err(ApiError::provider("cloudflare turn: no TURN servers"));
        }
        Ok(servers)
    }

    async fn revoke(&self, username: &str) -> Result<(), ApiError> {
        if !plain(username) {
            return Err(ApiError::internal("cloudflare revoke: odd username"));
        }
        let resp = self
            .http
            .post(self.url(&format!("{username}/revoke")))
            .bearer_auth(&self.key_token)
            .send()
            .await
            .map_err(|e| ApiError::provider(format!("cloudflare revoke: {e}")))?;
        match resp.status().as_u16() {
            200..=299 => Ok(()),
            // Already gone (expired or revoked): nothing left to stop.
            404 => Ok(()),
            s => Err(ApiError::provider(format!("cloudflare revoke {s}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const USERNAME: &str = "bc91b63e2b5d759f8eb9f3b58062439e0a0e15893d76317d833265ad08d6631099ce7c7087caabb31ad3e1c386424e3e";

    /// The documented 201 answer.
    fn documented() -> Value {
        json!({ "iceServers": [
            { "urls": ["stun:stun.cloudflare.com:3478", "stun:stun.cloudflare.com:53"] },
            { "urls": [
                "turn:turn.cloudflare.com:3478?transport=udp",
                "turn:turn.cloudflare.com:53?transport=udp",
                "turn:turn.cloudflare.com:3478?transport=tcp",
                "turn:turn.cloudflare.com:80?transport=tcp",
                "turns:turn.cloudflare.com:5349?transport=tcp",
                "turns:turn.cloudflare.com:443?transport=tcp"
              ],
              "username": USERNAME,
              "credential": "ebd71f1d3edbc2b0edae3cd5a6d82284aeb5c3b8fdaa9b8e3bf9cec683e0d45fe9f5b44e5145db3300f06c250a15b4a0" }
        ]})
    }

    #[tokio::test]
    async fn generate_tags_credentials_with_the_hub() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(
                "/v1/turn/keys/key123/credentials/generate-ice-servers",
            ))
            .and(header("authorization", "Bearer key-token"))
            .and(body_json(
                json!({ "ttl": 86400, "customIdentifier": "0192a8f00000700080000000000000a1" }),
            ))
            .respond_with(ResponseTemplate::new(201).set_body_json(documented()))
            .expect(1)
            .mount(&server)
            .await;
        let cf = CloudflareTurn::with_base("key123", "key-token", &server.uri()).unwrap();
        let servers = cf
            .credentials("0192a8f0-0000-7000-8000-0000000000a1", 86_400)
            .await
            .unwrap();
        assert_eq!(servers.len(), 1, "TURN only; the cloud adds STUN");
        assert_eq!(servers[0].username.as_deref(), Some(USERNAME));
        assert_eq!(
            servers[0].urls,
            vec![
                "turn:turn.cloudflare.com:3478?transport=udp",
                "turn:turn.cloudflare.com:3478?transport=tcp",
                "turn:turn.cloudflare.com:80?transport=tcp",
                "turns:turn.cloudflare.com:5349?transport=tcp",
                "turns:turn.cloudflare.com:443?transport=tcp",
            ]
        );
        assert!(!format!("{cf:?}").contains("key-token"));
    }

    #[tokio::test]
    async fn generate_failures_are_provider_errors() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(401).set_body_string("{\"error\":\"bad token\"}"))
            .mount(&server)
            .await;
        let cf = CloudflareTurn::with_base("k", "t", &server.uri()).unwrap();
        let err = cf.credentials("hub-1", 60).await.unwrap_err();
        assert_eq!(err.code, camstead_platform::ErrorCode::ProviderError);
    }

    #[tokio::test]
    async fn revoke_posts_the_username() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(format!(
                "/v1/turn/keys/key123/credentials/{USERNAME}/revoke"
            )))
            .and(header("authorization", "Bearer key-token"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/turn/keys/key123/credentials/gone/revoke"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/turn/keys/key123/credentials/broken/revoke"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let cf = CloudflareTurn::with_base("key123", "key-token", &server.uri()).unwrap();
        cf.revoke(USERNAME).await.unwrap();
        cf.revoke("gone").await.unwrap();
        assert!(cf.revoke("broken").await.is_err());
        assert!(cf.revoke("../x").await.is_err());
    }

    #[test]
    fn the_older_single_object_answer_works_too() {
        let v = json!({ "iceServers": { "urls": ["turn:turn.cloudflare.com:3478?transport=udp", "stun:stun.cloudflare.com:3478"],
            "username": "u", "credential": "c" } });
        let s = turn_entries(&v);
        assert_eq!(s.len(), 1);
        assert_eq!(
            s[0].urls,
            vec!["turn:turn.cloudflare.com:3478?transport=udp"]
        );
        assert!(turn_entries(&json!({})).is_empty());
    }

    #[test]
    fn config_parses_and_hides_its_tokens() {
        let cfg = CloudflareConfig::parse(
            r#"{"accountId":"acc","keyId":"key","keyToken":"tok-1","analyticsToken":"tok-2"}"#,
        )
        .unwrap();
        assert_eq!(cfg.key_id, "key");
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("tok-1") && !dbg.contains("tok-2"));
        let err = CloudflareConfig::parse(
            r#"{"accountId":"acc","keyId":"key","keyToken":"","analyticsToken":"tok-2"}"#,
        )
        .unwrap_err();
        assert_eq!(err, "keyToken is missing or malformed");
        let err = CloudflareConfig::parse(r#"{"keyToken":"secret-value","keyId":7}"#).unwrap_err();
        assert!(!err.contains("secret-value"), "{err}");
    }
}
