//! A fake Apple/Google identity provider for local e2e: an RSA key whose
//! JWKS the local auth service trusts, and an endpoint that mints ID tokens.
//! Only ever compiled into the local server.

use aws_lc_rs::encoding::AsDer as _;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::KeyPair as _;
use base64::Engine as _;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};

pub const KID: &str = "local-rsa-1";

pub struct FakeIdp {
    key: EncodingKey,
    jwks: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenRequest {
    pub provider: String,
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: Option<bool>,
    #[serde(default)]
    pub nonce: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub aud: Option<String>,
}

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    aud: &'a str,
    sub: &'a str,
    iat: i64,
    exp: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    email_verified: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nonce: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
}

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

impl FakeIdp {
    pub fn generate() -> Result<Self, String> {
        let pair = KeyPair::generate(KeySize::Rsa2048).map_err(|e| format!("rsa keygen: {e}"))?;
        let der = pair.as_der().map_err(|e| format!("rsa der: {e}"))?;
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            base64::engine::general_purpose::STANDARD.encode(der.as_ref())
        );
        let key = EncodingKey::from_rsa_pem(pem.as_bytes()).map_err(|e| format!("rsa pem: {e}"))?;
        let public = pair.public_key();
        let jwks = serde_json::json!({ "keys": [{
            "kty": "RSA", "alg": "RS256", "use": "sig", "kid": KID,
            "n": b64url(public.modulus().big_endian_without_leading_zero()),
            "e": b64url(public.exponent().big_endian_without_leading_zero()),
        }]});
        Ok(Self { key, jwks })
    }

    pub fn jwks(&self) -> &serde_json::Value {
        &self.jwks
    }

    /// Mints an ID token as Apple or Google would.
    pub fn mint(&self, req: &TokenRequest, default_aud: &str, now: i64) -> Result<String, String> {
        let iss = match req.provider.as_str() {
            "apple" => camstead_auth::oidc::APPLE_ISSUER,
            "google" => camstead_auth::oidc::GOOGLE_ISSUERS[0],
            other => return Err(format!("unknown provider {other}")),
        };
        let claims = Claims {
            iss,
            aud: req.aud.as_deref().unwrap_or(default_aud),
            sub: &req.sub,
            iat: now,
            exp: now + 600,
            email: req.email.as_deref(),
            email_verified: req.email_verified,
            nonce: req.nonce.as_deref(),
            name: req.name.as_deref(),
        };
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(KID.to_string());
        jsonwebtoken::encode(&header, &claims, &self.key).map_err(|e| e.to_string())
    }
}
