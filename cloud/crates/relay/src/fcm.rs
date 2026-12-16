//! Firebase Cloud Messaging HTTP v1 (APNs goes through FCM too).
//!
//! The sender authenticates with a Google service account: a signed JWT
//! assertion is exchanged for an OAuth access token, cached for the life of
//! the Lambda container and refreshed 5 minutes before it expires. When the
//! service account isn't configured the [`DisabledFcm`] sender logs and
//! drops messages; a missing Firebase project must never break a request.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use camstead_platform::error::ApiError;

pub const FCM_SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
pub const DEFAULT_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
pub const DEFAULT_FCM_BASE: &str = "https://fcm.googleapis.com";

/// The fields we need from a Google service-account key file.
#[derive(Debug, Clone, Deserialize)]
pub struct ServiceAccount {
    pub project_id: String,
    pub private_key: String,
    pub client_email: String,
    #[serde(default = "default_token_uri")]
    pub token_uri: String,
}

fn default_token_uri() -> String {
    DEFAULT_TOKEN_URI.to_string()
}

/// What happened to one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    /// FCM accepted it (`projects/…/messages/…`).
    Sent(String),
    /// The registration token is dead; the caller deletes the device.
    InvalidToken,
    /// Anything else (logged; not retried further).
    Failed(String),
    /// Push isn't configured in this environment.
    Disabled,
}

#[async_trait]
pub trait FcmSender: Send + Sync {
    /// Sends one FCM `message` object (see [`crate::push::fcm_message`]).
    async fn send(&self, message: &Value) -> SendOutcome;
}

/// Push not configured: log and drop.
pub struct DisabledFcm;

#[async_trait]
impl FcmSender for DisabledFcm {
    async fn send(&self, message: &Value) -> SendOutcome {
        tracing::info!(
            collapse = message["android"]["collapse_key"].as_str().unwrap_or(""),
            "push disabled (no FCM service account); message dropped"
        );
        SendOutcome::Disabled
    }
}

/// Records messages instead of sending them (local server and tests).
/// Tokens starting with `invalid-` are rejected as unregistered.
#[derive(Default)]
pub struct FakeFcm {
    sent: Mutex<Vec<Value>>,
    invalid: Mutex<HashSet<String>>,
}

impl FakeFcm {
    pub fn new() -> Self {
        Self::default()
    }

    /// Messages "sent" so far (oldest first).
    pub fn sent(&self) -> Vec<Value> {
        self.sent.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.sent.lock() {
            g.clear();
        }
    }

    /// Makes FCM reject `token` as unregistered from now on.
    pub fn invalidate(&self, token: &str) {
        if let Ok(mut g) = self.invalid.lock() {
            g.insert(token.to_string());
        }
    }
}

#[async_trait]
impl FcmSender for FakeFcm {
    async fn send(&self, message: &Value) -> SendOutcome {
        let token = message["token"].as_str().unwrap_or_default();
        let invalid = token.starts_with("invalid-")
            || self
                .invalid
                .lock()
                .map(|g| g.contains(token))
                .unwrap_or(false);
        if invalid {
            return SendOutcome::InvalidToken;
        }
        let mut sent = match self.sent.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        sent.push(message.clone());
        SendOutcome::Sent(format!("projects/local/messages/{}", sent.len()))
    }
}

struct CachedToken {
    token: String,
    refresh_at: Instant,
}

/// The real sender.
pub struct HttpFcm {
    http: reqwest::Client,
    account: ServiceAccount,
    key: EncodingKey,
    fcm_base: String,
    token: AsyncMutex<Option<CachedToken>>,
}

#[derive(Serialize)]
struct Assertion<'a> {
    iss: &'a str,
    scope: &'a str,
    aud: &'a str,
    iat: i64,
    exp: i64,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default = "default_expires_in")]
    expires_in: u64,
}

fn default_expires_in() -> u64 {
    3600
}

impl HttpFcm {
    pub fn new(account: ServiceAccount) -> Result<Self, ApiError> {
        Self::with_base(account, DEFAULT_FCM_BASE)
    }

    /// With a different FCM host (tests point this at a mock server; the
    /// token endpoint comes from the account's `token_uri`).
    pub fn with_base(account: ServiceAccount, fcm_base: &str) -> Result<Self, ApiError> {
        let key = EncodingKey::from_rsa_pem(account.private_key.as_bytes())
            .map_err(|e| ApiError::internal(format!("fcm service account key: {e}")))?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(ApiError::internal)?;
        Ok(Self {
            http,
            account,
            key,
            fcm_base: fcm_base.trim_end_matches('/').to_string(),
            token: AsyncMutex::new(None),
        })
    }

    /// A valid access token, fetching a new one when missing, near expiry,
    /// or when `force` (after a 401). Single-flight: callers queue on the
    /// mutex rather than all hitting the token endpoint.
    async fn access_token(&self, force: bool) -> Result<String, String> {
        let mut guard = self.token.lock().await;
        if !force
            && let Some(cached) = guard.as_ref()
            && Instant::now() < cached.refresh_at
        {
            return Ok(cached.token.clone());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_default();
        let assertion = jsonwebtoken::encode(
            &Header::new(Algorithm::RS256),
            &Assertion {
                iss: &self.account.client_email,
                scope: FCM_SCOPE,
                aud: &self.account.token_uri,
                iat: now,
                exp: now + 3600,
            },
            &self.key,
        )
        .map_err(|e| format!("sign assertion: {e}"))?;
        let resp = self
            .http
            .post(&self.account.token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("token request: {e}"))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("token endpoint {status}: {body}"));
        }
        let token: TokenResponse = resp
            .json()
            .await
            .map_err(|e| format!("token response: {e}"))?;
        let lifetime = Duration::from_secs(token.expires_in.saturating_sub(300).max(60));
        *guard = Some(CachedToken {
            token: token.access_token.clone(),
            refresh_at: Instant::now() + lifetime,
        });
        Ok(token.access_token)
    }

    async fn post(&self, token: &str, message: &Value) -> Result<(u16, String), String> {
        let url = format!(
            "{}/v1/projects/{}/messages:send",
            self.fcm_base, self.account.project_id
        );
        let resp = self
            .http
            .post(url)
            .bearer_auth(token)
            .json(&json!({ "message": message }))
            .send()
            .await
            .map_err(|e| format!("fcm request: {e}"))?;
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        Ok((status, body))
    }
}

/// Classifies an FCM error body. Dead tokens come back as `UNREGISTERED`
/// (404), `SENDER_ID_MISMATCH` (403) or an `INVALID_ARGUMENT` about the
/// registration token (400).
pub fn is_invalid_token(status: u16, body: &str) -> bool {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let codes: Vec<&str> = v["error"]["details"]
        .as_array()
        .map(|d| d.iter().filter_map(|x| x["errorCode"].as_str()).collect())
        .unwrap_or_default();
    if codes
        .iter()
        .any(|c| *c == "UNREGISTERED" || *c == "SENDER_ID_MISMATCH")
    {
        return true;
    }
    status == 400
        && (codes.contains(&"INVALID_ARGUMENT") || v["error"]["status"] == "INVALID_ARGUMENT")
        && v["error"]["message"]
            .as_str()
            .is_some_and(|m| m.to_ascii_lowercase().contains("registration token"))
}

#[async_trait]
impl FcmSender for HttpFcm {
    async fn send(&self, message: &Value) -> SendOutcome {
        let mut token = match self.access_token(false).await {
            Ok(t) => t,
            Err(e) => return SendOutcome::Failed(e),
        };
        let mut refreshed = false;
        let mut retried = false;
        loop {
            let (status, body) = match self.post(&token, message).await {
                Ok(r) => r,
                Err(e) => return SendOutcome::Failed(e),
            };
            match status {
                200..=299 => {
                    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    return SendOutcome::Sent(v["name"].as_str().unwrap_or_default().to_string());
                }
                401 if !refreshed => {
                    refreshed = true;
                    token = match self.access_token(true).await {
                        Ok(t) => t,
                        Err(e) => return SendOutcome::Failed(e),
                    };
                }
                429 | 500 | 502 | 503 | 504 if !retried => {
                    retried = true;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                _ if is_invalid_token(status, &body) => return SendOutcome::InvalidToken,
                _ => return SendOutcome::Failed(format!("fcm {status}: {body}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::encoding::AsDer as _;
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn test_account(server: &MockServer) -> ServiceAccount {
        let pair = KeyPair::generate(KeySize::Rsa2048).expect("rsa keygen");
        let der = pair.as_der().expect("der");
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD.encode(der.as_ref());
        ServiceAccount {
            project_id: "camstead-test".into(),
            private_key: format!("-----BEGIN PRIVATE KEY-----\n{b64}\n-----END PRIVATE KEY-----\n"),
            client_email: "push@camstead-test.iam.gserviceaccount.com".into(),
            token_uri: format!("{}/token", server.uri()),
        }
    }

    fn message(token: &str) -> Value {
        json!({ "token": token, "data": { "kind": "test" } })
    }

    #[tokio::test]
    async fn token_is_fetched_once_and_reused() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "access_token": "tok-1", "expires_in": 3600 })),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/projects/camstead-test/messages:send"))
            .and(header("authorization", "Bearer tok-1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "name": "projects/camstead-test/messages/1" })),
            )
            .expect(3)
            .mount(&server)
            .await;
        let fcm = HttpFcm::with_base(test_account(&server), &server.uri()).expect("fcm");
        for _ in 0..3 {
            assert_eq!(
                fcm.send(&message("t1")).await,
                SendOutcome::Sent("projects/camstead-test/messages/1".into())
            );
        }
    }

    #[tokio::test]
    async fn a_401_refreshes_the_token_once() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "access_token": "tok", "expires_in": 3600 })),
            )
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/projects/camstead-test/messages:send"))
            .respond_with(ResponseTemplate::new(401))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/projects/camstead-test/messages:send"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "name": "ok" })))
            .mount(&server)
            .await;
        let fcm = HttpFcm::with_base(test_account(&server), &server.uri()).expect("fcm");
        assert_eq!(
            fcm.send(&message("t1")).await,
            SendOutcome::Sent("ok".into())
        );
    }

    #[tokio::test]
    async fn unregistered_tokens_are_reported() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "access_token": "tok" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/projects/camstead-test/messages:send"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({ "error": {
                "code": 404, "status": "NOT_FOUND", "message": "Requested entity was not found.",
                "details": [{ "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError",
                              "errorCode": "UNREGISTERED" }] } })))
            .mount(&server)
            .await;
        let fcm = HttpFcm::with_base(test_account(&server), &server.uri()).expect("fcm");
        assert_eq!(fcm.send(&message("dead")).await, SendOutcome::InvalidToken);
    }

    #[tokio::test]
    async fn server_errors_retry_once_then_fail() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "access_token": "tok" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/projects/camstead-test/messages:send"))
            .respond_with(ResponseTemplate::new(503).set_body_string("busy"))
            .expect(2)
            .mount(&server)
            .await;
        let fcm = HttpFcm::with_base(test_account(&server), &server.uri()).expect("fcm");
        assert!(matches!(
            fcm.send(&message("t")).await,
            SendOutcome::Failed(_)
        ));
    }

    #[test]
    fn invalid_token_classification() {
        let bad_arg = r#"{"error":{"code":400,"status":"INVALID_ARGUMENT","message":"The registration token is not a valid FCM registration token"}}"#;
        assert!(is_invalid_token(400, bad_arg));
        let other_arg = r#"{"error":{"code":400,"status":"INVALID_ARGUMENT","message":"Invalid JSON payload"}}"#;
        assert!(!is_invalid_token(400, other_arg));
        let mismatch = r#"{"error":{"details":[{"errorCode":"SENDER_ID_MISMATCH"}]}}"#;
        assert!(is_invalid_token(403, mismatch));
        assert!(!is_invalid_token(500, "oops"));
    }

    #[tokio::test]
    async fn fake_records_and_rejects() {
        let fake = FakeFcm::new();
        assert!(matches!(
            fake.send(&message("ok")).await,
            SendOutcome::Sent(_)
        ));
        assert_eq!(
            fake.send(&message("invalid-1")).await,
            SendOutcome::InvalidToken
        );
        fake.invalidate("ok");
        assert_eq!(fake.send(&message("ok")).await, SendOutcome::InvalidToken);
        assert_eq!(fake.sent().len(), 1);
        fake.clear();
        assert!(fake.sent().is_empty());
    }
}
