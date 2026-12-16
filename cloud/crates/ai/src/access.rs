//! Whether an account's plan includes Cloud AI.
//!
//! The `ai` entitlement is the plans' (`Entitlements.features.ai`, the
//! Cloud AI bundle, ADR 0118, `contracts/plans.md`), the one source of truth:
//! [`EntitlementAi`] asks [`AiLimits::of`], so a lapsed or refunded bundle
//! has no AI, and the day's limits are the plan's (ADR 0123 §5). Whether the cloud offers AI at all (the
//! key and `ai/enabled`) is `AiService::available`, not this.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_domain::ai::AiLimits;
use camstead_plans::EntitlementSource;
use camstead_platform::error::ApiError;

#[async_trait]
pub trait AiAccess: Send + Sync {
    /// What the account's plan may use today; `None` without Cloud AI.
    async fn limits(&self, account: &str) -> Result<Option<AiLimits>, ApiError>;

    async fn has_ai(&self, account: &str) -> Result<bool, ApiError> {
        Ok(self.limits(account).await?.is_some())
    }
}

/// The account's entitlements: `features.ai` while the plan is paid.
pub struct EntitlementAi(pub Arc<dyn EntitlementSource>);

#[async_trait]
impl AiAccess for EntitlementAi {
    async fn limits(&self, account: &str) -> Result<Option<AiLimits>, ApiError> {
        Ok(AiLimits::of(&self.0.entitlements(account).await?))
    }
}

/// Accounts given AI by hand (tests).
#[derive(Default)]
pub struct FixedAi(Mutex<HashMap<String, AiLimits>>);

impl FixedAi {
    /// Cloud AI's limits.
    pub fn grant(&self, account: &str) {
        self.grant_limits(account, AiLimits::CLOUD_AI);
    }

    pub fn grant_limits(&self, account: &str, limits: AiLimits) {
        if let Ok(mut s) = self.0.lock() {
            s.insert(account.to_string(), limits);
        }
    }

    pub fn revoke(&self, account: &str) {
        if let Ok(mut s) = self.0.lock() {
            s.remove(account);
        }
    }
}

#[async_trait]
impl AiAccess for FixedAi {
    async fn limits(&self, account: &str) -> Result<Option<AiLimits>, ApiError> {
        Ok(self.0.lock().ok().and_then(|s| s.get(account).copied()))
    }
}

/// The best any source gives (the local server: purchases, or
/// `AI_FOR_ALL`).
pub struct AnyAi(pub Vec<Arc<dyn AiAccess>>);

#[async_trait]
impl AiAccess for AnyAi {
    async fn limits(&self, account: &str) -> Result<Option<AiLimits>, ApiError> {
        let mut best: Option<AiLimits> = None;
        for a in &self.0 {
            if let Some(l) = a.limits(account).await?
                && best.is_none_or(|b| l.descriptions > b.descriptions)
            {
                best = Some(l);
            }
        }
        Ok(best)
    }
}

/// Every account (the local server with `AI_FOR_ALL=1`).
pub struct AllAi;

#[async_trait]
impl AiAccess for AllAi {
    async fn limits(&self, _account: &str) -> Result<Option<AiLimits>, ApiError> {
        Ok(Some(AiLimits::CLOUD_AI))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_plans::MemoryEntitlements;

    #[tokio::test]
    async fn ai_only_with_the_cloud_ai_bundle() {
        use camstead_domain::plans::Entitlements;
        let src = Arc::new(MemoryEntitlements::default());
        let a = EntitlementAi(src.clone());
        assert!(!a.has_ai("acct").await.unwrap(), "free: no AI");
        let read = |s: &str| serde_json::from_str::<Entitlements>(s).unwrap();
        src.set(
            "acct",
            read(include_str!(
                "../../../../contracts/fixtures/plans/entitlements_cloud_unlimited30.json"
            )),
        );
        assert!(!a.has_ai("acct").await.unwrap(), "Unlimited 30: no AI");
        src.set(
            "acct",
            read(include_str!(
                "../../../../contracts/fixtures/plans/entitlements_cloud_ai.json"
            )),
        );
        assert!(a.has_ai("acct").await.unwrap(), "the Cloud AI bundle");
    }

    #[tokio::test]
    async fn fixed_grants_and_revokes() {
        let f = FixedAi::default();
        f.grant("a");
        assert!(f.has_ai("a").await.unwrap());
        f.revoke("a");
        assert!(!f.has_ai("a").await.unwrap());
    }
}
