//! Shared plumbing for every Camstead cloud service: routing, errors,
//! tokens, signatures, time, ids, configuration, idempotency, rate limits
//! and logging.
//!
//! Open source with the self-hosted helper (ADR 0017), so nothing here
//! talks to AWS: the DynamoDB stores behind [`rate_limit::Counters`] and
//! [`idempotency::Replies`], SSM, the shared AWS context and the Lambda
//! adapter live in the closed `camstead-aws` crate (ADR 0025).
//!
//! Why accounts are our own: docs/decisions/0002-cloud-auth-service.md.

pub mod auth;
pub mod body;
pub mod clock;
pub mod config;
pub mod ed25519;
pub mod error;
pub mod hooks;
pub mod i18n;
pub mod idempotency;
pub mod ids;
pub mod jwt;
pub mod locale;
pub mod logging;
pub mod rate_limit;
pub mod router;

pub use body::{Body, Request, Response};
pub use error::{ApiError, ApiResult, ErrorCode};
pub use router::{App, Ctx, Dispatch, Router};
