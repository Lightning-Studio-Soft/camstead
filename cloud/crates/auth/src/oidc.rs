//! Verifying Apple and Google ID tokens (RS256 against the provider JWKS,
//! cached, refetched on an unknown `kid` at most once a minute), plus the
//! Sign in with Apple REST client used to exchange codes and revoke tokens.

use std::collections::HashMap;
use std::time::Duration;

use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::sha256_hex;
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

pub const APPLE_JWKS_URL: &str = "https://appleid.apple.com/auth/keys";
pub const APPLE_ISSUER: &str = "https://appleid.apple.com";
pub const GOOGLE_JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
pub const GOOGLE_ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];

/// The claims we use from a provider ID token.
#[derive(Debug, Clone, PartialEq)]
pub struct VerifiedIdToken {
    pub sub: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub name: Option<String>,
    pub nonce: Option<String>,
}

struct Cache {
    fetched_at: i64,
    keys: HashMap<String, DecodingKey>,
}

pub struct OidcVerifier {
    jwks_url: String,
    issuers: Vec<String>,
    audiences: Vec<String>,
    http: reqwest::Client,
    cache: RwLock<Option<Cache>>,
}

fn invalid() -> ApiError {
    ApiError::new(ErrorCode::InvalidToken)
}

impl OidcVerifier {
    pub fn new(jwks_url: impl Into<String>, issuers: Vec<String>, audiences: Vec<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Self {
            jwks_url: jwks_url.into(),
            issuers,
            audiences,
            http,
            cache: RwLock::new(None),
        }
    }

    pub fn apple(audiences: Vec<String>) -> Self {
        Self::new(APPLE_JWKS_URL, vec![APPLE_ISSUER.to_string()], audiences)
    }

    pub fn google(audiences: Vec<String>) -> Self {
        Self::new(
            GOOGLE_JWKS_URL,
            GOOGLE_ISSUERS.iter().map(|s| s.to_string()).collect(),
            audiences,
        )
    }

    async fn key_for(&self, kid: &str, now: i64) -> Result<DecodingKey, ApiError> {
        {
            let cache = self.cache.read().await;
            if let Some(c) = cache.as_ref() {
                if let Some(k) = c.keys.get(kid)
                    && now - c.fetched_at < 24 * 3600
                {
                    return Ok(k.clone());
                }
                // Unknown kid: refetch at most once a minute.
                if now - c.fetched_at < 60 && !c.keys.contains_key(kid) {
                    return Err(invalid());
                }
            }
        }
        let set: JwkSet = self
            .http
            .get(&self.jwks_url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(ApiError::provider)?
            .json()
            .await
            .map_err(ApiError::provider)?;
        let mut keys = HashMap::new();
        for jwk in &set.keys {
            if let (Some(kid), Ok(key)) = (jwk.common.key_id.clone(), DecodingKey::from_jwk(jwk)) {
                keys.insert(kid, key);
            }
        }
        let found = keys.get(kid).cloned();
        *self.cache.write().await = Some(Cache {
            fetched_at: now,
            keys,
        });
        found.ok_or_else(invalid)
    }

    /// Verifies signature, issuer, audience and expiry.
    pub async fn verify(&self, token: &str, now: i64) -> Result<VerifiedIdToken, ApiError> {
        if self.audiences.is_empty() {
            return Err(ApiError::with_message(
                ErrorCode::InvalidToken,
                "Sign-in provider not configured",
            ));
        }
        let header = jsonwebtoken::decode_header(token).map_err(|_| invalid())?;
        if header.alg != Algorithm::RS256 {
            return Err(invalid());
        }
        let kid = header.kid.ok_or_else(invalid)?;
        let key = self.key_for(&kid, now).await?;
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&self.issuers);
        validation.set_audience(&self.audiences);
        validation.validate_exp = false;
        validation.required_spec_claims = ["exp", "iss", "aud", "sub"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let data = jsonwebtoken::decode::<serde_json::Value>(token, &key, &validation)
            .map_err(|_| invalid())?;
        let c = data.claims;
        let exp = c
            .get("exp")
            .and_then(serde_json::Value::as_i64)
            .ok_or_else(invalid)?;
        if exp + 60 < now {
            return Err(ApiError::with_message(
                ErrorCode::InvalidToken,
                "Sign-in expired, try again",
            ));
        }
        let email_verified = match c.get("email_verified") {
            Some(serde_json::Value::Bool(b)) => *b,
            Some(serde_json::Value::String(s)) => s == "true",
            _ => false,
        };
        Ok(VerifiedIdToken {
            sub: c
                .get("sub")
                .and_then(|v| v.as_str())
                .ok_or_else(invalid)?
                .to_string(),
            email: c
                .get("email")
                .and_then(|v| v.as_str())
                .map(|s| s.to_lowercase()),
            email_verified,
            name: c.get("name").and_then(|v| v.as_str()).map(str::to_string),
            nonce: c.get("nonce").and_then(|v| v.as_str()).map(str::to_string),
        })
    }
}

/// Apple's token carries SHA-256(rawNonce) as hex.
pub fn apple_nonce_matches(token_nonce: Option<&str>, raw_nonce: &str) -> bool {
    token_nonce.is_some_and(|n| camstead_platform::ids::ct_eq(n, &sha256_hex(raw_nonce)))
}

/// Sign in with Apple REST API credentials (optional; from SSM
/// `/camstead/{env}/apple/signin`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleClientConfig {
    pub team_id: String,
    pub key_id: String,
    /// The `.p8` key (PKCS#8 PEM, ES256).
    pub private_key_pem: String,
    /// The bundle id used as `client_id` for native sign-in.
    pub client_id: String,
}

#[derive(Clone)]
pub struct AppleClient {
    config: AppleClientConfig,
    base_url: String,
    http: reqwest::Client,
}

#[derive(Serialize)]
struct ClientSecretClaims<'a> {
    iss: &'a str,
    iat: i64,
    exp: i64,
    aud: &'a str,
    sub: &'a str,
}

#[derive(Deserialize)]
struct TokenResponse {
    refresh_token: Option<String>,
}

impl AppleClient {
    pub fn new(config: AppleClientConfig) -> Self {
        Self::with_base_url(config, "https://appleid.apple.com")
    }

    pub fn with_base_url(config: AppleClientConfig, base_url: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_default();
        Self {
            config,
            base_url: base_url.into(),
            http,
        }
    }

    /// The bundle id native sign-ins use (`client_id` when none is named).
    pub fn bundle_id(&self) -> &str {
        &self.config.client_id
    }

    /// Apple's client secret for `client_id`: the bundle id, or a Services
    /// ID grouped with it (the browser, ADR 0111), signed with the same key.
    fn client_secret(&self, client_id: &str, now: i64) -> Result<String, ApiError> {
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(self.config.key_id.clone());
        let claims = ClientSecretClaims {
            iss: &self.config.team_id,
            iat: now,
            exp: now + 300,
            aud: APPLE_ISSUER,
            sub: client_id,
        };
        let key = EncodingKey::from_ec_pem(self.config.private_key_pem.as_bytes())
            .map_err(ApiError::internal)?;
        jsonwebtoken::encode(&header, &claims, &key).map_err(ApiError::internal)
    }

    /// Exchanges an authorization code for Apple's refresh token (kept only
    /// so it can be revoked when the account is deleted).
    pub async fn exchange_code(&self, code: &str, now: i64) -> Result<Option<String>, ApiError> {
        let client_id = self.config.client_id.clone();
        self.exchange(&client_id, None, code, now).await
    }

    /// The same for a code Apple gave the browser's Services ID, whose
    /// return URL Apple wants again (ADR 0111).
    pub async fn exchange_web_code(
        &self,
        services_id: &str,
        redirect_uri: &str,
        code: &str,
        now: i64,
    ) -> Result<Option<String>, ApiError> {
        self.exchange(services_id, Some(redirect_uri), code, now)
            .await
    }

    async fn exchange(
        &self,
        client_id: &str,
        redirect_uri: Option<&str>,
        code: &str,
        now: i64,
    ) -> Result<Option<String>, ApiError> {
        let secret = self.client_secret(client_id, now)?;
        let mut form = vec![
            ("client_id", client_id),
            ("client_secret", secret.as_str()),
            ("code", code),
            ("grant_type", "authorization_code"),
        ];
        if let Some(uri) = redirect_uri {
            form.push(("redirect_uri", uri));
        }
        let resp = self
            .http
            .post(format!("{}/auth/token", self.base_url))
            .form(&form)
            .send()
            .await
            .map_err(ApiError::provider)?;
        if !resp.status().is_success() {
            tracing::warn!(
                status = resp.status().as_u16(),
                "apple code exchange refused"
            );
            return Ok(None);
        }
        Ok(resp
            .json::<TokenResponse>()
            .await
            .map_err(ApiError::provider)?
            .refresh_token)
    }

    /// Revokes a refresh token (Apple requires this on account deletion),
    /// as the client it was issued to (`None`: the bundle id).
    pub async fn revoke(
        &self,
        refresh_token: &str,
        client_id: Option<&str>,
        now: i64,
    ) -> Result<(), ApiError> {
        let client_id = client_id.unwrap_or(&self.config.client_id);
        let secret = self.client_secret(client_id, now)?;
        let form = [
            ("client_id", client_id),
            ("client_secret", secret.as_str()),
            ("token", refresh_token),
            ("token_type_hint", "refresh_token"),
        ];
        let resp = self
            .http
            .post(format!("{}/auth/revoke", self.base_url))
            .form(&form)
            .send()
            .await
            .map_err(ApiError::provider)?;
        if !resp.status().is_success() {
            return Err(ApiError::provider(format!(
                "apple revoke status {}",
                resp.status()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonce_check() {
        let raw = "abc";
        let hashed = sha256_hex(raw);
        assert!(apple_nonce_matches(Some(&hashed), raw));
        assert!(!apple_nonce_matches(Some("nope"), raw));
        assert!(!apple_nonce_matches(None, raw));
    }
}
