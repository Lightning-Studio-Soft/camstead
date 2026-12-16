//! Access tokens: claims, minting, and the per-request check every
//! authenticated route runs (in-process; no API Gateway authorizer).

use camstead_domain::auth::UserKind;
use serde::{Deserialize, Serialize};

use crate::clock::Clock;
use crate::error::{ApiError, ErrorCode};
use crate::jwt::{ACCESS_TYP, KeySet};

/// Access token lifetime.
pub const ACCESS_TTL_SECS: i64 = 15 * 60;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccessClaims {
    pub sub: String,
    pub sid: String,
    pub kind: UserKind,
    pub iat: i64,
    pub exp: i64,
    pub iss: String,
    pub aud: String,
}

/// Who is calling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthCtx {
    pub user_id: String,
    pub session_id: String,
    pub kind: UserKind,
}

/// Mints an access token; returns `(token, exp_secs)`.
pub fn mint_access(
    keys: &KeySet,
    clock: &dyn Clock,
    user_id: &str,
    session_id: &str,
    kind: UserKind,
) -> Result<(String, i64), ApiError> {
    let iat = clock.now_secs();
    let exp = iat + ACCESS_TTL_SECS;
    let claims = AccessClaims {
        sub: user_id.to_string(),
        sid: session_id.to_string(),
        kind,
        iat,
        exp,
        iss: keys.settings().issuer.clone(),
        aud: keys.settings().access_audience.clone(),
    };
    Ok((keys.sign(ACCESS_TYP, &claims)?, exp))
}

/// Verifies a raw access token.
pub fn verify_access(keys: &KeySet, clock: &dyn Clock, token: &str) -> Result<AuthCtx, ApiError> {
    let claims: AccessClaims = keys.verify(
        token,
        ACCESS_TYP,
        &keys.settings().access_audience,
        clock.now_secs(),
    )?;
    Ok(AuthCtx {
        user_id: claims.sub,
        session_id: claims.sid,
        kind: claims.kind,
    })
}

/// Requires a valid bearer token on the request.
pub fn require(
    headers: &http::HeaderMap,
    keys: &KeySet,
    clock: &dyn Clock,
) -> Result<AuthCtx, ApiError> {
    let token = crate::router::bearer_token(headers)
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized))?;
    verify_access(keys, clock, token)
}

/// Like [`require`] but a missing header is fine (`None`). A present but
/// invalid token is still an error.
pub fn optional(
    headers: &http::HeaderMap,
    keys: &KeySet,
    clock: &dyn Clock,
) -> Result<Option<AuthCtx>, ApiError> {
    match crate::router::bearer_token(headers) {
        None => Ok(None),
        Some(token) => verify_access(keys, clock, token).map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::jwt::TokenSettings;

    #[test]
    fn mint_then_require() {
        let keys = KeySet::generate_dev().unwrap();
        let clock = FakeClock::at_rfc3339("2026-10-04T12:00:00Z");
        let (token, exp) = mint_access(&keys, &clock, "u1", "s1", UserKind::Guest).unwrap();
        assert_eq!(exp - clock.now_secs(), ACCESS_TTL_SECS);
        let mut headers = http::HeaderMap::new();
        headers.insert(
            http::header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        let ctx = require(&headers, &keys, &clock).unwrap();
        assert_eq!(
            ctx,
            AuthCtx {
                user_id: "u1".into(),
                session_id: "s1".into(),
                kind: UserKind::Guest
            }
        );
        clock.advance(chrono::Duration::minutes(20));
        assert_eq!(
            require(&headers, &keys, &clock).unwrap_err().code,
            ErrorCode::TokenExpired
        );
        assert!(
            optional(&http::HeaderMap::new(), &keys, &clock)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn issuer_and_audience_come_from_settings() {
        let settings = TokenSettings {
            issuer: "https://api.home.example".into(),
            access_audience: "home-api".into(),
        };
        let keys = KeySet::generate_dev_with(settings).unwrap();
        let clock = FakeClock::at_rfc3339("2026-10-04T12:00:00Z");
        let (token, _) = mint_access(&keys, &clock, "u1", "s1", UserKind::Member).unwrap();
        let claims: AccessClaims = keys
            .verify(&token, ACCESS_TYP, "home-api", clock.now_secs())
            .unwrap();
        assert_eq!(claims.iss, "https://api.home.example");
        assert_eq!(claims.aud, "home-api");
        assert!(verify_access(&keys, &clock, &token).is_ok());
    }
}
