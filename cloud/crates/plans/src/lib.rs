//! What every phase 4 piece shares (`contracts/plans.md`):
//!
//! - [`EntitlementSource`]: an account's entitlements. Purchases (4a) back
//!   it with the stores' receipts; Plus features and cloud recording (4b)
//!   read it.
//! - [`HubOwners`]: the account a hub is linked to. Hub linking (4a) backs
//!   it; the relay allowance reads it, since a linked hub uses its owner's
//!   relay.
//!
//! The in-memory versions serve tests, and the self-hosted helper, where
//! every account is free ([`FreeForAll`]) and no hub is linked
//! ([`NoHubOwners`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_domain::plans::Entitlements;
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;

#[async_trait]
pub trait EntitlementSource: Send + Sync {
    /// The account's entitlements now; free when it has bought nothing.
    async fn entitlements(&self, account_id: &str) -> Result<Entitlements, ApiError>;
}

#[async_trait]
pub trait HubOwners: Send + Sync {
    /// The account the hub is linked to, if any.
    async fn owner_of(&self, hub_id: &str) -> Result<Option<String>, ApiError>;
}

/// Every account free: the self-hosted helper, and the cloud before 4a.
pub struct FreeForAll;

#[async_trait]
impl EntitlementSource for FreeForAll {
    async fn entitlements(&self, _account_id: &str) -> Result<Entitlements, ApiError> {
        Ok(Entitlements::free())
    }
}

/// No hub linked to any account.
pub struct NoHubOwners;

#[async_trait]
impl HubOwners for NoHubOwners {
    async fn owner_of(&self, _hub_id: &str) -> Result<Option<String>, ApiError> {
        Ok(None)
    }
}

/// Entitlements set by hand (tests, fakes): free unless set.
#[derive(Default)]
pub struct MemoryEntitlements(Mutex<HashMap<String, Entitlements>>);

impl MemoryEntitlements {
    pub fn set(&self, account_id: &str, e: Entitlements) {
        self.0
            .lock()
            .expect("poisoned")
            .insert(account_id.to_string(), e);
    }
}

#[async_trait]
impl EntitlementSource for MemoryEntitlements {
    async fn entitlements(&self, account_id: &str) -> Result<Entitlements, ApiError> {
        Ok(self
            .0
            .lock()
            .expect("poisoned")
            .get(account_id)
            .cloned()
            .unwrap_or_else(Entitlements::free))
    }
}

/// Hub links set by hand (tests, fakes).
#[derive(Default)]
pub struct MemoryHubOwners(Mutex<HashMap<String, String>>);

impl MemoryHubOwners {
    pub fn link(&self, hub_id: &str, account_id: &str) {
        self.0
            .lock()
            .expect("poisoned")
            .insert(hub_id.to_string(), account_id.to_string());
    }
    pub fn unlink(&self, hub_id: &str) {
        self.0.lock().expect("poisoned").remove(hub_id);
    }
}

#[async_trait]
impl HubOwners for MemoryHubOwners {
    async fn owner_of(&self, hub_id: &str) -> Result<Option<String>, ApiError> {
        Ok(self.0.lock().expect("poisoned").get(hub_id).cloned())
    }
}

/// A hub's owner account and its entitlements, for routes that only know
/// the hub (the push relay's alert limits): [`HubOwners`] then
/// [`EntitlementSource`], remembered for [`HubPlans::TTL_SECS`] per hub so
/// a burst of alerts costs one lookup.
pub struct HubPlans {
    owners: Arc<dyn HubOwners>,
    entitlements: Arc<dyn EntitlementSource>,
    clock: Arc<dyn Clock>,
    /// hub → (looked up at, owner and entitlements).
    cache: Mutex<HashMap<String, (i64, Option<OwnerPlan>)>>,
}

/// A hub's owner account and its entitlements.
pub type OwnerPlan = (String, Entitlements);

impl HubPlans {
    /// How long an answer is kept (seconds).
    pub const TTL_SECS: i64 = 60;
    /// Hubs remembered at most (older answers go first).
    const MAX_CACHED: usize = 10_000;

    pub fn new(
        owners: Arc<dyn HubOwners>,
        entitlements: Arc<dyn EntitlementSource>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            owners,
            entitlements,
            clock,
            cache: Mutex::default(),
        }
    }

    /// The hub's owner account and its entitlements; `None` for a hub
    /// that isn't linked.
    pub async fn of(&self, hub_id: &str) -> Result<Option<OwnerPlan>, ApiError> {
        let now = self.clock.now_secs();
        if let Ok(cache) = self.cache.lock()
            && let Some((at, v)) = cache.get(hub_id)
            && now - at < Self::TTL_SECS
        {
            return Ok(v.clone());
        }
        let v = match self.owners.owner_of(hub_id).await? {
            Some(account) => {
                let e = self.entitlements.entitlements(&account).await?;
                Some((account, e))
            }
            None => None,
        };
        if let Ok(mut cache) = self.cache.lock() {
            cache.retain(|_, (at, _)| now - *at < Self::TTL_SECS);
            if cache.len() < Self::MAX_CACHED {
                cache.insert(hub_id.to_string(), (now, v.clone()));
            }
        }
        Ok(v)
    }

    /// Whether the hub's owner has higher alert limits (Plus, Lifetime
    /// Plus). A lookup that fails counts as no: alerts keep flowing at the
    /// free limits.
    pub async fn higher_alert_limits(&self, hub_id: &str) -> bool {
        match self.of(hub_id).await {
            Ok(Some((_, e))) => e.is_paid() && e.features.higher_alert_limits,
            Ok(None) => false,
            Err(e) => {
                tracing::warn!(hub = %hub_id, error = %e.message, "plan lookup failed; free limits");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use camstead_domain::plans::{Features, Plan, PlanState};
    use camstead_platform::clock::FakeClock;

    use super::*;

    fn plus() -> Entitlements {
        let mut e = Entitlements::free();
        e.plan = Plan::Plus;
        e.state = PlanState::Active;
        e.features = Features::PLUS;
        e
    }

    #[tokio::test]
    async fn hub_plans_follow_the_owner_and_cache_a_minute() {
        let owners = Arc::new(MemoryHubOwners::default());
        let ents = Arc::new(MemoryEntitlements::default());
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-12T16:00:00Z"));
        let plans = HubPlans::new(owners.clone(), ents.clone(), clock.clone());
        assert!(!plans.higher_alert_limits("h").await, "not linked");
        assert_eq!(plans.of("h").await.unwrap(), None);

        owners.link("h", "a");
        ents.set("a", plus());
        // Still the cached answer for a minute.
        assert!(!plans.higher_alert_limits("h").await);
        clock.advance(chrono::Duration::seconds(HubPlans::TTL_SECS));
        assert!(plans.higher_alert_limits("h").await);
        assert_eq!(plans.of("h").await.unwrap().unwrap().0, "a");

        // A plan on hold works like free.
        let mut hold = plus();
        hold.state = PlanState::Hold;
        ents.set("a", hold);
        clock.advance(chrono::Duration::seconds(HubPlans::TTL_SECS));
        assert!(!plans.higher_alert_limits("h").await);
    }

    #[tokio::test]
    async fn memory_sources_default_to_free_and_unlinked() {
        let e = MemoryEntitlements::default();
        assert_eq!(e.entitlements("a").await.unwrap(), Entitlements::free());
        let mut plus = Entitlements::free();
        plus.plan = Plan::Plus;
        plus.state = PlanState::Trial;
        plus.features = Features::PLUS;
        e.set("a", plus.clone());
        assert_eq!(e.entitlements("a").await.unwrap(), plus);
        assert_eq!(e.entitlements("b").await.unwrap(), Entitlements::free());

        let o = MemoryHubOwners::default();
        assert_eq!(o.owner_of("h").await.unwrap(), None);
        o.link("h", "a");
        assert_eq!(o.owner_of("h").await.unwrap().as_deref(), Some("a"));
        o.unlink("h");
        assert_eq!(o.owner_of("h").await.unwrap(), None);
        assert_eq!(
            FreeForAll.entitlements("x").await.unwrap(),
            Entitlements::free()
        );
        assert_eq!(NoHubOwners.owner_of("h").await.unwrap(), None);
    }
}
