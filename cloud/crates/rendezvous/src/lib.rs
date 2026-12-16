//! The rendezvous (`contracts/signaling.md`): a WebSocket relay that lets a
//! phone and a hub exchange signed WebRTC offers/answers. It never verifies
//! or reads envelopes (they're signed end to end); it only checks the hub's
//! `hello` signature and keeps `hubId → publicKey` (trust on first use).
//!
//! The protocol lives in [`engine::Rendezvous`], behind three traits:
//! [`engine::Registry`] (connections + session routes), [`engine::Outbox`]
//! (deliver a frame / close a connection) and [`hub_keys::HubKeys`].
//!
//! | Deployment | Registry | Outbox | Hub keys |
//! |---|---|---|---|
//! | self-hosted helper (`local` feature) | [`memory::MemoryRegistry`] | `local::ChannelOutbox` (axum WebSocket) | [`hub_keys::FileHubKeys`] |
//! | Camstead cloud's local server (`local` feature) | [`memory::MemoryRegistry`] | `local::ChannelOutbox` | `camstead_aws::DdbHubKeys` |
//! | Camstead cloud on AWS (closed `camstead-aws`, ADR 0025) | `camstead_aws::DdbRegistry` | `camstead_aws::rendezvous_ws::ApiGwOutbox` (PostToConnection) | `camstead_aws::DdbHubKeys` |
//! | unit tests | [`memory::MemoryRegistry`] | [`testing::CollectingOutbox`] | [`hub_keys::MemoryHubKeys`] |
//!
//! [`testing`] holds the protocol scenarios every [`engine::Registry`] must
//! pass, so other stores run them too.

pub mod engine;
pub mod hub_keys;
pub mod memory;
pub mod testing;

#[cfg(feature = "local")]
pub mod local;

pub use engine::{Flow, Limits, PlanNoticeCount, Rendezvous, Role};
pub use hub_keys::{FileHubKeys, HubKeys, KeyCheck, MemoryHubKeys};
