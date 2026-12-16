//! An account's cloud recording subscription as the stores report it: the
//! tier (`recording.tier.<cents>`, one subscription group) bought through
//! purchases (`camstead-commerce`: App Store and Play receipts and
//! notifications, checked by our cloud), whose cents are the plans' budget.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use camstead_commerce::Commerce;
use camstead_domain::plans::{CloudPlan, CloudTier};
use camstead_domain::recording::RecordingSubscription;
use camstead_platform::error::ApiError;

#[async_trait]
pub trait RecordingSubscriptions: Send + Sync {
    /// The account's recording subscription (its latest one, whatever its
    /// state), or `None` if it never bought one.
    async fn recording_subscription(
        &self,
        account_id: &str,
    ) -> Result<Option<RecordingSubscription>, ApiError>;

    /// The account's paid cloud bundle (ADR 0118), `None` without one.
    async fn cloud_plan(&self, _account_id: &str) -> Result<Option<CloudPlan>, ApiError> {
        Ok(None)
    }
}

/// From the account's purchases (hosted and the local server, whose fake
/// store sells the tiers too).
pub struct CommerceSubscriptions(pub Arc<Commerce>);

#[async_trait]
impl RecordingSubscriptions for CommerceSubscriptions {
    async fn recording_subscription(
        &self,
        account_id: &str,
    ) -> Result<Option<RecordingSubscription>, ApiError> {
        self.0.recording_subscription(account_id).await
    }

    async fn cloud_plan(&self, account_id: &str) -> Result<Option<CloudPlan>, ApiError> {
        self.0.cloud_plan(account_id).await
    }
}

/// Nobody subscribed.
pub struct NoRecordingSubscriptions;

#[async_trait]
impl RecordingSubscriptions for NoRecordingSubscriptions {
    async fn recording_subscription(
        &self,
        _account_id: &str,
    ) -> Result<Option<RecordingSubscription>, ApiError> {
        Ok(None)
    }
}

/// Set by hand (tests).
#[derive(Default)]
pub struct MemoryRecordingSubscriptions(
    Mutex<HashMap<String, RecordingSubscription>>,
    Mutex<HashMap<String, CloudPlan>>,
);

impl MemoryRecordingSubscriptions {
    /// The account's paid bundle (`None`: none).
    pub fn set_cloud(&self, account_id: &str, tier: Option<CloudTier>) {
        let mut m = self.1.lock().expect("poisoned");
        match tier {
            Some(t) => m.insert(account_id.to_string(), t.plan()),
            None => m.remove(account_id),
        };
    }

    pub fn set(&self, account_id: &str, sub: Option<RecordingSubscription>) {
        let mut m = self.0.lock().expect("poisoned");
        match sub {
            Some(s) => m.insert(account_id.to_string(), s),
            None => m.remove(account_id),
        };
    }
}

#[async_trait]
impl RecordingSubscriptions for MemoryRecordingSubscriptions {
    async fn recording_subscription(
        &self,
        account_id: &str,
    ) -> Result<Option<RecordingSubscription>, ApiError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| ApiError::internal("subscriptions lock"))?
            .get(account_id)
            .cloned())
    }

    async fn cloud_plan(&self, account_id: &str) -> Result<Option<CloudPlan>, ApiError> {
        Ok(self
            .1
            .lock()
            .map_err(|_| ApiError::internal("subscriptions lock"))?
            .get(account_id)
            .copied())
    }
}
