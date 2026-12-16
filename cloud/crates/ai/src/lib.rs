//! Camstead Cloud AI (ADR 0116, `contracts/ai.md`) on Claude Haiku 5.5:
//!
//! - [`anthropic`]: the Claude API over HTTP ([`HttpAnthropic`]) behind
//!   the [`Anthropic`] trait; retries, `stop_reason`, usage and prices;
//! - [`prompts`]: the three requests (description with structured output,
//!   summary, Ask with tools), cached system prompts;
//! - [`frames`]: what a hub's frames may be;
//! - [`service`]: who may use it, caps, the description pipeline;
//! - [`chat`]: Ask's tool loop over the account's own history;
//! - [`summary`]: the hourly job on Message Batches;
//! - [`store`]: what is kept ([`MemoryAiStore`]; [`DdbAiStore`]);
//! - [`access`]: the `ai` entitlement, read through [`AiAccess`];
//! - [`fake`]: the fake API for tests and the local server.
//!
//! Hosted only (ADR 0026): the self-hosted helper never links it, and the
//! hub never depends on it (it only calls two hub-signed routes).

pub mod access;
pub mod anthropic;
pub mod chat;
pub mod ddb;
pub mod fake;
pub mod frames;
pub mod prompts;
pub mod routes;
pub mod service;
pub mod store;
pub mod summary;

pub use access::{AiAccess, AllAi, AnyAi, EntitlementAi, FixedAi};
pub use anthropic::{AiError, Anthropic, HttpAnthropic, MODEL};
pub use ddb::DdbAiStore;
pub use fake::FakeAnthropic;
pub use routes::{AiHooks, AiState, router};
pub use service::AiService;
pub use store::{AiStore, MemoryAiStore};
pub use summary::{SummaryJob, SummaryReport};
