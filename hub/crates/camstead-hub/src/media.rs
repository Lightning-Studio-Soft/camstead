//! The camera's card and its sounds (2026-10-17; `contracts/hub-api.md` →
//! "The camera's card", "Sounds"). Owners and admins read and change them,
//! like the camera's other settings; **only the owner formats a card**,
//! which erases every recording on it. Nothing here plays a sound.

use axum::Json;
use axum::extract::{Path, State};
use camstead_core::api::AuditAction;
use camstead_core::card::{CameraCard, CardPatch, FormatRequest};
use camstead_core::sounds::{CameraSounds, SoundsPatch};
use tracing::warn;

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::error::ApiResult;
use crate::state::AppState;

fn audit(s: &AppState, auth: &Authed, id: &str, action: AuditAction, detail: Option<&str>) {
    let (cid, cname) = s.camera_subject(id);
    s.audit(Actor::Device(&auth.0), action, Some((&cid, &cname)), detail);
}

/// `GET /v1/cameras/{id}/card` (owner, admin).
pub async fn get_card(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraCard>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.camera_card(&id).await?))
}

/// `PUT /v1/cameras/{id}/card` (owner, admin): overwrite when full.
pub async fn put_card(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<CardPatch>,
) -> ApiResult<Json<CameraCard>> {
    auth.manages()?;
    auth.camera(&id)?;
    let card = s.cameras.set_camera_card(&id, &patch).await?;
    audit(&s, &auth, &id, AuditAction::CameraSettings, Some("card"));
    Ok(Json(card))
}

/// `POST /v1/cameras/{id}/card/format` (owner): the card the owner saw,
/// after the app's two confirmations. Every recording on it goes.
pub async fn format_card(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<FormatRequest>,
) -> ApiResult<Json<CameraCard>> {
    auth.owner()?;
    auth.camera(&id)?;
    warn!(camera = %id, device = %auth.0.name, "formatting the camera's card");
    let result = s.cameras.format_card(&id, &req).await;
    // Whatever the answer, the card's recordings may be gone: what the
    // hub had read of them is forgotten.
    s.local_recording.forget_card(&id);
    let card = result?;
    audit(&s, &auth, &id, AuditAction::CardFormatted, None);
    Ok(Json(card))
}

/// `GET /v1/cameras/{id}/sounds` (owner, admin).
pub async fn get_sounds(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraSounds>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.sounds(&id).await?))
}

/// `PUT /v1/cameras/{id}/sounds` (owner, admin). Never plays anything.
pub async fn put_sounds(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<SoundsPatch>,
) -> ApiResult<Json<CameraSounds>> {
    auth.manages()?;
    auth.camera(&id)?;
    let sounds = s.cameras.set_sounds(&id, &patch).await?;
    audit(&s, &auth, &id, AuditAction::CameraSettings, Some("sounds"));
    Ok(Json(sounds))
}
