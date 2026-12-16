//! Cloud recording on the local server (`RECORDING_S3_*`, see
//! `camstead_wiring::recording_from_env`): plans on DynamoDB Local, hubs
//! linked through `/_local/hubs/owner`, tiers bought from the fake store
//! (`fake:` purchases of `recording.tier.<cents>`, `/_local/store/notify`),
//! and two dev routes:
//!
//!   POST /_local/recording/sweep         the daily sweep now (its report)
//!   POST /_local/recording/usage         `{accountId, usedBytes, thinned?}`:
//!                                        what the sweep would have measured,
//!                                        for the bundle's cap journey (ADR 0118)
//!
//! `RECORDING_SWEEP_SECS` (86400) sets how often the sweep runs by itself.

use std::sync::Arc;

use axum::extract::State;
use axum::response::IntoResponse;
use camstead_aws::Shared;
use camstead_commerce::Commerce;
use camstead_plans::HubOwners;
use camstead_recording::{RecordingState, Sweeper};

pub struct LocalRecording {
    pub state: Arc<RecordingState>,
    sweeper: Arc<Sweeper>,
}

impl LocalRecording {
    /// `None` without `RECORDING_S3_ENDPOINT`. Also fills `recording` in
    /// the entitlements `commerce` answers.
    pub fn from_env(
        shared: &Shared,
        owners: Arc<dyn HubOwners>,
        commerce: Arc<Commerce>,
    ) -> Option<Arc<Self>> {
        let setup = camstead_wiring::recording_from_env()?;
        let service = camstead_wiring::recording_service(
            &shared.ddb,
            &shared.tables,
            setup.minter.clone(),
            owners,
            Arc::clone(&commerce),
            shared.clock.clone(),
        );
        let _ = commerce.recording.set(service.clone());
        let sweeper = Arc::new(Sweeper {
            service: service.clone(),
            bucket: setup.bucket,
        });
        let every: u64 = std::env::var("RECORDING_SWEEP_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(86_400);
        sweeper
            .clone()
            .spawn_interval(std::time::Duration::from_secs(every));
        Some(Arc::new(Self {
            state: Arc::new(camstead_wiring::recording_state(
                shared,
                service,
                ftps_from_env(),
            )),
            sweeper,
        }))
    }

    pub fn routes(self: &Arc<Self>) -> axum::Router {
        axum::Router::new()
            .route("/_local/recording/sweep", axum::routing::post(sweep))
            .route("/_local/recording/usage", axum::routing::post(usage))
            .with_state(self.clone())
    }
}

async fn sweep(State(local): State<Arc<LocalRecording>>) -> axum::response::Response {
    match local.sweeper.run_once().await {
        Ok(report) => axum::Json(report).into_response(),
        Err(e) => (http::StatusCode::INTERNAL_SERVER_ERROR, e.message).into_response(),
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageRequest {
    account_id: String,
    used_bytes: u64,
    #[serde(default)]
    thinned: bool,
}

/// Sets the bundle's measured storage, then answers the account's
/// recording entitlement (with `storage.level`) as the app will see it.
async fn usage(
    State(local): State<Arc<LocalRecording>>,
    axum::Json(req): axum::Json<UsageRequest>,
) -> axum::response::Response {
    let service = &local.sweeper.service;
    if let Err(e) = service
        .set_usage(&req.account_id, req.used_bytes, req.thinned)
        .await
    {
        return (http::StatusCode::INTERNAL_SERVER_ERROR, e.message).into_response();
    }
    match service.view(&req.account_id).await {
        Ok(view) => axum::Json(view).into_response(),
        Err(e) => (http::StatusCode::INTERNAL_SERVER_ERROR, e.message).into_response(),
    }
}

/// Cameras that upload themselves (ADR 0034), locally: `FTPS_HOST`,
/// `FTPS_PORT` (21) and `FTPS_SERVER_TOKEN` (32 characters or more).
fn ftps_from_env() -> Option<camstead_recording::FtpsConfig> {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    camstead_wiring::ftps_config(
        &var("FTPS_HOST"),
        var("FTPS_PORT").parse().unwrap_or(21),
        &var("FTPS_SERVER_TOKEN"),
    )
}
