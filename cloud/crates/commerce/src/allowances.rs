//! The paid relay allowance (`contracts/purchases.md` → Relay allowance of
//! a linked hub) and the entitlements every phase 4 piece reads.
//!
//! - [`CommerceEntitlements`]: `camstead_plans::EntitlementSource` over the
//!   purchases.
//! - [`AccountAllowances`]: `camstead_metering::Allowances` over
//!   `HubOwners` and the purchases. A linked hub gets its owner's monthly
//!   amount (plan + Extra relay) each month, then the account's top-ups,
//!   which every hub of the account shares. The metering pass charges what a
//!   hub used past its monthly amount to the top-ups ([`Allowances::settle`]):
//!   the charge for a hub's month is a target (`min(over, charged + left)`),
//!   so passes never charge twice, and a monthly amount that grew gives the
//!   charge back. Everything is read live, so a purchase counts from the
//!   next `POST /v1/relay/ice`.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_domain::plans::Entitlements;
use camstead_metering::{Allowance, Allowances};
use camstead_plans::{EntitlementSource, HubOwners};
use camstead_platform::error::ApiError;

use crate::purchases::Commerce;

/// The account's entitlements from its purchases.
pub struct CommerceEntitlements(pub Arc<Commerce>);

#[async_trait]
impl EntitlementSource for CommerceEntitlements {
    async fn entitlements(&self, account_id: &str) -> Result<Entitlements, ApiError> {
        self.0.entitlements(account_id).await
    }
}

pub struct AccountAllowances {
    pub owners: Arc<dyn HubOwners>,
    pub commerce: Arc<Commerce>,
}

/// What a linked hub's month stands on.
struct Basis {
    account: String,
    /// Plan + Extra relay a month.
    monthly: u64,
    /// Top-ups left.
    left: u64,
    /// Top-ups this hub's month already used.
    charged: u64,
    paid: bool,
}

impl Basis {
    fn allowance(&self) -> Allowance {
        Allowance {
            limit_bytes: self
                .monthly
                .saturating_add(self.charged)
                .saturating_add(self.left),
            // Anyone who paid for relay is never paused by the budget guard.
            free: !(self.paid || self.charged > 0 || self.left > 0),
        }
    }
}

impl AccountAllowances {
    pub fn new(owners: Arc<dyn HubOwners>, commerce: Arc<Commerce>) -> Self {
        Self { owners, commerce }
    }

    async fn basis(&self, hub_id: &str, month: &str) -> Result<Option<Basis>, ApiError> {
        let Some(account) = self.owners.owner_of(hub_id).await? else {
            return Ok(None);
        };
        let store = &self.commerce.store;
        let (e, charged) = tokio::join!(
            self.commerce.purchased(&account),
            store.charged(&account, month, hub_id)
        );
        let (e, charged) = (e?, charged?);
        Ok(Some(Basis {
            monthly: e.relay.monthly_bytes.saturating_add(e.relay.extra_bytes),
            left: e.relay.topup_bytes,
            charged,
            paid: e.is_paid() || e.relay.extra_bytes > 0,
            account,
        }))
    }
}

#[async_trait]
impl Allowances for AccountAllowances {
    async fn allowance(&self, hub_id: &str, month: &str) -> Result<Allowance, ApiError> {
        Ok(self
            .basis(hub_id, month)
            .await?
            .map_or(Allowance::FREE, |b| b.allowance()))
    }

    async fn settle(
        &self,
        hub_id: &str,
        month: &str,
        used_bytes: u64,
    ) -> Result<Allowance, ApiError> {
        for _ in 0..4 {
            let Some(b) = self.basis(hub_id, month).await? else {
                return Ok(Allowance::FREE);
            };
            let over = used_bytes.saturating_sub(b.monthly);
            let target = over.min(b.charged.saturating_add(b.left));
            if target == b.charged {
                return Ok(b.allowance());
            }
            let now = self.commerce.clock.now_secs();
            if self
                .commerce
                .store
                .charge(&b.account, month, hub_id, b.charged, target, now)
                .await?
            {
                tracing::info!(
                    hub = %hub_id,
                    month,
                    charged = target,
                    was = b.charged,
                    "relay top-ups charged"
                );
                let left = if target > b.charged {
                    b.left - (target - b.charged)
                } else {
                    b.left + (b.charged - target)
                };
                return Ok(Basis {
                    charged: target,
                    left,
                    ..b
                }
                .allowance());
            }
            // Another pass or a purchase moved it meanwhile: read again.
        }
        Err(ApiError::internal("relay top-up charge kept changing"))
    }
}
