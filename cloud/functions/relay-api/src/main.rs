//! `relay-api` Lambda: POST /v1/relay/push, the camera alert routes
//! (/v1/alerts/*), alert pictures (/v1/relay/pictures/{id}), POST
//! /v1/relay/ice, GET /v1/turn, GET /v1/helper, cloud recording
//! (/v1/recording*, contracts/recording.md) and Cloud AI (/v1/ai*,
//! contracts/ai.md; off without anthropic/api_key).

use std::sync::Arc;

use camstead_aws::Shared;
use camstead_aws::config::ssm_prefix;

#[tokio::main]
async fn main() -> Result<(), lambda_http::Error> {
    camstead_platform::logging::init();
    let shared = Shared::from_aws().await?;
    let fcm = camstead_wiring::fcm_aws(&shared).await?;
    let owners = camstead_wiring::hub_owners(&shared.ddb, &shared.tables);
    // Alert limits follow the hub owner's plan (contracts/push.md).
    let plans = camstead_wiring::hub_plans(
        &shared,
        owners.clone(),
        camstead_wiring::entitlement_source_aws(&shared),
    );
    let push = Arc::new(camstead_wiring::push_state(&shared, fcm.clone(), plans));
    let alerts = Arc::new(camstead_wiring::alerts_state(&shared, fcm));
    let metering = match &shared.ssm {
        Some(ssm) => camstead_wiring::metering_from_ssm(ssm, &ssm_prefix(shared.env)).await,
        None => camstead_wiring::Metering::unavailable(),
    };
    let ice = Arc::new(camstead_wiring::ice_state(
        &shared,
        &metering,
        owners.clone(),
    ));
    let recording = camstead_wiring::recording_aws(&shared, owners).await;
    let ai = camstead_wiring::ai_aws(&shared).await;
    camstead_aws::lambda::run(camstead_wiring::with_ai(
        camstead_wiring::with_recording(
            camstead_wiring::relay_app(&shared, push, alerts, ice),
            recording,
        ),
        ai,
    ))
    .await
}
