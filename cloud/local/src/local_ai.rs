//! Cloud AI on the local server (ADR 0116, `contracts/ai.md`):
//!
//! - Off unless `AI_ENABLED=true` (SSM `ai/enabled` in AWS; off by default
//!   everywhere, ADR 0116): `GET /v1/ai` then answers `available: false`.
//! - The Claude API: `ANTHROPIC_API_KEY_FILE` (a file holding a dev key;
//!   development checks only, never read into logs) calls the real API;
//!   otherwise, with `CAMSTEAD_DEV=1`, the fake API (`camstead_cloud_ai::fake`)
//!   on a local port; otherwise none (`ai_unavailable`).
//! - The `ai` entitlement: the account's plan (`/_local/entitlements`,
//!   `features.ai` once the plans lane adds it), or every account with
//!   `AI_FOR_ALL=1`.
//! - The summary job runs every `AI_SUMMARY_SECS` (3600), or now:
//!   `POST /_local/ai/summary` (its report).

use std::sync::Arc;

use axum::extract::State;
use axum::response::IntoResponse;
use camstead_aws::Shared;
use camstead_cloud_ai::{AiAccess, AiState, SummaryJob};
use camstead_plans::{EntitlementSource, HubOwners};

pub struct LocalAi {
    pub state: Arc<AiState>,
    job: SummaryJob,
}

async fn anthropic(dev: bool) -> Option<Arc<dyn camstead_cloud_ai::Anthropic>> {
    if !camstead_wiring::ai_enabled(std::env::var("AI_ENABLED").ok().as_deref()) {
        tracing::info!("AI_ENABLED not true; Cloud AI off");
        return None;
    }
    if let Ok(path) = std::env::var("ANTHROPIC_API_KEY_FILE")
        && !path.is_empty()
    {
        let key = std::fs::read_to_string(&path).ok()?;
        tracing::warn!("Cloud AI on the real Claude API (development checks only)");
        return camstead_wiring::anthropic_client(
            camstead_cloud_ai::anthropic::DEFAULT_BASE,
            key.trim(),
        );
    }
    if !dev {
        return None;
    }
    let key = "local-fake-key";
    match camstead_cloud_ai::fake::server::serve(key).await {
        Ok(base) => {
            tracing::info!(%base, "Cloud AI on the fake Claude API");
            camstead_wiring::anthropic_client(&base, key)
        }
        Err(e) => {
            tracing::error!(error = %e, "fake Claude API; Cloud AI off");
            None
        }
    }
}

impl LocalAi {
    pub async fn new(
        shared: &Shared,
        owners: Arc<dyn HubOwners>,
        entitlements: Arc<dyn EntitlementSource>,
        dev: bool,
    ) -> Arc<Self> {
        let mut access: Vec<Arc<dyn AiAccess>> =
            vec![Arc::new(camstead_cloud_ai::EntitlementAi(entitlements))];
        if std::env::var("AI_FOR_ALL").as_deref() == Ok("1") {
            access.push(Arc::new(camstead_cloud_ai::AllAi));
        }
        let state = Arc::new(camstead_wiring::ai_state(
            shared,
            camstead_wiring::ai_store(&shared.ddb, &shared.tables),
            owners,
            Arc::new(camstead_cloud_ai::AnyAi(access)),
            anthropic(dev).await,
        ));
        let local = Arc::new(Self {
            job: SummaryJob(state.service.clone()),
            state,
        });
        let every: u64 = std::env::var("AI_SUMMARY_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3600);
        if local.state.service.available() {
            let l = local.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(every.max(10)));
                tick.tick().await;
                loop {
                    tick.tick().await;
                    if let Err(e) = l.job.run().await {
                        tracing::warn!(error = %e.message, "ai summaries");
                    }
                }
            });
        }
        local
    }

    pub fn routes(self: &Arc<Self>) -> axum::Router {
        axum::Router::new()
            .route("/_local/ai/summary", axum::routing::post(summary))
            .with_state(self.clone())
    }
}

async fn summary(State(local): State<Arc<LocalAi>>) -> axum::response::Response {
    match local.job.run().await {
        Ok(r) => axum::Json(serde_json::json!({
            "collected": r.collected, "refused": r.refused, "failed": r.failed,
            "started": r.started, "batch": r.batch,
        }))
        .into_response(),
        Err(e) => (e.status(), e.message).into_response(),
    }
}
