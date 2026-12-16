//! Camstead cloud on AWS: the closed side of ADR 0017 (ADR 0025).
//!
//! The open crates (`camstead-platform`, `-rendezvous`, `-relay`, built
//! into the self-hosted helper) define traits and keep their stores in
//! files and memory. Camstead cloud's stores and AWS plumbing live here:
//!
//! | Open trait / type | Here |
//! |---|---|
//! | `rendezvous::engine::Registry` | [`DdbRegistry`] (`camstead-connections-{env}`) |
//! | `rendezvous::HubKeys` | [`DdbHubKeys`] (hubs table) |
//! | `rendezvous::engine::Outbox` | [`rendezvous_ws::ApiGwOutbox`] and the `rendezvous-ws` Lambda ([`rendezvous_ws::run`]) |
//! | `platform::rate_limit::Counters` | [`DdbCounters`], or [`rate_limiter`] |
//! | `platform::idempotency::Replies` | [`DdbReplies`], or [`idempotency`] |
//! | `relay::AlertChannels` | [`DdbAlertChannels`] (hubs table) |
//! | `relay::PictureStore` | [`DdbPictures`] (hubs table) |
//! | `homes::HomeStore` | [`DdbHomes`] (hubs table; `contracts/homes.md`) |
//! | `homes::Accounts` | [`DdbAccounts`] (the identity table's profiles, read only) |
//! | `homes::HomeMail` | [`SesHomeMail`] (SES) |
//! | `platform::App` on Lambda | [`lambda::run`] (API Gateway HTTP API) |
//!
//! Plus [`config`] (table names, SSM), [`context::Shared`] and [`ddb`]
//! (client, attribute helpers, local tables).

pub mod accounts;
pub mod alert_channels;
pub mod config;
pub mod context;
pub mod ddb;
pub mod home_mail;
pub mod homes;
pub mod hub_keys;
pub mod idempotency;
pub mod lambda;
pub mod pictures;
pub mod rate_limit;
pub mod registry;
pub mod rendezvous_ws;

pub use accounts::DdbAccounts;
pub use alert_channels::DdbAlertChannels;
pub use config::{Ssm, Tables};
pub use context::Shared;
pub use home_mail::SesHomeMail;
pub use homes::DdbHomes;
pub use hub_keys::DdbHubKeys;
pub use idempotency::DdbReplies;
pub use pictures::DdbPictures;
pub use rate_limit::DdbCounters;
pub use registry::DdbRegistry;

use std::sync::Arc;

use camstead_platform::idempotency::Idempotency;
use camstead_platform::rate_limit::RateLimiter;

/// Rate limits on DynamoDB counters in `table`.
pub fn rate_limiter(client: aws_sdk_dynamodb::Client, table: impl Into<String>) -> RateLimiter {
    RateLimiter::new(Arc::new(DdbCounters::new(client, table)))
}

/// Idempotent replies in `table`.
pub fn idempotency(client: aws_sdk_dynamodb::Client, table: impl Into<String>) -> Idempotency {
    Idempotency::new(Arc::new(DdbReplies::new(client, table)))
}
