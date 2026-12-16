//! The camera's video codec (2026-10-18, ADR 0051; `contracts/hub-api.md`
//! → "Video codec"): what its encoders send, and a switch from H.265 to
//! H.264 for a camera whose `capabilities.codecSwitch` says it can.
//! Owners and admins read it; **only the owner switches**: the camera's
//! own recordings and other apps change with it.

use axum::Json;
use axum::extract::{Path, State};
use camstead_core::api::AuditAction;
use camstead_core::codec::{CameraCodec, CodecRequest};
use tracing::info;

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// `GET /v1/cameras/{id}/codec` (owner, admin).
pub async fn get_codec(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraCodec>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.video_codec(&id).await?))
}

/// `PUT /v1/cameras/{id}/codec` (owner): `{"codec":"h264"}`.
pub async fn put_codec(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<CodecRequest>,
) -> ApiResult<Json<CameraCodec>> {
    auth.owner()?;
    auth.camera(&id)?;
    req.check().map_err(ApiError::from)?;
    info!(camera = %id, codec = %req.codec, "switching the camera's codec");
    let codec = s.cameras.set_video_codec(&id, &req.codec).await?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some("codec"),
    );
    Ok(Json(codec))
}
