//! Alerts to phones, shared by the hub and Camstead cloud (ADR 0017, 0018).
//!
//! - [`push`]: the push v1 payload and its end-to-end encryption to a phone
//!   (`contracts/push.md`). The hub sends its own alerts with it; the cloud
//!   sends the ones cameras post by themselves when no hub runs.
//! - [`picture`]: an alert's picture, sealed for the hub's helper to hold
//!   (ADR 0019).
//! - [`webhook`]: what those cameras post (`contracts/alerts.md`).

pub mod picture;
pub mod push;
pub mod webhook;
