//! Purchases in account export and deletion, and the App Review account.
//!
//! Guests can't buy (`POST /v1/purchases/*` wants a member), so a guest
//! merging into a member brings no purchases: `merge` is the default no-op.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_domain::auth::ExportResponse;
use camstead_platform::error::ApiError;
use camstead_platform::hooks::AccountHooks;

use crate::purchases::Commerce;

pub struct CommerceHooks(pub Arc<Commerce>);

#[async_trait]
impl AccountHooks for CommerceHooks {
    fn name(&self) -> &'static str {
        "commerce"
    }

    /// `purchases`: the entitlements and every purchase on the account.
    async fn export(&self, user_id: &str, out: &mut ExportResponse) -> Result<(), ApiError> {
        let c = &self.0;
        let now = c.clock.now_secs();
        let rows = c.store.rows(user_id).await?;
        let purchases: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| {
                serde_json::json!({
                    "store": r.store.as_str(),
                    "productId": r.product_id,
                    "state": r.state(now),
                    "startedAt": chrono::DateTime::from_timestamp(r.started_at, 0),
                    "expiresAt": r.expires_at.and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
                })
            })
            .collect();
        out.sections.insert(
            "purchases".into(),
            serde_json::json!({
                "entitlements": c.entitlements(user_id).await?,
                "purchases": purchases,
            }),
        );
        Ok(())
    }

    /// Rows, top-ups and charges go; the store purchases are released, so
    /// the same store account can restore them into a new account.
    async fn purge(&self, user_id: &str) -> Result<(), ApiError> {
        self.0.store.purge(user_id, self.0.clock.now_secs()).await
    }

    /// Plus for 30 days from each sign-in, so App Review reaches every
    /// Plus feature (it can still buy Extra relay, top-ups or Lifetime Plus
    /// in the sandbox).
    async fn review_account(&self, user_id: &str) -> Result<(), ApiError> {
        self.0.grant_review(user_id).await
    }
}
