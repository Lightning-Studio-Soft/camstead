use serde::{Deserialize, Serialize};

use crate::Timestamp;
use crate::common::Platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UserKind {
    Guest,
    Member,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Apple,
    Google,
    Email,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub kind: UserKind,
    pub email: Option<String>,
    pub providers: Vec<Provider>,
    pub display_name: Option<String>,
    pub created_at: Timestamp,
    /// `GET /v1/me` and `PATCH /v1/me` only; sign-in answers leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terms: Option<Terms>,
}

/// The version of the terms in force: their effective date. The app has
/// its own constant; both are asserted equal to `terms.json`'s `current`
/// (`contracts/accounts.md` "Accepting the terms").
pub const TERMS_VERSION: &str = "2026-12-16";

/// Which terms an account accepted (`User.terms`; the answer of
/// `POST /v1/me/terms`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Terms {
    pub current: String,
    pub accepted: Option<String>,
    pub accepted_at: Option<Timestamp>,
}

/// `POST /v1/me/terms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptTermsRequest {
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub access_token: String,
    pub access_token_expires_at: Timestamp,
    pub refresh_token: String,
    pub is_new_user: bool,
    pub user: User,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestRequest {
    pub install_id: String,
    pub device_secret: String,
    pub platform: Platform,
    pub app_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailStartRequest {
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailStartResponse {
    pub resend_after_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailVerifyRequest {
    pub email: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleSignInRequest {
    pub identity_token: String,
    pub raw_nonce: String,
    #[serde(default)]
    pub authorization_code: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleSignInRequest {
    pub id_token: String,
}

/// `POST /v1/auth/browser/exchange`: a computer's browser sign-in (ADR
/// 0111). `code` is the one-time code the cloud handed to the app's
/// loopback listener; `verifier` is the PKCE verifier whose S256 challenge
/// the app put in the page's address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserExchangeRequest {
    pub code: String,
    pub verifier: String,
}

/// `GET /v1/auth/browser/providers`: which sign-ins this cloud offers in
/// the browser (`apple`, `google`), so a computer shows only those.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserProvidersResponse {
    pub providers: Vec<Provider>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeRequest {
    pub guest_refresh_token: String,
}

/// What a merge moved. Services that hold per-user data add their own
/// counters through `AccountHooks::merge` (flattened into the object).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeResponse {
    #[serde(flatten)]
    pub moved: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub device_name: Option<String>,
    pub platform: Option<Platform>,
    pub created_at: Timestamp,
    pub last_used_at: Timestamp,
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsResponse {
    pub sessions: Vec<SessionInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchMeRequest {
    pub display_name: Option<String>,
}

/// `GET /v1/me/export`: the account, its sessions, and every service's
/// per-user data (added by `AccountHooks::export`, one top-level key each).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResponse {
    pub user: User,
    pub sessions: Vec<SessionInfo>,
    #[serde(flatten)]
    pub sections: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jwks {
    pub keys: Vec<Jwk>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jwk {
    pub kty: String,
    pub crv: String,
    pub alg: String,
    #[serde(rename = "use")]
    pub use_: String,
    pub kid: String,
    pub x: String,
}

/// The app's account client parses these fixtures too
/// (`app/test/features/account/account_dto_test.dart`).
#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    fn round_trip<T: Serialize + DeserializeOwned>(raw: &str) -> T {
        let parsed: T = serde_json::from_str(raw).unwrap();
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            serde_json::from_str::<Value>(raw).unwrap(),
            "round trip of {raw}"
        );
        parsed
    }

    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!("../../../../contracts/fixtures/auth/", $name))
        };
    }

    #[test]
    fn session_round_trips() {
        let s: Session = round_trip(fixture!("session.json"));
        assert!(s.is_new_user);
        assert_eq!(s.user.kind, UserKind::Member);
        assert_eq!(s.user.providers, vec![Provider::Apple]);
        assert_eq!(
            s.access_token_expires_at.to_rfc3339(),
            "2026-10-11T12:15:00+00:00"
        );
    }

    #[test]
    fn user_round_trips() {
        let u: User = round_trip(fixture!("user.json"));
        assert_eq!(u.providers, vec![Provider::Email, Provider::Google]);
        assert!(u.display_name.is_none());
        let t = u.terms.unwrap();
        assert_eq!(t.current, TERMS_VERSION);
        assert!(t.accepted.is_none() && t.accepted_at.is_none());
    }

    /// The terms (`contracts/accounts.md` "Accepting the terms"): the
    /// constant is the fixture's `current`.
    #[test]
    fn terms_round_trip() {
        let t: Terms = round_trip(fixture!("terms.json"));
        assert_eq!(t.current, TERMS_VERSION);
        assert_eq!(t.accepted.as_deref(), Some(TERMS_VERSION));
        assert_eq!(
            t.accepted_at.unwrap().to_rfc3339(),
            "2026-12-16T21:00:00+00:00"
        );
        let r: AcceptTermsRequest = round_trip(fixture!("terms_accept_request.json"));
        assert_eq!(r.version, TERMS_VERSION);
    }

    #[test]
    fn sessions_round_trip() {
        let r: SessionsResponse = round_trip(fixture!("sessions.json"));
        assert_eq!(r.sessions.len(), 2);
        assert_eq!(r.sessions[0].platform, Some(Platform::Ios));
        assert!(r.sessions[0].current);
        assert!(r.sessions[1].device_name.is_none());
    }

    #[test]
    fn requests_round_trip() {
        let e: EmailStartRequest = round_trip(fixture!("email_start_request.json"));
        assert_eq!(e.email, "sam@example.com");
        let r: EmailStartResponse = round_trip(fixture!("email_start.json"));
        assert_eq!(r.resend_after_seconds, 30);
        let v: EmailVerifyRequest = round_trip(fixture!("email_verify_request.json"));
        assert_eq!(v.code, "123456");
        let a: AppleSignInRequest = round_trip(fixture!("apple_request.json"));
        assert_eq!(a.authorization_code.as_deref(), Some("c0de"));
        let g: GoogleSignInRequest = round_trip(fixture!("google_request.json"));
        assert!(g.id_token.starts_with("eyJ"));
        let f: RefreshRequest = round_trip(fixture!("refresh_request.json"));
        assert!(f.refresh_token.contains('.'));
    }

    /// A computer's browser sign-in (ADR 0111): the swap and the providers.
    #[test]
    fn browser_round_trips() {
        let x: BrowserExchangeRequest = round_trip(fixture!("browser_exchange_request.json"));
        assert_eq!(x.code.len(), 43);
        assert_eq!(x.verifier, "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        let p: BrowserProvidersResponse = round_trip(fixture!("browser_providers.json"));
        assert_eq!(p.providers, vec![Provider::Google, Provider::Apple]);
    }

    /// The app leaves out an Apple code or name it didn't get.
    #[test]
    fn apple_request_without_optionals() {
        let a: AppleSignInRequest =
            serde_json::from_str(r#"{"identityToken":"t","rawNonce":"n"}"#).unwrap();
        assert!(a.authorization_code.is_none() && a.display_name.is_none());
    }
}
