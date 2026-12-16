//! §9 the hub's view of its owner's plan (`contracts/homes.md`, ADR 0118):
//! `GET /v1/homes/plan`, hub-signed, so the hub knows whether the cloud AI
//! features are on. Unlinked: `409 not_linked` (the hub treats it as free).

use camstead_domain::plans::HubPlan;
use camstead_platform::Response;
use camstead_platform::body::json;
use camstead_platform::error::ApiError;

use crate::C;

/// `GET /v1/homes/plan` (hub-signed) → `200 HubPlan`.
pub async fn read(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let (_, e) = st.owner_plan(&hub_id).await?;
    json(&HubPlan::of(&e))
}
