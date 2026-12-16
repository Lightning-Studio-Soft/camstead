//! Camstead cloud's metered relay (ADR 0015, `contracts/relay.md`).
//!
//! - [`ice`]: `POST /v1/relay/ice`, hub-signed: TURN credentials for a
//!   paired device and the home's [`RelayStatus`](camstead_domain::relay::RelayStatus).
//! - [`status`]: the rules (1 GB free a month, `warning` at 80 %, the 100 MB
//!   control budget, the budget estimate), as pure functions.
//! - [`allowance`]: a home's monthly allowance (free now; plans in 4a).
//! - [`store`]: usage, issued credentials and the month's guard (DynamoDB
//!   or memory).
//! - [`usage`]: relayed bytes from Cloudflare analytics (or a file for QA).
//! - [`cloudflare`]: Cloudflare Realtime TURN credentials and revocation.
//! - [`poller`]: the metering pass (usage, revocation, budget guard).
//!
//! This is the closed side of ADR 0017: `wiring` uses it, the self-hosted
//! helper never does (it answers `404` for `/v1/relay/ice`).

pub mod allowance;
pub mod cloudflare;
pub mod fake;
pub mod ice;
pub mod poller;
pub mod status;
pub mod store;
pub mod usage;

pub use allowance::{Allowance, Allowances, FreeAllowances};
pub use cloudflare::{CloudflareConfig, CloudflareTurn};
pub use fake::FakeTurn;
pub use ice::{ICE_PATH, IceLimits, IceState};
pub use poller::{PollReport, Poller};
pub use store::{DdbStore, MemoryStore, MeteringStore};
pub use usage::{CloudflareAnalytics, FakeUsage, FileUsage, NoUsage, UsageSource};
