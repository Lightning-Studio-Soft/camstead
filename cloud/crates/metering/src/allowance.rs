//! How much relay a home gets a month. Unlinked hubs and accounts with
//! nothing bought are free (1 GB). Phase 4a's paid allowances (Plus,
//! Lifetime Plus, Extra relay, top-ups; ADR 0016, `contracts/purchases.md`)
//! implement [`Allowances`] over accounts in `camstead-commerce`.

use async_trait::async_trait;
use camstead_platform::error::ApiError;

use crate::status::FREE_RELAY_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowance {
    /// Relayed bytes a month before the home is `limited` (with top-ups:
    /// the monthly amount, what the month charged and what's left).
    pub limit_bytes: u64,
    /// Free homes pause when the monthly budget guard trips; paid relay
    /// doesn't.
    pub free: bool,
}

impl Allowance {
    pub const FREE: Allowance = Allowance {
        limit_bytes: FREE_RELAY_BYTES,
        free: true,
    };
}

#[async_trait]
pub trait Allowances: Send + Sync {
    /// The hub's allowance in `month` (`yyyy-mm`, UTC), read live: a
    /// purchase counts from the next request.
    async fn allowance(&self, hub_id: &str, month: &str) -> Result<Allowance, ApiError>;

    /// The metering pass, with what the hub relayed this month so far:
    /// paid allowances charge top-ups for what it used past the monthly
    /// amount (never twice; given back when the monthly amount grew), then
    /// answer the allowance.
    async fn settle(
        &self,
        hub_id: &str,
        month: &str,
        _used_bytes: u64,
    ) -> Result<Allowance, ApiError> {
        self.allowance(hub_id, month).await
    }
}

/// Every home on the free allowance (no accounts: tests, and the cloud
/// before purchases are wired).
pub struct FreeAllowances;

#[async_trait]
impl Allowances for FreeAllowances {
    async fn allowance(&self, _hub_id: &str, _month: &str) -> Result<Allowance, ApiError> {
        Ok(Allowance::FREE)
    }
}
