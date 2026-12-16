//! Account purge: every service's data, then the identity rows.
//! Runs inline (Lambda, tests) or spawned (local server).

use camstead_aws::ddb;
use camstead_platform::error::ApiError;

use crate::profile::{self, user_pk};
use crate::sessions;
use crate::state::{AuthState, PurgeMode};

/// Deletes everything stored for `uid`. Idempotent.
pub async fn run(state: &AuthState, uid: &str) -> Result<(), ApiError> {
    for hook in &state.hooks {
        if let Err(e) = hook.purge(uid).await {
            tracing::error!(hook = hook.name(), error = %e, "purge hook failed");
            return Err(e);
        }
    }
    if let Some(p) = profile::get_profile(state, uid).await? {
        profile::delete_identities(state, &p.idps).await?;
    }
    sessions::revoke_all(state, uid).await?;
    ddb::delete_partition(&state.ddb, &state.tables.identity, &user_pk(uid)).await?;
    tracing::info!(user = %uid, "account purged");
    Ok(())
}

/// Starts a purge according to `state.purge`.
pub async fn dispatch(state: std::sync::Arc<AuthState>, uid: String) -> Result<(), ApiError> {
    match &state.purge {
        PurgeMode::Inline => run(&state, &uid).await,
        PurgeMode::Spawn => {
            tokio::spawn(async move {
                if let Err(e) = run(&state, &uid).await {
                    tracing::error!(error = %e, "background purge failed");
                }
            });
            Ok(())
        }
    }
}
