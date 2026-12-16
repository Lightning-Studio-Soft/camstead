//! `homes-api` Lambda (`contracts/homes.md`): hub links and rejoin tokens,
//! camera claims and join requests, backups, settings sync and the alert
//! history (`/v1/homes/*`, `/v1/me/homes*`, `/v1/me/join-requests*`,
//! `/v1/me/backups*`, `/v1/me/settings`, `/v1/history/{stream}`).

use std::sync::Arc;

use camstead_aws::Shared;

#[tokio::main]
async fn main() -> Result<(), lambda_http::Error> {
    camstead_platform::logging::init();
    let shared = Shared::from_aws().await?;
    let homes = Arc::new(camstead_wiring::homes_state_aws(&shared)?);
    camstead_aws::lambda::run(camstead_wiring::homes_app(homes)).await
}
