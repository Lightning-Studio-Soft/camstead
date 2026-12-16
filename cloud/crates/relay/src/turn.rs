//! TURN credentials.
//!
//! - [`TurnProvider`]: short-lived TURN servers tagged with an identifier,
//!   and revocation where the provider supports it. Camstead cloud uses
//!   Cloudflare (`camstead-metering`) for `POST /v1/relay/ice`; local
//!   servers and QA use [`CoturnRest`] (coturn `use-auth-secret`).
//! - `GET /v1/turn` (signed-in users, guests included): the ICE servers the
//!   app passes to WebRTC. STUN from config (env `STUN_URLS`,
//!   comma-separated); TURN from its provider ([`NoTurn`] in Camstead
//!   cloud: metered relay goes through the hub, `contracts/relay.md`).

use std::sync::Arc;

use async_trait::async_trait;
use aws_lc_rs::hmac;
use base64::Engine as _;
use camstead_domain::turn::{IceServer, TurnResponse};
use camstead_platform::Response;
use camstead_platform::auth;
use camstead_platform::body::json;
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use camstead_platform::jwt::KeySet;
use camstead_platform::router::{Ctx, Router};

/// Public STUN servers used when `STUN_URLS` is unset.
pub const DEFAULT_STUN_URLS: &[&str] = &[
    "stun:stun.cloudflare.com:3478",
    "stun:stun.l.google.com:19302",
];

/// STUN URLs from `STUN_URLS`, else [`DEFAULT_STUN_URLS`].
pub fn stun_urls_from_env() -> Vec<String> {
    let v = camstead_platform::config::env_list("STUN_URLS");
    if v.is_empty() {
        DEFAULT_STUN_URLS.iter().map(|s| s.to_string()).collect()
    } else {
        v
    }
}

/// Short-lived TURN credentials.
#[async_trait]
pub trait TurnProvider: Send + Sync {
    /// TURN servers with credentials valid for `ttl_secs`, tagged with
    /// `identifier` where the provider supports it (a hub id or a user id);
    /// empty when TURN isn't available.
    async fn credentials(
        &self,
        identifier: &str,
        ttl_secs: u32,
    ) -> Result<Vec<IceServer>, ApiError>;

    /// Revokes credentials issued earlier (by their username) before they
    /// expire. Providers that can't revoke do nothing.
    async fn revoke(&self, _username: &str) -> Result<(), ApiError> {
        Ok(())
    }
}

/// STUN only.
pub struct NoTurn;

#[async_trait]
impl TurnProvider for NoTurn {
    async fn credentials(
        &self,
        _identifier: &str,
        _ttl_secs: u32,
    ) -> Result<Vec<IceServer>, ApiError> {
        Ok(vec![])
    }
}

/// coturn's REST API scheme (`use-auth-secret` + `static-auth-secret`):
/// username `<expiry unix seconds>:<identifier>`, credential
/// `base64(HMAC-SHA1(secret, username))`. Credentials can't be revoked;
/// they just expire.
pub struct CoturnRest {
    urls: Vec<String>,
    secret: String,
    clock: Arc<dyn Clock>,
}

impl CoturnRest {
    pub fn new(urls: Vec<String>, secret: impl Into<String>, clock: Arc<dyn Clock>) -> Self {
        Self {
            urls,
            secret: secret.into(),
            clock,
        }
    }

    pub fn username(expires_at_secs: i64, identifier: &str) -> String {
        format!("{expires_at_secs}:{identifier}")
    }

    pub fn credential(secret: &str, username: &str) -> String {
        let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret.as_bytes());
        base64::engine::general_purpose::STANDARD
            .encode(hmac::sign(&key, username.as_bytes()).as_ref())
    }
}

impl std::fmt::Debug for CoturnRest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoturnRest")
            .field("urls", &self.urls)
            .field("secret", &"<redacted>")
            .finish()
    }
}

#[async_trait]
impl TurnProvider for CoturnRest {
    async fn credentials(
        &self,
        identifier: &str,
        ttl_secs: u32,
    ) -> Result<Vec<IceServer>, ApiError> {
        if self.urls.is_empty() {
            return Ok(vec![]);
        }
        let username = Self::username(self.clock.now_secs() + i64::from(ttl_secs), identifier);
        Ok(vec![IceServer {
            urls: self.urls.clone(),
            credential: Some(Self::credential(&self.secret, &username)),
            username: Some(username),
        }])
    }
}

pub struct TurnState {
    pub keys: Arc<KeySet>,
    pub clock: Arc<dyn Clock>,
    pub stun_urls: Vec<String>,
    pub ttl_seconds: u32,
    pub provider: Arc<dyn TurnProvider>,
}

impl TurnState {
    /// STUN URLs from `STUN_URLS`, else [`DEFAULT_STUN_URLS`].
    pub fn stun_urls_from_env() -> Vec<String> {
        stun_urls_from_env()
    }
}

pub fn router(state: Arc<TurnState>) -> Router<TurnState> {
    Router::new(state).get("/v1/turn", turn)
}

async fn turn(ctx: Ctx<TurnState>) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = auth::require(ctx.headers(), &st.keys, st.clock.as_ref())?;
    let mut ice_servers = Vec::new();
    if !st.stun_urls.is_empty() {
        ice_servers.push(IceServer {
            urls: st.stun_urls.clone(),
            username: None,
            credential: None,
        });
    }
    ice_servers.extend(st.provider.credentials(&me.user_id, st.ttl_seconds).await?);
    let mut resp = json(&TurnResponse {
        ice_servers,
        ttl_seconds: st.ttl_seconds,
    })?;
    resp.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("private, no-store"),
    );
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use camstead_domain::auth::UserKind;
    use camstead_platform::App;
    use camstead_platform::clock::FakeClock;

    struct FixedTurn;

    #[async_trait]
    impl TurnProvider for FixedTurn {
        async fn credentials(&self, user_id: &str, ttl: u32) -> Result<Vec<IceServer>, ApiError> {
            Ok(vec![IceServer {
                urls: vec!["turn:turn.example:3478?transport=udp".into()],
                username: Some(format!("{user_id}:{ttl}")),
                credential: Some("secret".into()),
            }])
        }
    }

    async fn get(app: &App, token: Option<&str>) -> (http::StatusCode, serde_json::Value) {
        let mut b = http::Request::builder().method("GET").uri("/v1/turn");
        if let Some(t) = token {
            b = b.header("authorization", format!("Bearer {t}"));
        }
        let resp = app.handle(b.body(Bytes::new()).unwrap()).await;
        let status = resp.status();
        let body = resp.into_body().collect().await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    #[tokio::test]
    async fn stun_for_signed_in_users_plus_provider_turn() {
        let keys = Arc::new(KeySet::generate_dev().unwrap());
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-04T12:00:00Z"));
        let state = |provider: Arc<dyn TurnProvider>| {
            Arc::new(TurnState {
                keys: keys.clone(),
                clock: clock.clone(),
                stun_urls: DEFAULT_STUN_URLS.iter().map(|s| s.to_string()).collect(),
                ttl_seconds: 86_400,
                provider,
            })
        };
        let (token, _) =
            auth::mint_access(&keys, clock.as_ref(), "u1", "s1", UserKind::Guest).unwrap();

        let app = App::new().mount(router(state(Arc::new(NoTurn))).into_service());
        let (s, v) = get(&app, Some(&token)).await;
        assert_eq!(s, http::StatusCode::OK);
        assert_eq!(
            v,
            serde_json::json!({ "iceServers": [{ "urls": DEFAULT_STUN_URLS }], "ttlSeconds": 86400 })
        );
        let (s, v) = get(&app, None).await;
        assert_eq!(
            (s, v["error"]["code"].as_str()),
            (http::StatusCode::UNAUTHORIZED, Some("unauthorized"))
        );

        let app = App::new().mount(router(state(Arc::new(FixedTurn))).into_service());
        let (_, v) = get(&app, Some(&token)).await;
        assert_eq!(v["iceServers"][1]["username"], "u1:86400");
        assert_eq!(v["iceServers"][1]["credential"], "secret");
    }

    #[test]
    fn coturn_credential_is_base64_hmac_sha1() {
        // RFC 2202, HMAC-SHA1 test case 2.
        let b64 = CoturnRest::credential("Jefe", "what do ya want for nothing?");
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&b64)
            .unwrap();
        let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
        assert!(b64.ends_with('='), "standard base64 with padding: {b64}");
    }

    #[tokio::test]
    async fn coturn_usernames_carry_expiry_and_identifier() {
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-09T12:00:00Z"));
        let urls = vec![
            "turn:turn.local.test:3478?transport=udp".to_string(),
            "turn:turn.local.test:3478?transport=tcp".to_string(),
        ];
        let p = CoturnRest::new(urls.clone(), "s3cret", clock.clone());
        let servers = p.credentials("hub-1", 86_400).await.unwrap();
        assert_eq!(servers.len(), 1);
        let expiry = clock.now_secs() + 86_400;
        let username = format!("{expiry}:hub-1");
        assert_eq!(servers[0].urls, urls);
        assert_eq!(servers[0].username.as_deref(), Some(username.as_str()));
        assert_eq!(
            servers[0].credential.as_deref(),
            Some(CoturnRest::credential("s3cret", &username).as_str())
        );
        assert!(p.revoke(&username).await.is_ok());
        assert!(!format!("{p:?}").contains("s3cret"));
        let none = CoturnRest::new(vec![], "s", clock);
        assert!(none.credentials("hub-1", 60).await.unwrap().is_empty());
    }
}
