//! Cross-service account hooks. `auth` owns accounts but not every table;
//! each service that stores per-user data implements [`AccountHooks`] and is
//! registered with the auth service in `camstead-wiring::account_hooks`.
//!
//! Homes (`camstead_homes::HomesHooks`: linked hubs, claims, join requests,
//! backups, settings) is the first; everything else is keyed by hub id.

use async_trait::async_trait;
use camstead_domain::auth::{ExportResponse, MergeResponse};

use crate::error::ApiError;

#[async_trait]
pub trait AccountHooks: Send + Sync {
    /// Short name for logs.
    fn name(&self) -> &'static str;

    /// Adds this service's data to a user's export (one top-level key in
    /// `out.sections`).
    async fn export(&self, _user_id: &str, _out: &mut ExportResponse) -> Result<(), ApiError> {
        Ok(())
    }

    /// Moves a guest's server-side data into the member account it's
    /// merging into.
    async fn merge(
        &self,
        _from_user: &str,
        _to_user: &str,
        _out: &mut MergeResponse,
    ) -> Result<(), ApiError> {
        Ok(())
    }

    /// Deletes everything this service stores for the user.
    async fn purge(&self, _user_id: &str) -> Result<(), ApiError> {
        Ok(())
    }

    /// The App Review demo account (SSM `/camstead/{env}/review/account`)
    /// just signed in: give it whatever a paying user would have, so every
    /// feature can be reviewed. Called on every sign-in.
    async fn review_account(&self, _user_id: &str) -> Result<(), ApiError> {
        Ok(())
    }
}

/// Tells an account's linked hubs that its plan may have changed, so each
/// asks the cloud now instead of at its next turn (`contracts/homes.md` §9,
/// "Plan notices"). Purchases call it after every change they record.
/// Best effort: it never fails the caller (a purchase, a store's
/// notification); a hub that isn't connected asks when it reconnects.
#[async_trait]
pub trait PlanNotices: Send + Sync {
    async fn plan_changed(&self, account_id: &str);
}

/// No notices (the self-hosted helper, tests, functions with no hub to tell).
pub struct NoPlanNotices;

#[async_trait]
impl PlanNotices for NoPlanNotices {
    async fn plan_changed(&self, _account_id: &str) {}
}
