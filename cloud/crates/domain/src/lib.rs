//! Wire types for the Camstead cloud API (auth, `contracts/signaling.md`,
//! `contracts/push.md`, `contracts/relay.md`, `contracts/alerts.md`,
//! `contracts/plans.md`, `contracts/homes.md`), shared
//! by every service and by the e2e tests. JSON is camelCase; times are
//! RFC 3339 UTC.

pub mod ai;
pub mod alerts;
pub mod auth;
pub mod common;
pub mod helper;
pub mod homes;
pub mod plans;
pub mod push;
pub mod recording;
pub mod relay;
pub mod rendezvous;
pub mod turn;

/// Timestamps on the wire.
pub type Timestamp = chrono::DateTime<chrono::Utc>;
