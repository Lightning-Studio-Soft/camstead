//! Camstead cloud recording (phase 4b, ADR 0029, `contracts/recording.md`).
//!
//! - [`plans`]: an account's plans as stored and the rules that decide what
//!   each camera uploads (budget = the subscription's tier; downgrades at
//!   once, upgrades when paid; a lapse ends everything; retired prefixes
//!   deleted 30 days later). Pure functions.
//! - [`service`]: read, decide, save (optimistic, retried); what a hub is
//!   told, with credentials scoped to its prefixes.
//! - [`routes`]: `GET /v1/recording`, `PUT`/`DELETE
//!   /v1/recording/cameras/{hubId}/{cameraId}`, `POST /v1/recording/hub`.
//! - [`minter`]: Cloudflare R2 temporary credentials ([`R2Minter`]); the
//!   local server's [`StaticMinter`].
//! - [`bucket`]: deleting prefixes (S3 API / memory).
//! - [`sweep`]: the daily pass.
//! - [`store`]: one document per account (DynamoDB / memory).
//! - [`subscriptions`]: the account's recording tier from purchases
//!   ([`CommerceSubscriptions`], `camstead-commerce`); [`RecordingService`]
//!   fills `recording` in the entitlements as `commerce`'s [`RecordingView`](camstead_commerce::RecordingView).
//!
//! Hosted only (ADR 0026): the self-hosted helper never links it; its hubs
//! get `404` and record to their own storage.

pub mod bucket;
pub mod hooks;
pub mod minter;
pub mod plans;
pub mod routes;
pub mod service;
pub mod store;
pub mod subscriptions;
pub mod sweep;

pub use bucket::{MemoryBucket, RecordingBucket, S3Bucket};
pub use camstead_domain::recording::RecordingStorage;
pub use hooks::RecordingHooks;
pub use minter::{Access, FakeMinter, Minter, R2Config, R2Minter, StaticMinter};
pub use plans::{AccountRecording, StoredCamera};
pub use routes::{FtpsConfig, RecordingState, router, unavailable_router};
pub use service::RecordingService;
pub use store::{DdbRecordingStore, MemoryRecordingStore, RecordingStore};
pub use subscriptions::{
    CommerceSubscriptions, MemoryRecordingSubscriptions, NoRecordingSubscriptions,
    RecordingSubscriptions,
};
pub use sweep::{SweepReport, Sweeper};
