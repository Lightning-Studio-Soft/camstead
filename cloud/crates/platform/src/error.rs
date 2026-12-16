//! `ApiError`: every error code the cloud API returns, with its HTTP status
//! and a short user-safe message. Wire shape: `{"error":{"code","message"}}`.

use camstead_domain::common::{ErrorBody, ErrorDetail};
use http::StatusCode;

use crate::body::{Body, Response};

/// Error codes. The string form is what clients see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    BadRequest,
    InvalidEmail,
    InvalidCode,
    InvalidToken,
    PayloadTooLarge,
    Unauthorized,
    TokenExpired,
    SessionRevoked,
    /// A hub request whose signature, key or timestamp didn't check out.
    BadSignature,
    Forbidden,
    /// The owner account's plan doesn't include this (`contracts/homes.md`).
    PlanRequired,
    NotFound,
    MethodNotAllowed,
    ExistingAccount,
    Conflict,
    /// The hub isn't linked to an account (`contracts/homes.md`).
    NotLinked,
    RateLimited,
    Internal,
    ProviderError,
    /// A store purchase that belongs to another account
    /// (`contracts/purchases.md`; `restore: true` moves it).
    OtherAccount,
    /// A store payment that hasn't gone through yet.
    PurchasePending,
    /// The plan already renews through another store (ADR 0110): buying
    /// it again elsewhere would charge twice.
    PlanElsewhere,
    /// Cloud recording: the account doesn't own that hub.
    NotHubOwner,
    /// Cloud recording: the total would pass the top tier.
    PlanTooLarge,
    /// Cloud recording isn't set up on this server.
    RecordingUnavailable,
    /// Cloud AI (ADR 0116) has no API key, or Anthropic is down.
    AiUnavailable,
    /// The account has no email address (`contracts/homes.md` §8).
    NoEmail,
    /// `POST /v1/me/terms` with a version that isn't the current one
    /// (`contracts/accounts.md`).
    TermsVersion,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 28] = [
        ErrorCode::BadRequest,
        ErrorCode::InvalidEmail,
        ErrorCode::InvalidCode,
        ErrorCode::InvalidToken,
        ErrorCode::PayloadTooLarge,
        ErrorCode::Unauthorized,
        ErrorCode::TokenExpired,
        ErrorCode::SessionRevoked,
        ErrorCode::BadSignature,
        ErrorCode::Forbidden,
        ErrorCode::PlanRequired,
        ErrorCode::NotFound,
        ErrorCode::MethodNotAllowed,
        ErrorCode::ExistingAccount,
        ErrorCode::Conflict,
        ErrorCode::NotLinked,
        ErrorCode::RateLimited,
        ErrorCode::Internal,
        ErrorCode::ProviderError,
        ErrorCode::OtherAccount,
        ErrorCode::PurchasePending,
        ErrorCode::PlanElsewhere,
        ErrorCode::NotHubOwner,
        ErrorCode::PlanTooLarge,
        ErrorCode::RecordingUnavailable,
        ErrorCode::AiUnavailable,
        ErrorCode::NoEmail,
        ErrorCode::TermsVersion,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::BadRequest => "bad_request",
            ErrorCode::InvalidEmail => "invalid_email",
            ErrorCode::InvalidCode => "invalid_code",
            ErrorCode::InvalidToken => "invalid_token",
            ErrorCode::PayloadTooLarge => "payload_too_large",
            ErrorCode::Unauthorized => "unauthorized",
            ErrorCode::TokenExpired => "token_expired",
            ErrorCode::SessionRevoked => "session_revoked",
            ErrorCode::BadSignature => "bad_signature",
            ErrorCode::Forbidden => "forbidden",
            ErrorCode::PlanRequired => "plan_required",
            ErrorCode::NotFound => "not_found",
            ErrorCode::MethodNotAllowed => "method_not_allowed",
            ErrorCode::ExistingAccount => "existing_account",
            ErrorCode::Conflict => "conflict",
            ErrorCode::NotLinked => "not_linked",
            ErrorCode::RateLimited => "rate_limited",
            ErrorCode::Internal => "internal",
            ErrorCode::ProviderError => "provider_error",
            ErrorCode::OtherAccount => "other_account",
            ErrorCode::PurchasePending => "purchase_pending",
            ErrorCode::PlanElsewhere => "plan_elsewhere",
            ErrorCode::NotHubOwner => "not_hub_owner",
            ErrorCode::PlanTooLarge => "plan_too_large",
            ErrorCode::RecordingUnavailable => "recording_unavailable",
            ErrorCode::AiUnavailable => "ai_unavailable",
            ErrorCode::NoEmail => "no_email",
            ErrorCode::TermsVersion => "terms_version",
        }
    }

    pub fn status(self) -> StatusCode {
        match self {
            ErrorCode::BadRequest
            | ErrorCode::InvalidEmail
            | ErrorCode::InvalidCode
            | ErrorCode::InvalidToken
            | ErrorCode::TermsVersion => StatusCode::BAD_REQUEST,
            ErrorCode::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::Unauthorized
            | ErrorCode::TokenExpired
            | ErrorCode::SessionRevoked
            | ErrorCode::BadSignature => StatusCode::UNAUTHORIZED,
            ErrorCode::Forbidden | ErrorCode::PlanRequired | ErrorCode::OtherAccount => {
                StatusCode::FORBIDDEN
            }
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            ErrorCode::ExistingAccount
            | ErrorCode::Conflict
            | ErrorCode::NotLinked
            | ErrorCode::PurchasePending
            | ErrorCode::PlanElsewhere => StatusCode::CONFLICT,
            ErrorCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::ProviderError => StatusCode::BAD_GATEWAY,
            ErrorCode::NotHubOwner => StatusCode::FORBIDDEN,
            ErrorCode::PlanTooLarge => StatusCode::CONFLICT,
            ErrorCode::RecordingUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::AiUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::NoEmail => StatusCode::CONFLICT,
        }
    }

    fn default_message(self) -> &'static str {
        match self {
            ErrorCode::BadRequest => "Bad request",
            ErrorCode::InvalidEmail => "That email doesn't look right",
            ErrorCode::InvalidCode => "Wrong or expired code",
            ErrorCode::InvalidToken => "Invalid token",
            ErrorCode::PayloadTooLarge => "Too much data",
            ErrorCode::Unauthorized => "Please sign in",
            ErrorCode::TokenExpired => "Session expired",
            ErrorCode::SessionRevoked => "Signed out",
            ErrorCode::BadSignature => "Signature check failed",
            ErrorCode::Forbidden => "Not allowed",
            ErrorCode::PlanRequired => "Needs Camstead Plus",
            ErrorCode::NotFound => "Not found",
            ErrorCode::MethodNotAllowed => "Method not allowed",
            ErrorCode::ExistingAccount => "Account already exists",
            ErrorCode::Conflict => "Conflict",
            ErrorCode::NotLinked => "The hub isn't linked to an account",
            ErrorCode::RateLimited => "Too many tries. Wait a bit",
            ErrorCode::Internal => "Something went wrong",
            ErrorCode::ProviderError => "Service unavailable",
            ErrorCode::OtherAccount => "This purchase belongs to another account",
            ErrorCode::PurchasePending => "Payment pending",
            ErrorCode::PlanElsewhere => "This plan already renews in another store",
            ErrorCode::NotHubOwner => "This hub belongs to another account",
            ErrorCode::PlanTooLarge => "That plan is too large",
            ErrorCode::RecordingUnavailable => "Cloud recording isn't available here",
            ErrorCode::AiUnavailable => "Cloud AI isn't available right now",
            ErrorCode::NoEmail => "Your account has no email",
            ErrorCode::TermsVersion => "These aren't the current terms",
        }
    }
}
/// An error returned by a handler. Converts into the JSON error response.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    /// Seconds for a `Retry-After` header (429s).
    pub retry_after: Option<u64>,
}

impl ApiError {
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            message: code.default_message().to_string(),
            retry_after: None,
        }
    }

    pub fn with_message(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retry_after: None,
        }
    }

    pub fn retry_after(mut self, seconds: u64) -> Self {
        self.retry_after = Some(seconds);
        self
    }

    pub fn status(&self) -> StatusCode {
        self.code.status()
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::with_message(ErrorCode::BadRequest, message)
    }
    pub fn unauthorized() -> Self {
        Self::new(ErrorCode::Unauthorized)
    }
    pub fn forbidden() -> Self {
        Self::new(ErrorCode::Forbidden)
    }
    pub fn not_found() -> Self {
        Self::new(ErrorCode::NotFound)
    }
    pub fn conflict() -> Self {
        Self::new(ErrorCode::Conflict)
    }
    pub fn rate_limited(retry_after: u64) -> Self {
        Self::new(ErrorCode::RateLimited).retry_after(retry_after)
    }

    /// An internal failure. The detail is logged, never shown.
    pub fn internal(detail: impl std::fmt::Display) -> Self {
        tracing::error!(error = %detail, "internal error");
        Self::new(ErrorCode::Internal)
    }

    pub fn provider(detail: impl std::fmt::Display) -> Self {
        tracing::error!(error = %detail, "provider error");
        Self::new(ErrorCode::ProviderError)
    }

    pub fn body(&self) -> ErrorBody {
        ErrorBody {
            error: ErrorDetail {
                code: self.code.as_str().to_string(),
                message: self.message.clone(),
            },
        }
    }

    pub fn into_response(self) -> Response {
        let status = self.status();
        let body = serde_json::to_vec(&self.body()).unwrap_or_else(|_| {
            br#"{"error":{"code":"internal","message":"Something went wrong"}}"#.to_vec()
        });
        let mut builder = http::Response::builder()
            .status(status)
            .header(http::header::CONTENT_TYPE, "application/json");
        if let Some(secs) = self.retry_after {
            builder = builder.header(http::header::RETRY_AFTER, secs.to_string());
        }
        builder
            .body(Body::Full(body.into()))
            .unwrap_or_else(|_| http::Response::new(Body::Empty))
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({}): {}",
            self.code.as_str(),
            self.status().as_u16(),
            self.message
        )
    }
}

impl std::error::Error for ApiError {}

impl From<ApiError> for Response {
    fn from(err: ApiError) -> Self {
        err.into_response()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_has_a_distinct_string_and_non_success_status() {
        let mut seen = std::collections::HashSet::new();
        for code in ErrorCode::ALL {
            assert!(seen.insert(code.as_str()), "duplicate {}", code.as_str());
            assert!(!code.status().is_success());
        }
    }

    #[test]
    fn contract_statuses() {
        assert_eq!(ErrorCode::BadSignature.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(ErrorCode::ExistingAccount.status(), StatusCode::CONFLICT);
        assert_eq!(
            ErrorCode::RateLimited.status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        assert_eq!(ErrorCode::ProviderError.status(), StatusCode::BAD_GATEWAY);
        // contracts/homes.md
        assert_eq!(ErrorCode::PlanRequired.status(), StatusCode::FORBIDDEN);
        assert_eq!(ErrorCode::PlanRequired.as_str(), "plan_required");
        assert_eq!(ErrorCode::NotLinked.status(), StatusCode::CONFLICT);
        assert_eq!(ErrorCode::NotLinked.as_str(), "not_linked");
        assert_eq!(ErrorCode::NoEmail.status(), StatusCode::CONFLICT);
        assert_eq!(ErrorCode::NoEmail.as_str(), "no_email");
    }

    /// The app words a wrong sign-in code from this body.
    #[test]
    fn invalid_code_matches_the_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../contracts/fixtures/auth/error_invalid_code.json"
        ))
        .unwrap();
        let body = ApiError::new(ErrorCode::InvalidCode).body();
        assert_eq!(serde_json::to_value(body).unwrap(), fixture);
        assert_eq!(ErrorCode::InvalidCode.status(), StatusCode::BAD_REQUEST);
    }

    /// The app offers "Move here" (`restore: true`) on this body.
    #[test]
    fn other_account_matches_the_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../contracts/fixtures/plans/error_other_account.json"
        ))
        .unwrap();
        let body = ApiError::new(ErrorCode::OtherAccount).body();
        assert_eq!(serde_json::to_value(body).unwrap(), fixture);
        assert_eq!(ErrorCode::OtherAccount.status(), StatusCode::FORBIDDEN);
        assert_eq!(ErrorCode::PurchasePending.status(), StatusCode::CONFLICT);
    }

    /// Stripe Checkout refuses a plan that renews in another store
    /// (ADR 0110); the app says where from the entitlements' `store`.
    #[test]
    fn plan_elsewhere_matches_the_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../contracts/fixtures/plans/error_plan_elsewhere.json"
        ))
        .unwrap();
        let body = ApiError::new(ErrorCode::PlanElsewhere).body();
        assert_eq!(serde_json::to_value(body).unwrap(), fixture);
        assert_eq!(ErrorCode::PlanElsewhere.status(), StatusCode::CONFLICT);
    }
}
