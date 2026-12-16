//! The HTTP routes (`contracts/recording.md`):
//!
//! - `GET /v1/recording`, `PUT`/`DELETE /v1/recording/cameras/{hubId}/{cameraId}`
//!   (signed in; the account must own the hub);
//! - `POST /v1/recording/hub` (hub-signed like the push relay).
//!
//! Without cloud recording set up, the account routes answer `503
//! recording_unavailable` ([`unavailable_router`]) and the hub route isn't
//! there (`404`, as on a self-hosted helper).

use std::sync::Arc;

use camstead_domain::recording::{
    ClipKeyRequest, ClipKeysRequest, CoveredRequest, FtpsAuthRequest, FtpsLogin, FtpsLoginRequest,
    HubRecordingRequest, PLAN_MAX_RETENTION_DAYS, RecordingCameraRequest, TIERS_CENTS,
    validate_streams,
};
use camstead_platform::Response;
use camstead_platform::auth;
use camstead_platform::body::json;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::{ct_eq, sha256_hex};
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::router::{Ctx, Router, no_content};
use camstead_relay::hub_auth;
use camstead_rendezvous::HubKeys;

use crate::plans::{StoredCamera, priced};
use crate::service::RecordingService;

pub const HUB_PATH: &str = "/v1/recording/hub";
/// Leave a camera out of the cloud bundle, or put it back (ADR 0118).
pub const COVERED_PATH: &str = "/v1/recording/covered/{hubId}/{cameraId}";
pub const FTPS_PATH: &str = "/v1/recording/ftps";
pub const FTPS_AUTH_PATH: &str = "/v1/recording/ftps/auth";
pub const CLIP_KEY_PATH: &str = "/v1/recording/clip-key";
pub const CLIP_KEYS_PATH: &str = "/v1/recording/clip-keys";
const MAX_CAMERAS: usize = 64;

pub struct RecordingState {
    pub service: Arc<RecordingService>,
    pub keys: Arc<KeySet>,
    pub hub_keys: Arc<dyn HubKeys>,
    pub rate: RateLimiter,
    /// The FTPS ingest for cameras that upload themselves (ADR 0034);
    /// `None`: not set up (both FTPS routes answer `404`).
    pub ftps: Option<FtpsConfig>,
}

/// SSM `/camstead/<env>/ftps`: where cameras upload, and the hash of the
/// ingest server's token.
#[derive(Clone)]
pub struct FtpsConfig {
    pub host: String,
    pub port: u16,
    pub server_token_hash: String,
}

impl std::fmt::Debug for FtpsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FtpsConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

pub fn router(state: Arc<RecordingState>) -> Router<RecordingState> {
    Router::new(state)
        .get("/v1/recording", get_plans)
        .put("/v1/recording/cameras/{hubId}/{cameraId}", put_camera)
        .delete("/v1/recording/cameras/{hubId}/{cameraId}", delete_camera)
        .put(COVERED_PATH, put_covered)
        .get(CLIP_KEY_PATH, get_clip_key)
        .put(CLIP_KEY_PATH, put_clip_key)
        .delete(CLIP_KEY_PATH, delete_clip_key)
        .get(CLIP_KEYS_PATH, get_clip_keys)
        .put(CLIP_KEYS_PATH, put_clip_keys)
        .post(HUB_PATH, hub)
        .post(FTPS_PATH, ftps_login)
        .post(FTPS_AUTH_PATH, ftps_auth)
        .limit(64 * 1024)
}

/// Every account route answers `503 recording_unavailable`.
pub fn unavailable_router() -> Router<()> {
    async fn unavailable(_: Ctx<()>) -> Result<Response, ApiError> {
        Err(ApiError::new(ErrorCode::RecordingUnavailable))
    }
    Router::new(Arc::new(()))
        .get("/v1/recording", unavailable)
        .put("/v1/recording/cameras/{hubId}/{cameraId}", unavailable)
        .delete("/v1/recording/cameras/{hubId}/{cameraId}", unavailable)
        .put(COVERED_PATH, unavailable)
        .get(CLIP_KEY_PATH, unavailable)
        .put(CLIP_KEY_PATH, unavailable)
        .delete(CLIP_KEY_PATH, unavailable)
        .get(CLIP_KEYS_PATH, unavailable)
        .put(CLIP_KEYS_PATH, unavailable)
}

type C = Ctx<RecordingState>;

fn account(ctx: &C) -> Result<String, ApiError> {
    let st = &ctx.state;
    Ok(auth::require(ctx.headers(), &st.keys, st.service.clock.as_ref())?.user_id)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The account (signed in), and the hub and camera of the path, if it owns
/// the hub.
async fn owned(ctx: &C) -> Result<(String, String, String), ApiError> {
    let account = account(ctx)?;
    let st = &ctx.state;
    st.rate
        .hit(
            "recording_put",
            &account,
            120,
            3600,
            st.service.clock.now_secs(),
        )
        .await?;
    let (hub, camera) = (ctx.param("hubId")?, ctx.param("cameraId")?);
    if !valid_id(hub) || !valid_id(camera) {
        return Err(ApiError::bad_request("Invalid hub or camera id"));
    }
    if !st.service.owns(&account, hub).await? {
        return Err(ApiError::new(ErrorCode::NotHubOwner));
    }
    Ok((account, hub.to_string(), camera.to_string()))
}

async fn get_plans(ctx: C) -> Result<Response, ApiError> {
    let account = account(&ctx)?;
    json(&ctx.state.service.entitlement(&account).await?)
}

async fn put_camera(ctx: C) -> Result<Response, ApiError> {
    let (account, hub, camera) = owned(&ctx).await?;
    let req: RecordingCameraRequest = ctx.json()?;
    validate_streams(&req.streams).map_err(ApiError::bad_request)?;
    // 180 days is only the bundles' sub stream (ADR 0118).
    if req
        .streams
        .iter()
        .any(|s| s.retention_days > PLAN_MAX_RETENTION_DAYS)
    {
        return Err(ApiError::bad_request(format!(
            "A camera's own plan keeps clips {PLAN_MAX_RETENTION_DAYS} days at most"
        )));
    }
    let name = req.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad_request(
            "Name the camera (64 characters at most)",
        ));
    }
    let top = TIERS_CENTS[TIERS_CENTS.len() - 1];
    let svc = &ctx.state.service;
    let (doc, (sub, cloud)) = svc
        .update_paid(&account, |doc, now| {
            if doc.camera(&hub, &camera).is_none() {
                if doc.cameras.len() >= MAX_CAMERAS {
                    return Err(ApiError::bad_request("Too many cameras"));
                }
                doc.cameras.push(StoredCamera::new(&hub, &camera, &name));
            }
            let c = doc
                .camera_mut(&hub, &camera)
                .ok_or_else(ApiError::not_found)?;
            let asked = priced(req.streams.clone(), &req.usage, c.hub_usage.as_ref());
            c.name = name.clone();
            if c.asked.as_ref() != Some(&asked) {
                c.asked = Some(asked);
                c.asked_at = Some(now);
            }
            if doc.asked_total() > top {
                return Err(ApiError::new(ErrorCode::PlanTooLarge));
            }
            Ok(())
        })
        .await?;
    tracing::info!(hub = %hub, camera = %camera, total = doc.asked_total(), "recording plan asked");
    json(&doc.entitlement_with(sub.as_ref(), cloud, ctx.state.service.clock.now()))
}

async fn put_covered(ctx: C) -> Result<Response, ApiError> {
    let (account, hub, camera) = owned(&ctx).await?;
    let req: CoveredRequest = ctx.json()?;
    let e = ctx
        .state
        .service
        .set_covered(&account, &hub, &camera, req.off)
        .await?;
    tracing::info!(hub = %hub, camera = %camera, off = req.off, "bundle camera set");
    json(&e)
}

async fn delete_camera(ctx: C) -> Result<Response, ApiError> {
    let account = account(&ctx)?;
    let st = &ctx.state;
    let now = st.service.clock.now_secs();
    st.rate
        .hit("recording_put", &account, 120, 3600, now)
        .await?;
    let (hub, camera) = (
        ctx.param("hubId")?.to_string(),
        ctx.param("cameraId")?.to_string(),
    );
    if !valid_id(&hub) || !valid_id(&camera) {
        return Err(ApiError::bad_request("Invalid hub or camera id"));
    }
    let mut old_ftps = None;
    let (doc, (sub, cloud)) = st
        .service
        .update_paid(&account, |doc, _| {
            let Some(c) = doc.camera_mut(&hub, &camera) else {
                return Ok(());
            };
            let never_recorded = c.active.is_none() && c.ended_at.is_none() && c.last.is_none();
            old_ftps = c.ftps.take().map(|r| r.user);
            c.asked = None;
            c.asked_at = None;
            if never_recorded {
                doc.cameras.retain(|c| !c.is(&hub, &camera));
            }
            Ok(())
        })
        .await?;
    if let Some(ftps_user) = old_ftps {
        st.service.store.set_ftps(&ftps_user, None, now).await?;
    }
    json(&doc.entitlement_with(sub.as_ref(), cloud, ctx.state.service.clock.now()))
}

async fn hub(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.service.clock.now_secs();
    st.rate
        .hit("recording_hub_ip", ctx.source_ip(), 600, 60, now)
        .await?;
    let hub_id = hub_auth::verify(
        st.hub_keys.as_ref(),
        ctx.headers(),
        ctx.req.body(),
        now,
        hub_auth::DEFAULT_WINDOW_SECS,
    )
    .await?;
    st.rate
        .hit("recording_hub", &hub_id, 120, 3600, now)
        .await?;
    let req: HubRecordingRequest = ctx.json()?;
    if req.cameras.len() > MAX_CAMERAS || req.cameras.iter().any(|c| !valid_id(&c.camera_id)) {
        return Err(ApiError::bad_request("Invalid cameras"));
    }
    let answer = st.service.hub(&hub_id, &req).await?;
    tracing::info!(
        hub = %hub_id,
        cameras = answer.cameras.len(),
        upload = answer.upload.is_some(),
        "recording hub"
    );
    let mut resp = json(&answer)?;
    resp.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("no-store"),
    );
    Ok(resp)
}

fn no_store(mut resp: Response) -> Response {
    resp.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("no-store"),
    );
    resp
}

/// `POST /v1/recording/ftps` (hub-signed): a new FTPS login for one of the
/// hub's cameras with a plan.
async fn ftps_login(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let Some(ftps) = st.ftps.as_ref() else {
        return Err(ApiError::not_found());
    };
    let now = st.service.clock.now_secs();
    st.rate
        .hit("recording_ftps_ip", ctx.source_ip(), 120, 60, now)
        .await?;
    let hub_id = hub_auth::verify(
        st.hub_keys.as_ref(),
        ctx.headers(),
        ctx.req.body(),
        now,
        hub_auth::DEFAULT_WINDOW_SECS,
    )
    .await?;
    st.rate
        .hit("recording_ftps", &hub_id, 60, 3600, now)
        .await?;
    let req: FtpsLoginRequest = ctx.json()?;
    if !valid_id(&req.camera_id) {
        return Err(ApiError::bad_request("Invalid camera"));
    }
    let (user, password) = st.service.ftps_login(&hub_id, &req.camera_id).await?;
    tracing::info!(hub = %hub_id, camera = %req.camera_id, user = %user, "recording ftps login");
    Ok(no_store(json(&FtpsLogin {
        host: ftps.host.clone(),
        port: ftps.port,
        user,
        password,
    })?))
}

/// `POST /v1/recording/ftps/auth` (the ingest server, `Bearer` its token):
/// the camera behind a login and where it uploads; `401` for anything else.
async fn ftps_auth(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let Some(ftps) = st.ftps.as_ref() else {
        return Err(ApiError::not_found());
    };
    let now = st.service.clock.now_secs();
    st.rate
        .hit("recording_ftps_auth_ip", ctx.source_ip(), 1200, 60, now)
        .await?;
    let token = ctx
        .headers()
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if token.is_empty() || !ct_eq(&sha256_hex(token), &ftps.server_token_hash) {
        return Err(ApiError::unauthorized());
    }
    let req: FtpsAuthRequest = ctx.json()?;
    if req.user.is_empty() || req.user.len() > 64 || req.password.len() > 128 {
        return Err(ApiError::unauthorized());
    }
    // Guessing passwords: a few tries per login a minute.
    st.rate
        .hit("recording_ftps_user", &req.user, 20, 60, now)
        .await?;
    let Some(auth) = st.service.ftps_auth(&req.user, &req.password).await? else {
        return Err(ApiError::unauthorized());
    };
    tracing::info!(
        hub = %auth.hub_id,
        camera = %auth.camera_id,
        upload = auth.upload.is_some(),
        "recording ftps auth"
    );
    Ok(no_store(json(&auth)?))
}

// ---- encrypted with your key (ADR 0035) ------------------------------------

async fn keys_rate(ctx: &C, account: &str) -> Result<(), ApiError> {
    let st = &ctx.state;
    st.rate
        .hit(
            "recording_clip_keys",
            account,
            60,
            3600,
            st.service.clock.now_secs(),
        )
        .await
}

async fn get_clip_key(ctx: C) -> Result<Response, ApiError> {
    let account = account(&ctx)?;
    match ctx.state.service.clip_key(&account).await? {
        Some(key) => json(&key),
        None => Err(ApiError::not_found()),
    }
}

async fn put_clip_key(ctx: C) -> Result<Response, ApiError> {
    let account = account(&ctx)?;
    keys_rate(&ctx, &account).await?;
    let req: ClipKeyRequest = ctx.json()?;
    let key = ctx
        .state
        .service
        .set_clip_key(&account, &req.public_key)
        .await?;
    tracing::info!(key = %key.key_id, "recording clip key set");
    json(&key)
}

async fn delete_clip_key(ctx: C) -> Result<Response, ApiError> {
    let account = account(&ctx)?;
    keys_rate(&ctx, &account).await?;
    ctx.state.service.clear_clip_key(&account).await?;
    no_content()
}

async fn get_clip_keys(ctx: C) -> Result<Response, ApiError> {
    let account = account(&ctx)?;
    match ctx.state.service.clip_keys(&account).await? {
        Some(keys) => Ok(no_store(json(&keys)?)),
        None => Err(ApiError::not_found()),
    }
}

/// The keyring sealed on the phone: base64url, at most 64 KiB in all.
async fn put_clip_keys(ctx: C) -> Result<Response, ApiError> {
    let account = account(&ctx)?;
    keys_rate(&ctx, &account).await?;
    let req: ClipKeysRequest = ctx.json()?;
    let b64 = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    if !b64(&req.sealed) || !b64(&req.code_key_id) || req.code_key_id.len() > 64 {
        return Err(ApiError::bad_request("Sealed keys are base64url"));
    }
    ctx.state
        .service
        .set_clip_keys(&account, &req.sealed, &req.code_key_id)
        .await?;
    no_content()
}
