//! Cloud AI's routes (`contracts/ai.md`):
//!
//! - hub-signed (like the push relay): `POST /v1/ai/hub`, `POST
//!   /v1/ai/events`;
//! - signed in: `GET /v1/ai`, `PUT /v1/ai/homes/{hubId}`, `GET
//!   /v1/ai/captions`, `GET /v1/ai/summary`, `POST /v1/ai/chat`.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_domain::ai::{AiHomeUpdate, ChatRequest, DescribeRequest};
use camstead_platform::Response;
use camstead_platform::auth;
use camstead_platform::body::json;
use camstead_platform::error::ApiError;
use camstead_platform::hooks::AccountHooks;
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::router::{Ctx, Router};
use camstead_relay::hub_auth;
use camstead_rendezvous::HubKeys;
use serde::Deserialize;

use crate::service::AiService;
use crate::store::AiStore;

pub struct AiState {
    pub service: Arc<AiService>,
    pub keys: Arc<KeySet>,
    pub hub_keys: Arc<dyn HubKeys>,
    pub rate: RateLimiter,
}

/// Room for three 200 KB frames in base64 and the event's fields.
const MAX_BODY: usize = 1024 * 1024;

pub fn router(state: Arc<AiState>) -> Router<AiState> {
    Router::new(state)
        .post("/v1/ai/hub", hub_state)
        .post("/v1/ai/events", describe)
        .get("/v1/ai", status)
        .put("/v1/ai/homes/{hubId}", set_home)
        .get("/v1/ai/captions", captions)
        .get("/v1/ai/summary", summary)
        .post("/v1/ai/chat", chat)
        .limit(MAX_BODY)
}

type C = Ctx<AiState>;

fn no_store(mut resp: Response) -> Response {
    resp.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("no-store"),
    );
    resp
}

async fn signed_hub(ctx: &C, per_hour: u32) -> Result<String, ApiError> {
    let st = &ctx.state;
    let now = st.service.clock.now_secs();
    st.rate
        .hit("ai_hub_ip", ctx.source_ip(), 1200, 60, now)
        .await?;
    let hub = hub_auth::verify(
        st.hub_keys.as_ref(),
        ctx.headers(),
        ctx.req.body(),
        now,
        hub_auth::DEFAULT_WINDOW_SECS,
    )
    .await?;
    st.rate.hit("ai_hub", &hub, per_hour, 3600, now).await?;
    Ok(hub)
}

async fn account(ctx: &C, scope: &str, per_minute: u32) -> Result<String, ApiError> {
    let st = &ctx.state;
    let user = auth::require(ctx.headers(), &st.keys, st.service.clock.as_ref())?.user_id;
    st.rate
        .hit(scope, &user, per_minute, 60, st.service.clock.now_secs())
        .await?;
    Ok(user)
}

async fn hub_state(ctx: C) -> Result<Response, ApiError> {
    let hub = signed_hub(&ctx, 600).await?;
    Ok(no_store(json(&ctx.state.service.hub_state(&hub).await?)?))
}

async fn describe(ctx: C) -> Result<Response, ApiError> {
    let hub = signed_hub(&ctx, 1500).await?;
    let req: DescribeRequest = ctx.json()?;
    let answer = ctx.state.service.describe(&hub, &req).await?;
    tracing::info!(hub = %hub, status = ?answer.status, frames = req.frames.len(), "ai event");
    Ok(no_store(json(&answer)?))
}

async fn status(ctx: C) -> Result<Response, ApiError> {
    let user = account(&ctx, "ai_read", 120).await?;
    Ok(no_store(json(&ctx.state.service.status(&user).await?)?))
}

async fn set_home(ctx: C) -> Result<Response, ApiError> {
    let user = account(&ctx, "ai_write", 30).await?;
    let hub = ctx.param("hubId")?.to_string();
    let update: AiHomeUpdate = ctx.json()?;
    json(&ctx.state.service.set_home(&user, &hub, &update).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaptionQuery {
    hub_id: String,
    #[serde(default)]
    since: Option<chrono::DateTime<chrono::Utc>>,
}

async fn captions(ctx: C) -> Result<Response, ApiError> {
    let user = account(&ctx, "ai_read", 120).await?;
    let q: CaptionQuery = ctx.query()?;
    let list = ctx
        .state
        .service
        .captions(&user, &q.hub_id, q.since.map(|t| t.timestamp_millis()))
        .await?;
    Ok(no_store(json(&list)?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryQuery {
    hub_id: String,
    #[serde(default)]
    day: Option<String>,
}

async fn summary(ctx: C) -> Result<Response, ApiError> {
    let user = account(&ctx, "ai_read", 120).await?;
    let q: SummaryQuery = ctx.query()?;
    let s = ctx
        .state
        .service
        .summary(&user, &q.hub_id, q.day.as_deref())
        .await?;
    Ok(no_store(json(&s)?))
}

async fn chat(ctx: C) -> Result<Response, ApiError> {
    let user = account(&ctx, "ai_chat", 10).await?;
    let req: ChatRequest = ctx.json()?;
    Ok(no_store(json(&ctx.state.service.ask(&user, &req).await?)?))
}

/// Account deletion removes what Cloud AI kept (`AccountHooks`).
pub struct AiHooks {
    pub store: Arc<dyn AiStore>,
}

#[async_trait]
impl AccountHooks for AiHooks {
    fn name(&self) -> &'static str {
        "ai"
    }

    async fn purge(&self, user_id: &str) -> Result<(), ApiError> {
        self.store.purge_account(user_id).await
    }
}
