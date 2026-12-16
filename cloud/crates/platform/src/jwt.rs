//! EdDSA (Ed25519) JWT signing and verification with `kid` rotation.
//!
//! Key material lives in SSM (`/camstead/{env}/auth/signing_keys`,
//! SecureString) as a JSON array of [`KeyMaterial`]. Every listed key
//! verifies; the one marked `active` signs. Locally a fresh key is generated
//! at startup.
//!
//! Issuer and audience come from [`TokenSettings`] (env `JWT_ISSUER`,
//! `JWT_AUDIENCE`): the public domain isn't decided yet.

use std::collections::HashMap;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use camstead_domain::auth::{Jwk, Jwks};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ErrorCode};

/// Default issuer until the domain is chosen (override with `JWT_ISSUER`).
pub const DEFAULT_ISSUER: &str = "https://api.camstead.example";
/// Default audience of access tokens (override with `JWT_AUDIENCE`).
pub const DEFAULT_ACCESS_AUDIENCE: &str = "camstead-api";
/// `typ` header of access tokens.
pub const ACCESS_TYP: &str = "at+jwt";

/// Who issues tokens and who they're for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSettings {
    pub issuer: String,
    pub access_audience: String,
}

impl Default for TokenSettings {
    fn default() -> Self {
        Self {
            issuer: DEFAULT_ISSUER.to_string(),
            access_audience: DEFAULT_ACCESS_AUDIENCE.to_string(),
        }
    }
}

impl TokenSettings {
    /// From `JWT_ISSUER` / `JWT_AUDIENCE`, with the defaults above.
    pub fn from_env() -> Self {
        let v = |k: &str, d: &str| {
            std::env::var(k)
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| d.to_string())
        };
        Self {
            issuer: v("JWT_ISSUER", DEFAULT_ISSUER),
            access_audience: v("JWT_AUDIENCE", DEFAULT_ACCESS_AUDIENCE),
        }
    }
}

/// One key as stored in SSM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyMaterial {
    pub kid: String,
    /// Base64 (standard) PKCS#8 DER of the private key. Absent for
    /// verify-only (retired) keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_pkcs8: Option<String>,
    /// Base64url raw 32-byte public key (the JWK `x`).
    pub x: String,
    #[serde(default)]
    pub active: bool,
}

impl KeyMaterial {
    /// Generates a new Ed25519 key.
    pub fn generate(kid: impl Into<String>) -> Result<Self, ApiError> {
        let rng = SystemRandom::new();
        let doc = Ed25519KeyPair::generate_pkcs8(&rng)
            .map_err(|_| ApiError::internal("ed25519 keygen failed"))?;
        let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref())
            .map_err(|e| ApiError::internal(format!("ed25519 parse: {e}")))?;
        Ok(Self {
            kid: kid.into(),
            private_pkcs8: Some(base64::engine::general_purpose::STANDARD.encode(doc.as_ref())),
            x: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()),
            active: true,
        })
    }
}

struct Signer {
    kid: String,
    key: EncodingKey,
}

/// The signing key plus every verification key.
pub struct KeySet {
    signer: Signer,
    verifiers: HashMap<String, DecodingKey>,
    jwks: Jwks,
    settings: TokenSettings,
}

impl std::fmt::Debug for KeySet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeySet")
            .field("active_kid", &self.signer.kid)
            .field("issuer", &self.settings.issuer)
            .finish_non_exhaustive()
    }
}

impl KeySet {
    /// Builds a key set with the default [`TokenSettings`]; exactly one key
    /// with a private part must be active.
    pub fn from_material(keys: &[KeyMaterial]) -> Result<Self, ApiError> {
        Self::with_settings(keys, TokenSettings::default())
    }

    /// Builds a key set; exactly one key with a private part must be active.
    pub fn with_settings(keys: &[KeyMaterial], settings: TokenSettings) -> Result<Self, ApiError> {
        let mut verifiers = HashMap::new();
        let mut jwks = Vec::new();
        let mut signer = None;
        for k in keys {
            let decoding = DecodingKey::from_ed_components(&k.x)
                .map_err(|e| ApiError::internal(format!("bad public key {}: {e}", k.kid)))?;
            verifiers.insert(k.kid.clone(), decoding);
            jwks.push(Jwk {
                kty: "OKP".into(),
                crv: "Ed25519".into(),
                alg: "EdDSA".into(),
                use_: "sig".into(),
                kid: k.kid.clone(),
                x: k.x.clone(),
            });
            if k.active {
                let pkcs8 = k.private_pkcs8.as_deref().ok_or_else(|| {
                    ApiError::internal(format!("active key {} has no private part", k.kid))
                })?;
                let der = base64::engine::general_purpose::STANDARD
                    .decode(pkcs8)
                    .map_err(|e| ApiError::internal(format!("bad pkcs8 base64: {e}")))?;
                signer = Some(Signer {
                    kid: k.kid.clone(),
                    key: EncodingKey::from_ed_der(&der),
                });
            }
        }
        let signer = signer.ok_or_else(|| ApiError::internal("no active signing key"))?;
        Ok(Self {
            signer,
            verifiers,
            jwks: Jwks { keys: jwks },
            settings,
        })
    }

    /// A key set with one freshly generated key (local/dev/tests).
    pub fn generate_dev() -> Result<Self, ApiError> {
        Self::generate_dev_with(TokenSettings::default())
    }

    /// Like [`KeySet::generate_dev`] with explicit settings.
    pub fn generate_dev_with(settings: TokenSettings) -> Result<Self, ApiError> {
        Self::with_settings(
            &[KeyMaterial::generate(format!(
                "dev-{}",
                &crate::ids::new_ulid()[..10]
            ))?],
            settings,
        )
    }

    pub fn active_kid(&self) -> &str {
        &self.signer.kid
    }

    pub fn settings(&self) -> &TokenSettings {
        &self.settings
    }

    /// The public keys as a JWKS document.
    pub fn jwks(&self) -> &Jwks {
        &self.jwks
    }

    /// Signs `claims` with the active key and the given `typ`.
    pub fn sign<T: Serialize>(&self, typ: &str, claims: &T) -> Result<String, ApiError> {
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.signer.kid.clone());
        header.typ = Some(typ.to_string());
        jsonwebtoken::encode(&header, claims, &self.signer.key)
            .map_err(|e| ApiError::internal(format!("jwt sign: {e}")))
    }

    /// Verifies signature, `typ`, issuer, audience and expiry (30 s leeway).
    pub fn verify<T: DeserializeOwned>(
        &self,
        token: &str,
        typ: &str,
        audience: &str,
        now_secs: i64,
    ) -> Result<T, ApiError> {
        let invalid = || ApiError::new(ErrorCode::Unauthorized);
        let header = jsonwebtoken::decode_header(token).map_err(|_| invalid())?;
        if header.alg != Algorithm::EdDSA || header.typ.as_deref() != Some(typ) {
            return Err(invalid());
        }
        let kid = header.kid.ok_or_else(invalid)?;
        let key = self.verifiers.get(&kid).ok_or_else(invalid)?;
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.set_issuer(&[self.settings.issuer.as_str()]);
        validation.set_audience(&[audience]);
        // Expiry is checked below against the injected clock.
        validation.validate_exp = false;
        validation.required_spec_claims = ["exp", "iss", "aud", "sub"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let data = jsonwebtoken::decode::<serde_json::Value>(token, key, &validation)
            .map_err(|_| invalid())?;
        let exp = data
            .claims
            .get("exp")
            .and_then(serde_json::Value::as_i64)
            .ok_or_else(invalid)?;
        if exp + 30 < now_secs {
            return Err(ApiError::new(ErrorCode::TokenExpired));
        }
        serde_json::from_value(data.claims).map_err(|_| invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Serialize, Deserialize, PartialEq)]
    struct Claims {
        sub: String,
        iss: String,
        aud: String,
        exp: i64,
    }

    fn claims(exp: i64) -> Claims {
        Claims {
            sub: "u1".into(),
            iss: DEFAULT_ISSUER.into(),
            aud: DEFAULT_ACCESS_AUDIENCE.into(),
            exp,
        }
    }

    #[test]
    fn sign_verify_and_rotation() {
        let old = KeyMaterial::generate("k1").unwrap();
        let old_set = KeySet::from_material(std::slice::from_ref(&old)).unwrap();
        let token = old_set.sign(ACCESS_TYP, &claims(1_000)).unwrap();

        // Rotate: k2 signs, k1 still verifies.
        let mut retired = old.clone();
        retired.active = false;
        retired.private_pkcs8 = None;
        let new = KeyMaterial::generate("k2").unwrap();
        let set = KeySet::from_material(&[retired, new]).unwrap();
        assert_eq!(set.active_kid(), "k2");
        let back: Claims = set
            .verify(&token, ACCESS_TYP, DEFAULT_ACCESS_AUDIENCE, 900)
            .unwrap();
        assert_eq!(back, claims(1_000));
        assert_eq!(set.jwks().keys.len(), 2);
    }

    #[test]
    fn rejects_expiry_wrong_typ_audience_issuer_and_foreign_keys() {
        let set = KeySet::generate_dev().unwrap();
        let token = set.sign(ACCESS_TYP, &claims(1_000)).unwrap();
        let err = set
            .verify::<Claims>(&token, ACCESS_TYP, DEFAULT_ACCESS_AUDIENCE, 1_031)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::TokenExpired);
        assert!(
            set.verify::<Claims>(&token, "ent+jwt", DEFAULT_ACCESS_AUDIENCE, 0)
                .is_err()
        );
        assert!(
            set.verify::<Claims>(&token, ACCESS_TYP, "other-aud", 0)
                .is_err()
        );
        let other = KeySet::generate_dev().unwrap();
        assert!(
            other
                .verify::<Claims>(&token, ACCESS_TYP, DEFAULT_ACCESS_AUDIENCE, 0)
                .is_err()
        );
        let mut tampered = token.clone();
        tampered.push('x');
        assert!(
            set.verify::<Claims>(&tampered, ACCESS_TYP, DEFAULT_ACCESS_AUDIENCE, 0)
                .is_err()
        );
        // Another issuer's tokens don't verify even with the same keys.
        let material = KeyMaterial::generate("k").unwrap();
        let a = KeySet::from_material(std::slice::from_ref(&material)).unwrap();
        let b = KeySet::with_settings(
            &[material],
            TokenSettings {
                issuer: "https://api.elsewhere.example".into(),
                access_audience: DEFAULT_ACCESS_AUDIENCE.into(),
            },
        )
        .unwrap();
        let t = a.sign(ACCESS_TYP, &claims(1_000)).unwrap();
        assert!(
            b.verify::<Claims>(&t, ACCESS_TYP, DEFAULT_ACCESS_AUDIENCE, 0)
                .is_err()
        );
    }
}
