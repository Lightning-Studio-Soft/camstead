//! `commerce-api` Lambda: GET /v1/me/entitlements, GET /v1/plans/offer,
//! POST /v1/purchases/{apple,google}, and the stores' notifications
//! (POST /v1/store/{apple,google}/notifications). contracts/purchases.md.

use std::sync::Arc;

use camstead_aws::Shared;
use camstead_platform::App;

#[tokio::main]
async fn main() -> Result<(), lambda_http::Error> {
    camstead_platform::logging::init();
    let shared = Shared::from_aws().await?;
    let state = Arc::new(camstead_wiring::commerce_state_aws(&shared).await?);
    // `recording` in the entitlements (contracts/recording.md).
    camstead_wiring::attach_recording(&state.commerce, &shared.ddb, &shared.tables);
    // Each change tells the account's linked hubs (contracts/homes.md §9).
    camstead_wiring::attach_plan_notices(&state.commerce, &shared);
    camstead_aws::lambda::run(App::new().mount(camstead_commerce::router(state).into_service()))
        .await
}
