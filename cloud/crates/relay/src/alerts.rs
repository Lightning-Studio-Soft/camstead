//! Camera alerts (`contracts/alerts.md`, ADR 0018). When no hub runs ("Phone
//! only"), a camera posts its own alerts here, and the cloud pushes them to
//! the phones, sealed as if from the hub inside the app (push v1), so the
//! phone shows them like any other alert. The cloud never holds a camera
//! password.
//!
//! - `POST /v1/alerts/channels`: the hub inside the app opens one per
//!   camera. The answer has the camera's address (a secret path) and a key
//!   to manage the channel.
//! - `PUT` / `DELETE /v1/alerts/channels/{id}` with `Authorization: Bearer
//!   <key>`: a new name or new phones; or stop.
//! - `POST /v1/alerts/in/{id}/{secret}`: the camera's webhook. Its body is
//!   read by `camstead_alerts::webhook`; its own test is answered, not sent.

use std::sync::Arc;

use camstead_alerts::push::{encrypt, plaintext};
use camstead_alerts::webhook::{self, CameraAlert};
use camstead_core::api::Event;
use camstead_domain::alerts::{
    AlertAnswer, AlertTarget, ChannelCreated, ChannelRequest, ChannelUpdate,
};
use camstead_domain::push::{PushMessage, PushPriority, PushProvider};
use camstead_platform::body::{json, json_status};
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use camstead_platform::ids::{ct_eq, new_ulid, random_token, sha256_hex};
use camstead_platform::rate_limit::RateLimiter;
use camstead_platform::router::no_content;
use camstead_platform::{Ctx, Response, Router};
use http::StatusCode;

use crate::alert_store::{AlertChannel, AlertChannels};
use crate::fcm::{FcmSender, SendOutcome};
use crate::push::fcm_message;

pub struct AlertLimits {
    /// New channels per address per hour.
    pub create_per_ip_hour: u32,
    /// Changes to one channel per hour.
    pub manage_per_hour: u32,
    /// Alerts from one camera (Reolink sends at most one per 20 s).
    pub in_per_hour: u32,
    pub in_per_day: u32,
    pub max_targets: usize,
}

impl Default for AlertLimits {
    fn default() -> Self {
        Self {
            create_per_ip_hour: 30,
            manage_per_hour: 60,
            in_per_hour: 180,
            in_per_day: 1000,
            max_targets: 5,
        }
    }
}

pub struct AlertsState {
    pub channels: Arc<dyn AlertChannels>,
    pub fcm: Arc<dyn FcmSender>,
    pub rate: RateLimiter,
    pub clock: Arc<dyn Clock>,
    pub limits: AlertLimits,
}

type C = Ctx<AlertsState>;

pub fn router(state: Arc<AlertsState>) -> Router<AlertsState> {
    Router::new(state)
        .post("/v1/alerts/channels", create)
        .limit(16 * 1024)
        .put("/v1/alerts/channels/{id}", update)
        .limit(16 * 1024)
        .delete("/v1/alerts/channels/{id}", remove)
        .post("/v1/alerts/in/{id}/{secret}", ingest)
        .limit(webhook::MAX_BODY)
}

/// How long an alert waits for a phone that's off.
const ALERT_TTL_SECS: u32 = 600;

/// How long a channel nobody uses is kept: 400 days. Used means the app was
/// opened (its hub tells the cloud about each camera once a day) or the
/// camera posted: an alert, or the test each time Away turns its alerts on.
/// Far past any absence, so alerts never stop for someone who only doesn't
/// open the app; an app that's gone from the phone leaves nothing for ever.
pub const KEEP_SECS: i64 = 400 * 86_400;

/// Used channels are dated again at most this often.
const KEEP_REFRESH_SECS: i64 = 86_400;

/// The channel, unless its time is up (then it's deleted). DynamoDB's ttl
/// does the same without being asked.
async fn find(st: &AlertsState, id: &str) -> Result<AlertChannel, ApiError> {
    let channel = st.channels.get(id).await?.ok_or_else(ApiError::not_found)?;
    if channel.expires_at > 0 && channel.expires_at <= st.clock.now_secs() {
        st.channels.delete(id).await?;
        tracing::info!(channel = %id, "alert channel expired unused");
        return Err(ApiError::not_found());
    }
    Ok(channel)
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn camera_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(ApiError::bad_request("Invalid cameraName"));
    }
    Ok(name.to_string())
}

fn targets(targets: Vec<AlertTarget>, limits: &AlertLimits) -> Result<Vec<AlertTarget>, ApiError> {
    if targets.is_empty() || targets.len() > limits.max_targets {
        return Err(ApiError::bad_request(format!(
            "Name 1 to {} phones",
            limits.max_targets
        )));
    }
    for t in &targets {
        let key_ok =
            camstead_platform::ed25519::decode_b64url(&t.public_key).is_some_and(|k| k.len() == 32);
        if t.provider != PushProvider::Fcm || t.token.is_empty() || t.token.len() > 4096 || !key_ok
        {
            return Err(ApiError::bad_request("Invalid target"));
        }
        camstead_core::notify::validate(&t.settings()).map_err(ApiError::bad_request)?;
    }
    Ok(targets)
}

async fn create(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.clock.now();
    st.rate
        .hit(
            "alerts_new_ip",
            ctx.source_ip(),
            st.limits.create_per_ip_hour,
            3600,
            now.timestamp(),
        )
        .await?;
    let req: ChannelRequest = ctx.json()?;
    if !valid_id(&req.hub_id) || !valid_id(&req.camera_id) {
        return Err(ApiError::bad_request("Invalid hubId or cameraId"));
    }
    let channel_id = new_ulid().to_ascii_lowercase();
    let (secret, key) = (random_token(32), random_token(32));
    let channel = AlertChannel {
        id: channel_id.clone(),
        token_hash: sha256_hex(&secret),
        key_hash: sha256_hex(&key),
        hub_id: req.hub_id,
        camera_id: req.camera_id,
        camera_name: camera_name(&req.camera_name)?,
        targets: targets(req.targets, &st.limits)?,
        created_at: now.to_rfc3339(),
        updated_at: now.to_rfc3339(),
        expires_at: now.timestamp() + KEEP_SECS,
    };
    st.channels.put(&channel).await?;
    tracing::info!(channel = %channel_id, "alert channel opened");
    json_status(
        StatusCode::CREATED,
        &ChannelCreated {
            path: format!("/v1/alerts/in/{channel_id}/{secret}"),
            id: channel_id,
            key,
        },
    )
}

/// The channel, when the request carries its key (otherwise it doesn't
/// exist, as far as the caller can tell).
async fn owned(ctx: &C) -> Result<AlertChannel, ApiError> {
    let st = &ctx.state;
    let id = ctx.param("id")?;
    let key = ctx.bearer().ok_or_else(ApiError::not_found)?;
    let channel = find(st, id).await?;
    if !ct_eq(&sha256_hex(key), &channel.key_hash) {
        return Err(ApiError::not_found());
    }
    st.rate
        .hit(
            "alerts_manage",
            id,
            st.limits.manage_per_hour,
            3600,
            st.clock.now_secs(),
        )
        .await?;
    Ok(channel)
}

async fn update(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let mut channel = owned(&ctx).await?;
    let req: ChannelUpdate = ctx.json()?;
    if let Some(name) = req.camera_name {
        channel.camera_name = camera_name(&name)?;
    }
    if let Some(t) = req.targets {
        channel.targets = targets(t, &st.limits)?;
    }
    let now = st.clock.now();
    channel.updated_at = now.to_rfc3339();
    channel.expires_at = now.timestamp() + KEEP_SECS;
    st.channels.put(&channel).await?;
    no_content()
}

async fn remove(ctx: C) -> Result<Response, ApiError> {
    let channel = owned(&ctx).await?;
    ctx.state.channels.delete(&channel.id).await?;
    tracing::info!(channel = %channel.id, "alert channel closed");
    no_content()
}

async fn ingest(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let id = ctx.param("id")?;
    let secret = ctx.param("secret")?;
    let mut channel = find(st, id).await?;
    if !ct_eq(&sha256_hex(secret), &channel.token_hash) {
        return Err(ApiError::not_found());
    }
    // The camera still posts here: the channel stays. Not for a camera with
    // no phone left (the app was removed); one with a new token tells us
    // before the time is up, and the camera's address still works then.
    let until = st.clock.now_secs() + KEEP_SECS;
    if !channel.targets.is_empty() && until - channel.expires_at >= KEEP_REFRESH_SECS {
        st.channels.keep(id, until).await?;
        channel.expires_at = until;
    }
    let kind = match webhook::parse(ctx.req.body()) {
        Ok(CameraAlert::Detected(kind)) => kind,
        // The camera checking its address when it's set up.
        Ok(CameraAlert::Test) => {
            return json(&AlertAnswer {
                test: true,
                sent: 0,
            });
        }
        Err(_) => return Err(ApiError::bad_request("Not a camera alert")),
    };
    let now = st.clock.now();
    st.rate
        .hit(
            "alerts_in_hour",
            id,
            st.limits.in_per_hour,
            3600,
            now.timestamp(),
        )
        .await?;
    st.rate
        .hit(
            "alerts_in_day",
            id,
            st.limits.in_per_day,
            86_400,
            now.timestamp(),
        )
        .await?;

    let event = Event {
        id: uuid::Uuid::now_v7().to_string(),
        camera_id: channel.camera_id.clone(),
        kind,
        started_at: now,
        ended_at: None,
        has_snapshot: false,
        has_clip: false,
        clip_id: None,
        // No hub looked at it (ADR 0113).
        ai: None,
    };
    // A camera's webhook carries no picture.
    let plain = plaintext(&channel.hub_id, &channel.camera_name, &event, None);
    let (mut sent, mut held, mut gone) = (0u32, 0u32, Vec::new());
    for target in &channel.targets {
        // What the phone asked not to hear about (kinds, quiet hours).
        if !camstead_core::notify::allows(&target.settings(), &channel.camera_id, kind, now) {
            held += 1;
            continue;
        }
        let Ok(ciphertext) = encrypt(&target.public_key, &channel.hub_id, plain.as_bytes()) else {
            continue;
        };
        let message = PushMessage {
            provider: target.provider,
            token: target.token.clone(),
            priority: PushPriority::High,
            collapse_key: Some(format!("camera-{}", channel.camera_id)),
            ttl_seconds: Some(ALERT_TTL_SECS),
            ciphertext,
        };
        match st.fcm.send(&fcm_message(&message, now.timestamp())).await {
            SendOutcome::Sent(_) => sent += 1,
            SendOutcome::InvalidToken => gone.push(target.token.clone()),
            SendOutcome::Failed(e) => {
                tracing::warn!(channel = %id, error = %e, "alert push failed")
            }
            SendOutcome::Disabled => {}
        }
    }
    if !gone.is_empty() {
        channel.targets.retain(|t| !gone.contains(&t.token));
        channel.updated_at = now.to_rfc3339();
        st.channels.put(&channel).await?;
    }
    tracing::info!(channel = %id, kind = kind.as_str(), sent, held, "camera alert");
    json(&AlertAnswer { test: false, sent })
}
