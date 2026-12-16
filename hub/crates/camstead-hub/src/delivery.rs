//! Email alerts and FTP uploads over the API (`contracts/hub-api.md` →
//! "Email alerts and FTP uploads"):
//!
//! - `GET`/`PUT /v1/cameras/{id}/email`, `POST …/email/test`: the camera's
//!   own alert mails.
//! - `GET`/`PUT /v1/cameras/{id}/ftp`, `POST …/ftp/test`: the camera's own
//!   uploads to the owner's FTP server. While Camstead's cloud recording
//!   uses the camera's FTP (Phone only, ADR 0034) they read
//!   `cloudRecording: true` and can't be changed (`409 ftp_in_use`).
//! - `GET`/`PUT /v1/hub/email`, `POST …/test`: the hub's own mail
//!   (`crate::mail`).
//!
//! Owners and admins read a camera's; only the owner changes them or sends
//! a test (a test reaches someone's mailbox or server). The hub's own mail
//! is the owner's alone, like away access.

use axum::Json;
use axum::extract::{Path, State};
use camstead_core::api::AuditAction;
use camstead_core::delivery::{CameraEmail, CameraEmailPatch, CameraFtp, CameraFtpPatch, HubEmail, HubEmailRequest, TestOutcome};

use crate::api::{Authed, Body};
use crate::audit::{Actor, on_off};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

fn in_use() -> ApiError {
    ApiError::conflict(
        "ftp_in_use",
        "Camstead's cloud recording uses this camera's FTP; end its plan first",
    )
}

pub async fn get_camera_email(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraEmail>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.camera_email(&id).await?))
}

pub async fn put_camera_email(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<CameraEmailPatch>,
) -> ApiResult<Json<CameraEmail>> {
    auth.owner()?;
    auth.camera(&id)?;
    let email = s.cameras.set_camera_email(&id, &patch).await?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some("email"),
    );
    Ok(Json(email))
}

pub async fn test_camera_email(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<TestOutcome>> {
    auth.owner()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.test_camera_email(&id).await?))
}

pub async fn get_camera_ftp(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<CameraFtp>> {
    auth.manages()?;
    auth.camera(&id)?;
    let mut ftp = s.cameras.camera_ftp(&id).await?;
    ftp.cloud_recording = s.cloud_recording.uses_camera_ftp(&id);
    Ok(Json(ftp))
}

pub async fn put_camera_ftp(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<CameraFtpPatch>,
) -> ApiResult<Json<CameraFtp>> {
    auth.owner()?;
    auth.camera(&id)?;
    // The camera has one FTP destination: Camstead's while a plan uses it.
    if s.cloud_recording.uses_camera_ftp(&id) {
        return Err(in_use());
    }
    let ftp = s.cameras.set_camera_ftp(&id, &patch).await?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some("ftp"),
    );
    // A plan that waited for the owner's FTP to go off can start now.
    if !ftp.in_use() {
        s.cloud_recording.poke_self_uploads();
    }
    Ok(Json(ftp))
}

pub async fn test_camera_ftp(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<TestOutcome>> {
    auth.owner()?;
    auth.camera(&id)?;
    if s.cloud_recording.uses_camera_ftp(&id) {
        return Err(in_use());
    }
    Ok(Json(s.cameras.test_camera_ftp(&id).await?))
}

fn not_here() -> ApiError {
    ApiError::conflict(
        "unsupported",
        "the hub inside the app sends no mail: it runs only while the app does",
    )
}

pub async fn get_hub_email(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<HubEmail>> {
    auth.owner()?;
    Ok(Json(s.mail.get()))
}

pub async fn put_hub_email(State(s): State<AppState>, auth: Authed, Body(req): Body<HubEmailRequest>) -> ApiResult<Json<HubEmail>> {
    auth.owner()?;
    if !s.mail.available() {
        return Err(not_here());
    }
    let cameras: Vec<String> = s.cameras.list().into_iter().map(|c| c.id).collect();
    let on = req.enabled;
    let saved = s.mail.put(req, &cameras).map_err(ApiError::bad_request)?;
    s.audit(Actor::Device(&auth.0), AuditAction::EmailSaved, None, Some(on_off(on)));
    Ok(Json(saved))
}

pub async fn test_hub_email(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<TestOutcome>> {
    auth.owner()?;
    if !s.mail.available() {
        return Err(not_here());
    }
    Ok(Json(s.mail.test().await.map_err(ApiError::bad_request)?))
}
