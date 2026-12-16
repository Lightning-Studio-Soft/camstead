//! Everything the auth handlers need, built once per process.

use std::sync::Arc;

use aws_sdk_dynamodb::Client;
use camstead_aws::Tables;
use camstead_platform::clock::Clock;
use camstead_platform::config::Env;
use camstead_platform::hooks::AccountHooks;
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;

use crate::browser::BrowserSignIn;
use crate::email::Mailer;
use crate::oidc::{AppleClient, OidcVerifier};

/// How an account purge runs after `DELETE /v1/me`.
#[derive(Clone)]
pub enum PurgeMode {
    /// Before responding (Lambda; tests).
    Inline,
    /// `tokio::spawn` (the local server, which keeps running).
    Spawn,
}

/// Default domain whose addresses get the fixed e2e code outside prod.
/// `.test` is reserved (RFC 2606), so these addresses never receive mail.
pub const DEFAULT_E2E_EMAIL_DOMAIN: &str = "e2e.camstead.test";

pub struct AuthState {
    pub ddb: Client,
    pub tables: Tables,
    pub keys: Arc<KeySet>,
    pub clock: Arc<dyn Clock>,
    pub env: Env,
    pub mailer: Arc<dyn Mailer>,
    pub apple: Arc<OidcVerifier>,
    pub google: Arc<OidcVerifier>,
    /// Sign in with Apple REST client (code exchange + revoke); optional.
    pub apple_client: Option<AppleClient>,
    /// Google and Apple in a computer's browser (ADR 0111).
    pub browser: BrowserSignIn,
    /// Secret mixed into email-code hashes.
    pub otp_pepper: String,
    /// Fixed code for addresses at [`AuthState::e2e_email_domain`] (never
    /// in prod).
    pub e2e_email_code: Option<String>,
    /// Domain (without `@`) of e2e addresses, env `E2E_EMAIL_DOMAIN`.
    pub e2e_email_domain: String,
    /// The App Review demo account, in every environment.
    pub review: Option<ReviewAccount>,
    /// Other services' per-user data.
    pub hooks: Vec<Arc<dyn AccountHooks>>,
    pub purge: PurgeMode,
    pub rate: RateLimiter,
}

impl AuthState {
    /// Whether this (normalized) address is an e2e address.
    pub fn is_e2e_address(&self, email: &str) -> bool {
        email
            .rsplit_once('@')
            .is_some_and(|(_, domain)| domain == self.e2e_email_domain)
    }

    /// The fixed code for this address, if e2e shortcuts apply.
    pub fn e2e_code_for(&self, email: &str) -> Option<&str> {
        if self.env.is_non_prod() && self.is_e2e_address(email) {
            self.e2e_email_code.as_deref()
        } else {
            None
        }
    }

    /// Whether this (normalized) address is the App Review account.
    pub fn is_review(&self, email: &str) -> bool {
        self.review.as_ref().is_some_and(|r| r.email == email)
    }

    /// The code that signs this address in without an email: e2e
    /// addresses (non-prod) and the App Review account.
    pub fn fixed_code_for(&self, email: &str) -> Option<&str> {
        self.e2e_code_for(email).or_else(|| {
            self.review
                .as_ref()
                .filter(|r| r.email == email)
                .map(|r| r.code.as_str())
        })
    }
}

/// The demo account App Review signs in with: an address that gets a fixed
/// code instead of an email. SSM `/camstead/{env}/review/account` =
/// `{"email": "...", "code": "123456"}`.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ReviewAccount {
    pub email: String,
    pub code: String,
}

impl ReviewAccount {
    /// Normalized, or the reason it can't be used.
    pub fn checked(self) -> Result<Self, &'static str> {
        self.checked_for(camstead_platform::config::Env::Local)
    }

    /// Normalized; in production also refuses trivial placeholder codes.
    pub fn checked_for(self, env: camstead_platform::config::Env) -> Result<Self, &'static str> {
        let email = crate::email::normalize_email(&self.email).ok_or("email is not an address")?;
        if self.code.len() != 6 || !self.code.chars().all(|c| c.is_ascii_digit()) {
            return Err("code is not 6 digits");
        }
        if env == camstead_platform::config::Env::Prod && is_trivial_code(&self.code) {
            return Err("production review code cannot be a trivial sequence");
        }
        Ok(Self {
            email,
            code: self.code,
        })
    }
}

fn is_trivial_code(code: &str) -> bool {
    let bytes = code.as_bytes();
    bytes.iter().all(|&b| b == bytes[0])
        || matches!(code, "123456" | "654321" | "012345" | "123123" | "000123")
}
