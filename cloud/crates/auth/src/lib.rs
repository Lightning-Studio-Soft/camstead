//! Accounts and sessions: guest, email code, Sign in with Apple, Google,
//! refresh-token rotation, linking and merge, export and deletion.
//!
//! Camstead's own (docs/decisions/0002). Routes:
//! `/v1/auth/{guest,email/start,email/verify,apple,google,refresh,merge,
//! logout,sessions}`, `/v1/me` (GET/PATCH/DELETE), `/v1/me/terms`, `/v1/me/export`,
//! `/.well-known/jwks.json`, and a computer's browser sign-in
//! `/v1/auth/browser{,/providers,/google,/apple,/exchange,/done}` (ADR 0111).

pub mod browser;
pub mod email;
pub mod handlers;
pub mod oidc;
pub mod profile;
pub mod purge;
pub mod sessions;
pub mod state;

pub use handlers::router;
pub use state::{AuthState, PurgeMode, ReviewAccount};
