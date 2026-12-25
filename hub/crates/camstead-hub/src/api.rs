//! Hub API v1 (`contracts/hub-api.md`).

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use camstead_core::api::*;
use camstead_media::{SourceKey, VideoCodec};
use camstead_store::DeviceRecord;
use serde::Deserialize;
use tracing::{info, warn};

use crate::access::{GUEST_ENDED, Grant};
use crate::audit::{Actor, on_off};
use crate::cameras::to_api_event;
use crate::error::{ApiError, ApiResult};
use crate::pairing;
use crate::state::{AppState, LiveSession};
use crate::{account, admin, backup, claims, delivery, groups, history, pair_requests, people};
use camstead_core::access::GuestState;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/v1/hub", get(get_hub).patch(patch_hub))
        .route("/v1/hub/cloud", get(get_cloud).put(put_cloud))
        .route(
            "/v1/hub/account",
            get(account::get_account).put(account::put_account).delete(account::delete_account),
        )
        .route("/v1/hub/backup", get(backup::get_backup).put(backup::put_backup))
        .route("/v1/hub/backup/now", post(backup::backup_now))
        .route("/v1/hub/restore", post(backup::restore))
        .route("/v1/hub/history", get(history::get_history))
        .route("/v1/me/account", get(account::get_my_account).put(account::put_my_account))
        .route("/v1/rejoin", post(account::rejoin))
        .route("/v1/join-requests/{id}/approve", post(claims::approve_join))
        .route("/v1/alerts/cloud", get(get_cloud_alerts).put(put_cloud_alerts))
        .route("/v1/ice", get(get_ice))
        .route("/v1/pair", post(people::pair))
        // Access requests (ADR 0107).
        .route("/v1/pair/requests", get(pair_requests::list))
        .route("/v1/pair/requests/{id}", get(pair_requests::get).delete(pair_requests::cancel))
        .route("/v1/pair/requests/{id}/approve", post(pair_requests::approve))
        .route("/v1/pair/requests/{id}/deny", post(pair_requests::deny))
        .route("/v1/pairing-codes", post(people::create_pairing_code))
        .route("/v1/invites", post(people::create_invite))
        .route("/v1/cameras", get(list_cameras).post(add_camera))
        .route("/v1/cameras/{id}", get(get_camera).patch(patch_camera).delete(delete_camera))
        .route("/v1/cameras/{id}/snapshot", get(camera_snapshot))
        .route("/v1/cameras/{id}/ptz", post(ptz))
        .route("/v1/cameras/{id}/siren", post(siren))
        .route("/v1/cameras/{id}/privacy", put(privacy))
        .route("/v1/cameras/{id}/light", get(get_light).put(put_light))
        .route("/v1/cameras/{id}/live", post(open_live))
        .route("/v1/cameras/{id}/recordings", get(list_recordings))
        .route("/v1/cameras/{id}/recordings/days", get(recording_days))
        .route("/v1/cameras/{id}/recordings/{recording}", get(recording_video))
        .route("/v1/cameras/{id}/cloud-clips", get(list_cloud_clips))
        .route("/v1/cameras/{id}/cloud-clips/days", get(cloud_clip_days))
        .route("/v1/cameras/{id}/cloud-clips/{clip}", get(cloud_clip_video))
        .route("/v1/cloud-recording", get(get_cloud_recording))
        .route("/v1/cloud-recording/refresh", post(refresh_cloud_recording))
        .route("/v1/cloud-recording/keys", put(put_cloud_recording_keys))
        // Recording to the hub and one timeline per camera and day (ADR 0036).
        .route(
            "/v1/cameras/{id}/local-recording",
            get(crate::local_recording::get_local_recording).put(crate::local_recording::put_local_recording),
        )
        .route("/v1/cameras/{id}/timeline", get(crate::local_recording::get_timeline))
        .route("/v1/cameras/{id}/segments", get(crate::local_recording::get_segments))
        .route("/v1/cameras/{id}/recording", get(manual_recording).post(start_manual_recording))
        .route("/v1/cameras/{id}/recording/{clip}", delete(stop_manual_recording))
        // Exports of continuous video and the card's week (2026-10-17).
        .route("/v1/cameras/{id}/exports", post(crate::export::create_export))
        .route(
            "/v1/exports/{id}",
            get(crate::export::get_export).delete(crate::export::delete_export),
        )
        .route("/v1/exports/{id}/video", get(crate::export::export_video))
        .route("/v1/cameras/{id}/sd-schedule", get(get_sd_schedule).put(put_sd_schedule))
        .route(
            "/v1/cameras/{id}/settings/{section}",
            get(camera_settings).patch(patch_camera_settings),
        )
        // Detection settings and privacy masks.
        .route("/v1/cameras/{id}/detection", get(get_detection).put(put_detection))
        // Sound alerts the hub hears itself (ADR 0117).
        .route(
            "/v1/cameras/{id}/sound-detection",
            get(get_sound_detection).put(put_sound_detection),
        )
        // Whether the hub's local AI looks at the camera (ADR 0113).
        .route("/v1/cameras/{id}/ai", get(get_camera_ai).put(put_camera_ai))
        .route("/v1/cameras/{id}/privacy-masks", get(get_privacy_masks).put(put_privacy_masks))
        .route("/v1/cameras/{id}/hub-zones", get(get_hub_zones).put(put_hub_zones))
        // Email alerts and FTP uploads (crate::delivery): the camera's own,
        // and the hub's own mail.
        .route(
            "/v1/cameras/{id}/email",
            get(delivery::get_camera_email).put(delivery::put_camera_email),
        )
        .route("/v1/cameras/{id}/email/test", post(delivery::test_camera_email))
        .route("/v1/cameras/{id}/ftp", get(delivery::get_camera_ftp).put(delivery::put_camera_ftp))
        .route("/v1/cameras/{id}/ftp/test", post(delivery::test_camera_ftp))
        .route("/v1/hub/email", get(delivery::get_hub_email).put(delivery::put_hub_email))
        // Camera time from the hub (ADR 0043).
        .route(
            "/v1/hub/time",
            get(crate::camera_time::get_hub_time).put(crate::camera_time::put_hub_time),
        )
        .route("/v1/hub/email/test", post(delivery::test_hub_email))
        // PTZ presets, guard, patrol, calibration; siren and light settings (2026-10-17).
        .route("/v1/cameras/{id}/ptz/presets", get(get_ptz_presets).post(save_ptz_preset))
        .route(
            "/v1/cameras/{id}/ptz/presets/{preset}",
            axum::routing::patch(rename_ptz_preset).delete(delete_ptz_preset),
        )
        .route("/v1/cameras/{id}/ptz/guard", get(get_ptz_guard).put(put_ptz_guard))
        .route("/v1/cameras/{id}/ptz/patrol", get(get_ptz_patrol).put(put_ptz_patrol))
        .route("/v1/cameras/{id}/ptz/calibrate", post(ptz_calibrate))
        .route("/v1/cameras/{id}/siren-settings", get(get_siren_settings).put(put_siren_settings))
        // The camera's video codec, H.265 to H.264 (2026-10-18, ADR 0051; crate::codec).
        .route("/v1/cameras/{id}/codec", get(crate::codec::get_codec).put(crate::codec::put_codec))
        // ---- media and storage (2026-10-17): the camera's card and sounds (crate::media).
        .route("/v1/cameras/{id}/card", get(crate::media::get_card).put(crate::media::put_card))
        .route("/v1/cameras/{id}/card/format", post(crate::media::format_card))
        .route(
            "/v1/cameras/{id}/sounds",
            get(crate::media::get_sounds).put(crate::media::put_sounds),
        )
        // Camera administration and advanced network (2026-10-17, ADR 0041;
        // crate::admin).
        .route("/v1/cameras/{id}/users", get(admin::get_users).post(admin::add_user))
        .route("/v1/cameras/{id}/users/{name}", delete(admin::delete_user))
        .route("/v1/cameras/{id}/users/{name}/password", put(admin::set_user_password))
        .route("/v1/cameras/{id}/secure", post(admin::secure))
        // The camera's password given again (2026-10-17, ADR 0044).
        .route("/v1/cameras/{id}/password", put(admin::set_login))
        // An RTSPS camera's new certificate, accepted (ADR 0055).
        .route("/v1/cameras/{id}/certificate", post(admin::accept_certificate))
        // Video through the maker's cloud, per camera (ADR 0061).
        .route("/v1/cameras/{id}/cloud-video", put(admin::set_cloud_video))
        .route("/v1/cameras/{id}/time", get(admin::get_time).put(admin::put_time))
        .route("/v1/cameras/{id}/time/sync", post(admin::sync_time))
        .route(
            "/v1/cameras/{id}/firmware",
            get(admin::get_firmware)
                .post(admin::upload_firmware)
                .layer(axum::extract::DefaultBodyLimit::max(
                    camstead_core::admin::FIRMWARE_MAX_BYTES + (1 << 20),
                )),
        )
        .route("/v1/cameras/{id}/firmware/check", post(admin::check_firmware))
        .route("/v1/cameras/{id}/restart", post(admin::restart))
        .route("/v1/cameras/{id}/factory-reset", post(admin::factory_reset))
        .route("/v1/cameras/{id}/network", get(admin::get_network).put(admin::put_network))
        .route("/v1/cameras/{id}/locate", post(admin::locate))
        // The camera's Wi-Fi (2026-10-18, ADR 0045).
        .route("/v1/cameras/{id}/wifi", get(crate::wifi::get_wifi).put(crate::wifi::put_wifi))
        .route("/v1/cameras/{id}/wifi/networks", get(crate::wifi::get_networks))
        .route("/v1/cameras/{id}/light-settings", get(get_light_settings).put(put_light_settings))
        // Time lapse (crate::timelapse, ADR 0039).
        .route("/v1/cameras/{id}/timelapse", get(crate::timelapse::get).put(crate::timelapse::put))
        .route("/v1/cameras/{id}/timelapse/start", post(crate::timelapse::start))
        .route("/v1/cameras/{id}/timelapse/stop", post(crate::timelapse::stop))
        // The camera's own rules (2026-10-17, ADR 0042).
        .route("/v1/cameras/{id}/camera-rules", get(get_camera_rules))
        .route("/v1/cameras/{id}/camera-rules/{rule}", put(put_camera_rule))
        // Automations (crate::automations, ADR 0038).
        .route("/v1/automations", get(crate::automations::list).post(crate::automations::create))
        .route(
            "/v1/automations/{id}",
            get(crate::automations::get)
                .put(crate::automations::put)
                .patch(crate::automations::patch)
                .delete(crate::automations::delete),
        )
        .route("/v1/automations/{id}/test", post(crate::automations::test))
        .route("/v1/live/{session}", delete(close_live))
        .route("/v1/live/{session}/talk", post(start_talk).put(renew_talk).delete(stop_talk))
        .route("/v1/discovery", get(discovery))
        .route("/v1/catalog", get(brand_catalog))
        .route("/v1/events", get(list_events))
        .route("/v1/events/search", get(search_events))
        .route("/v1/events/counts", get(event_counts))
        .route("/v1/ai", get(get_ai).put(put_ai))
        .route("/v1/ai/cloud", get(get_cloud_ai).put(put_cloud_ai))
        .route("/v1/events/{id}", get(get_event).delete(delete_event))
        .route("/v1/events/{id}/snapshot", get(event_snapshot))
        .route("/v1/events/{id}/clip", get(event_clip))
        .route("/v1/clips", get(list_clips))
        .route("/v1/clips/{id}", get(clip_video).patch(patch_clip).delete(delete_clip))
        .route("/v1/clips/{id}/meta", get(clip_meta))
        .route("/v1/clips/{id}/thumbnail", get(clip_thumbnail))
        .route("/v1/clips/{id}/trim", post(trim_clip))
        .route("/v1/storage", get(storage))
        .route("/v1/storage/target", get(get_storage_target).put(put_storage_target))
        .route("/v1/mode", get(get_mode).put(put_mode))
        .route("/v1/mode/automation", get(get_automation).put(put_automation))
        .route("/v1/audit", get(list_audit))
        .route("/v1/devices", get(people::list_devices))
        .route("/v1/devices/current", get(people::current_device))
        .route("/v1/devices/current/push", put(put_push))
        .route("/v1/devices/current/push/test", post(post_push_test))
        .route("/v1/devices/current/notifications", get(get_notifications).put(put_notifications))
        .route("/v1/devices/current/notifications/snooze", post(post_snooze))
        .route("/v1/devices/current/presence", put(put_presence).delete(delete_presence))
        .route("/v1/devices/{id}", delete(people::delete_device).patch(people::patch_device))
        .route("/v1/groups", get(groups::list).post(groups::create))
        // Static segments win over `{id}` in axum's router.
        .route("/v1/groups/order", put(groups::reorder))
        .route("/v1/groups/{id}", put(groups::update).delete(groups::remove))
        .route("/v1/ws", get(ws))
        .with_state(state)
}

// ---------------------------------------------------------------- auth

async fn manual_recording(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<ManualRecording>> {
    auth.controls_camera(&id)?;
    s.cameras.get(&id)?;
    let mut status = s
        .recorder
        .manual_status(&id, &auth.0.id, auth.0.role.manages())
        .map_err(clip_error)?;
    if auth.history(&id).is_err() {
        status.clip = None;
    }
    Ok(Json(status))
}

async fn start_manual_recording(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(request): Body<ManualRecordRequest>,
) -> ApiResult<Json<ManualRecording>> {
    auth.controls_camera(&id)?;
    // From live view, into History (ADR 0042), on this camera (ADR 0046).
    auth.live(&id)?;
    auth.history(&id)?;
    let camera = s.cameras.get(&id)?;
    s.cameras.ensure_not_private(&id)?;
    // A cloud camera records only with the owner's yes (ADR 0061).
    s.cameras.ensure_cloud_video(&id)?;
    if camera.status != CameraStatus::Online {
        return Err(ApiError::conflict("camera_offline", "camera is not online"));
    }
    let stream = camera
        .streams
        .iter()
        .find(|stream| stream.id == request.stream)
        .ok_or_else(|| ApiError::conflict("unsupported", "stream unavailable"))?;
    let source = s
        .engine
        .source(&SourceKey::new(&id, request.stream))
        .ok_or_else(|| ApiError::conflict("unsupported", "recording unavailable"))?;
    let recording = s
        .recorder
        .start_manual(&id, &auth.0.id, source, (stream.width as u16, stream.height as u16))
        .map_err(clip_error)?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(Actor::Device(&auth.0), AuditAction::RecordingStarted, Some((&cid, &cname)), None);
    if let Some(clip) = &recording.clip {
        let clip_id = clip.id.clone();
        tokio::spawn(async move {
            if let Ok(bytes) = s.cameras.snapshot(&id, StreamId::Sub).await
                && s.store.clip(&clip_id).ok().flatten().is_some()
            {
                let _ = tokio::fs::write(s.recorder.thumb_path(&clip_id), bytes).await;
            }
        });
    }
    Ok(Json(recording))
}

async fn stop_manual_recording(
    State(s): State<AppState>,
    auth: Authed,
    Path((id, clip)): Path<(String, String)>,
) -> ApiResult<Json<ManualRecording>> {
    auth.controls_camera(&id)?;
    s.cameras.get(&id)?;
    let stopped = s
        .recorder
        .stop_manual(&id, &clip, &auth.0.id, auth.0.role.manages())
        .await
        .map_err(clip_error)?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(Actor::Device(&auth.0), AuditAction::RecordingStopped, Some((&cid, &cname)), None);
    Ok(Json(stopped))
}

async fn camera_settings(
    State(s): State<AppState>,
    auth: Authed,
    Path((id, section)): Path<(String, String)>,
) -> ApiResult<Json<camstead_core::settings::CameraSettings>> {
    auth.manages()?;
    Ok(Json(s.cameras.settings(&id, &section).await?))
}

async fn patch_camera_settings(
    State(s): State<AppState>,
    auth: Authed,
    Path((id, section)): Path<(String, String)>,
    Body(patch): Body<camstead_core::settings::SettingPatch>,
) -> ApiResult<Json<camstead_core::settings::CameraSettings>> {
    auth.manages()?;
    let settings = s.cameras.set_setting(&id, &section, &patch).await?;
    // ---- media and storage (2026-10-17): a new picture is measured again.
    if camstead_core::settings::changes_encoder(&patch.field) {
        s.cloud_recording.encoder_changed(&id);
    }
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some(&section),
    );
    Ok(Json(settings))
}

// ------------------------------------------- detection settings, privacy masks
//
// Owners and admins read them; only the owner changes them (a mask hides
// part of the home from everyone, a zone decides what alerts anyone gets).

async fn get_detection(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::detection::DetectionSettings>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.detection(&id).await?))
}

async fn put_detection(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::detection::DetectionPatch>,
) -> ApiResult<Json<camstead_core::detection::DetectionSettings>> {
    auth.owner()?;
    auth.camera(&id)?;
    let settings = s.cameras.set_detection(&id, &patch).await?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some("detection"),
    );
    Ok(Json(settings))
}

async fn get_sound_detection(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::sound_detection::SoundDetection>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.sound_detection(&id)?))
}

/// Owner and admins (ADR 0117 point 6): it's the hub's setting, not the
/// camera's.
async fn put_sound_detection(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::sound_detection::SoundDetectionPatch>,
) -> ApiResult<Json<camstead_core::sound_detection::SoundDetection>> {
    auth.manages()?;
    auth.camera(&id)?;
    let before = s.cameras.sound_detection(&id)?;
    let settings = s.cameras.set_sound_detection(&id, &patch).await?;
    let (cid, cname) = s.camera_subject(&id);
    // Each kind switched is a line of its own; the sensitivity is a setting.
    let switched = [("loud", before.loud, settings.loud), ("cry", before.cry, settings.cry)];
    for (kind, _, now) in switched.into_iter().filter(|(_, was, now)| was != now) {
        let detail = format!("{kind} {}", crate::audit::on_off(now));
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::SoundSwitched,
            Some((&cid, &cname)),
            Some(&detail),
        );
    }
    if before.sensitivity != settings.sensitivity {
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::CameraSettings,
            Some((&cid, &cname)),
            Some("sound detection"),
        );
    }
    Ok(Json(settings))
}

/// Whether the hub's local AI looks at this camera (owners, admins).
async fn get_camera_ai(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::local_ai::CameraAi>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.camera_ai(&id)?))
}

/// Owner and admins, like the camera's sound alerts (ADR 0117 point 6):
/// it's the hub's setting for this camera. What Cloud AI describes is the
/// owner's alone (ADR 0123). A switch is audited.
async fn put_camera_ai(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(body): Body<camstead_core::local_ai::CameraAi>,
) -> ApiResult<Json<camstead_core::local_ai::CameraAi>> {
    auth.manages()?;
    auth.camera(&id)?;
    let now = s.cameras.camera_ai(&id)?.describe;
    let describe = body.describe.filter(|d| Some(*d) != now);
    if let Some(describe) = describe {
        auth.owner()?;
        s.store.set_camera_ai_describe(&id, describe)?;
        let (cid, cname) = s.camera_subject(&id);
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::CameraSettings,
            Some((&cid, &cname)),
            Some("cloud AI"),
        );
    }
    if s.cameras.set_camera_ai(&id, body.on)? {
        let (cid, cname) = s.camera_subject(&id);
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::AiSwitched,
            Some((&cid, &cname)),
            Some(crate::audit::on_off(body.on)),
        );
    }
    Ok(Json(s.cameras.camera_ai(&id)?))
}

async fn get_privacy_masks(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::detection::PrivacyMasks>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.privacy_masks(&id).await?))
}

async fn put_privacy_masks(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::detection::PrivacyMasksPatch>,
) -> ApiResult<Json<camstead_core::detection::PrivacyMasks>> {
    auth.owner()?;
    auth.camera(&id)?;
    let masks = s.cameras.set_privacy_masks(&id, &patch).await?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some("privacyMasks"),
    );
    Ok(Json(masks))
}

// The hub's own zones (ADR 0112): the same rule, on any camera.

async fn get_hub_zones(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::hub_zones::HubZones>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.hub_zones(&id)?))
}

async fn put_hub_zones(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::hub_zones::HubZonesPatch>,
) -> ApiResult<Json<camstead_core::hub_zones::HubZones>> {
    auth.owner()?;
    auth.camera(&id)?;
    let zones = s.cameras.set_hub_zones(&id, &patch)?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some("hubZones"),
    );
    Ok(Json(zones))
}

// ------------- PTZ presets, guard, patrol, calibration; siren and light
// settings (2026-10-17)
//
// Owners and admins change them, like the camera's other settings: they
// shape the camera for everyone, but what alerts anyone gets and what's
// hidden from the picture (detection, masks) stay the owner's. Anyone who
// can turn the camera (members too) reads the presets, to go to one; going
// there is `POST …/ptz`.

fn audit_settings(s: &AppState, auth: &Authed, id: &str, detail: &str) {
    let (cid, cname) = s.camera_subject(id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some(detail),
    );
}

async fn get_ptz_presets(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::ptz::PtzPresets>> {
    auth.controls_camera(&id)?;
    auth.live(&id)?;
    Ok(Json(s.cameras.ptz_presets(&id).await?))
}

async fn save_ptz_preset(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<camstead_core::ptz::PresetRequest>,
) -> ApiResult<(StatusCode, Json<camstead_core::ptz::PtzPreset>)> {
    auth.manages()?;
    auth.camera(&id)?;
    let preset = s.cameras.save_ptz_preset(&id, &req.name).await?;
    audit_settings(&s, &auth, &id, "ptzPresets");
    Ok((StatusCode::CREATED, Json(preset)))
}

async fn rename_ptz_preset(
    State(s): State<AppState>,
    auth: Authed,
    Path((id, preset)): Path<(String, u32)>,
    Body(req): Body<camstead_core::ptz::PresetRequest>,
) -> ApiResult<Json<camstead_core::ptz::PtzPreset>> {
    auth.manages()?;
    auth.camera(&id)?;
    let preset = s.cameras.rename_ptz_preset(&id, preset, &req.name).await?;
    audit_settings(&s, &auth, &id, "ptzPresets");
    Ok(Json(preset))
}

async fn delete_ptz_preset(State(s): State<AppState>, auth: Authed, Path((id, preset)): Path<(String, u32)>) -> ApiResult<StatusCode> {
    auth.manages()?;
    auth.camera(&id)?;
    s.cameras.delete_ptz_preset(&id, preset).await?;
    audit_settings(&s, &auth, &id, "ptzPresets");
    Ok(StatusCode::NO_CONTENT)
}

async fn get_ptz_guard(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<camstead_core::ptz::PtzGuard>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.ptz_guard(&id).await?))
}

async fn put_ptz_guard(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::ptz::GuardPatch>,
) -> ApiResult<Json<camstead_core::ptz::PtzGuard>> {
    auth.manages()?;
    auth.camera(&id)?;
    let guard = s.cameras.set_ptz_guard(&id, &patch).await?;
    audit_settings(&s, &auth, &id, "ptzGuard");
    Ok(Json(guard))
}

async fn get_ptz_patrol(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<camstead_core::ptz::PtzPatrol>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.ptz_patrol(&id).await?))
}

async fn put_ptz_patrol(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::ptz::PatrolPatch>,
) -> ApiResult<Json<camstead_core::ptz::PtzPatrol>> {
    auth.manages()?;
    auth.camera(&id)?;
    let patrol = s.cameras.set_ptz_patrol(&id, &patch).await?;
    audit_settings(&s, &auth, &id, "ptzPatrol");
    Ok(Json(patrol))
}

async fn ptz_calibrate(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    auth.manages()?;
    auth.camera(&id)?;
    info!(device = %auth.0.name, camera = %id, "ptz calibration");
    s.cameras.ptz_calibrate(&id).await?;
    audit_settings(&s, &auth, &id, "ptzCalibrate");
    Ok(StatusCode::NO_CONTENT)
}

async fn get_siren_settings(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::siren::SirenSettings>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.siren_settings(&id).await?))
}

async fn put_siren_settings(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::siren::SirenPatch>,
) -> ApiResult<Json<camstead_core::siren::SirenSettings>> {
    auth.manages()?;
    auth.camera(&id)?;
    let settings = s.cameras.set_siren_settings(&id, &patch).await?;
    audit_settings(&s, &auth, &id, "sirenSettings");
    Ok(Json(settings))
}

// ---- the card's recording schedule (2026-10-17) --------------------------------

async fn get_sd_schedule(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::recordings::SdSchedule>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.sd_schedule(&id).await?))
}

async fn put_sd_schedule(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::recordings::SdSchedulePatch>,
) -> ApiResult<Json<camstead_core::recordings::SdSchedule>> {
    auth.manages()?;
    auth.camera(&id)?;
    let schedule = s.cameras.set_sd_schedule(&id, &patch).await?;
    audit_settings(&s, &auth, &id, "sdSchedule");
    Ok(Json(schedule))
}

// ---- the camera's own rules (2026-10-17, ADR 0042)

/// `GET /v1/cameras/{id}/camera-rules` (owners and admins).
async fn get_camera_rules(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::camera_rules::CameraRules>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.camera_rules(&id).await?))
}

/// `PUT /v1/cameras/{id}/camera-rules/{rule}` (owner).
async fn put_camera_rule(
    State(s): State<AppState>,
    auth: Authed,
    Path((id, rule)): Path<(String, u32)>,
    Body(patch): Body<camstead_core::camera_rules::CameraRulePatch>,
) -> ApiResult<Json<camstead_core::camera_rules::CameraRules>> {
    auth.owner()?;
    auth.camera(&id)?;
    let rules = s.cameras.set_camera_rule(&id, rule, patch.enabled).await?;
    audit_settings(&s, &auth, &id, "cameraRules");
    info!(camera = id, rule, enabled = patch.enabled, by = %auth.0.name, "camera rule switched");
    Ok(Json(rules))
}

async fn get_light_settings(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<camstead_core::light::LightSettings>> {
    auth.manages()?;
    auth.camera(&id)?;
    Ok(Json(s.cameras.light_settings(&id).await?))
}

async fn put_light_settings(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<camstead_core::light::LightSettingsPatch>,
) -> ApiResult<Json<camstead_core::light::LightSettings>> {
    auth.manages()?;
    auth.camera(&id)?;
    let settings = s.cameras.set_light_settings(&id, &patch).await?;
    audit_settings(&s, &auth, &id, "lightSettings");
    Ok(Json(settings))
}

/// The paired device making the request, and what it may do right now
/// (`crate::access`). Every handler starts with one of these checks.
pub struct Authed(pub DeviceRecord, pub Grant);

impl Authed {
    fn allow(yes: bool) -> ApiResult<()> {
        if yes { Ok(()) } else { Err(ApiError::forbidden()) }
    }

    /// Hub name, away access, handing over ownership.
    pub fn owner(&self) -> ApiResult<()> {
        Self::allow(self.0.role == Role::Owner)
    }

    /// Owners and admins: cameras, groups, storage, automation, people.
    pub fn manages(&self) -> ApiResult<()> {
        Self::allow(self.0.role.manages())
    }

    /// Owners, admins and members: Home/Away and presence.
    pub fn controls(&self) -> ApiResult<()> {
        Self::allow(self.0.role.controls())
    }

    /// Guests outside their hours get `403 outside_hours`.
    pub fn active(&self) -> ApiResult<()> {
        match self.1.state() {
            GuestState::Active => Ok(()),
            GuestState::OutsideHours { from } => Err(ApiError::outside_hours(from)),
            GuestState::Ended => Err(ApiError::unauthorized()),
        }
    }

    /// A camera route: `404` when the camera is outside the scope (so its
    /// existence doesn't leak), `403 outside_hours` for a guest out of hours.
    pub fn camera(&self, id: &str) -> ApiResult<()> {
        self.active()?;
        if self.1.covers(id) {
            Ok(())
        } else {
            Err(ApiError::not_found("camera"))
        }
    }

    /// A camera control (PTZ, siren, light, privacy, talk, recording,
    /// clip edits): a member's scope, `403` for viewers and guests.
    pub fn controls_camera(&self, id: &str) -> ApiResult<()> {
        self.camera(id)?;
        self.controls()
    }

    /// The cameras whose events and clips this device lists (None: all).
    /// `403 history_off` when it may look back at none of the cameras in
    /// its scope (ADR 0042), or `camera` names one it may not look back at
    /// (ADR 0046).
    fn listed(&self, s: &AppState, camera: Option<&str>) -> ApiResult<Option<Vec<String>>> {
        self.active()?;
        if let Some(c) = camera
            && self.1.covers(c)
            && !self.1.looks_back(c)
        {
            return Err(ApiError::history_off());
        }
        if self.1.history_everywhere() {
            return Ok(self.1.camera_ids());
        }
        let in_scope = match self.1.camera_ids() {
            Some(ids) => ids,
            None => s.store.cameras()?.into_iter().map(|c| c.id).collect(),
        };
        let only: Vec<String> = in_scope.iter().filter(|c| self.1.looks_back(c)).cloned().collect();
        // A scope left with no camera lists nothing, as before.
        if only.is_empty() && (!in_scope.is_empty() || !self.1.permissions().history) {
            return Err(ApiError::history_off());
        }
        Ok(Some(only))
    }

    // ---- share device v2 (2026-10-17, ADR 0042)

    /// Live view, the picture now, pan and tilt, talk: `403 live_off` when
    /// this device's live view is off on that camera (after the camera
    /// checks; ADR 0046).
    pub fn live(&self, id: &str) -> ApiResult<()> {
        self.camera(id)?;
        if self.1.watches(id) { Ok(()) } else { Err(ApiError::live_off()) }
    }

    /// Events, clips, the card, the timeline, cloud clips, exports:
    /// `403 history_off` when this device may not look back at that camera.
    pub fn history(&self, id: &str) -> ApiResult<()> {
        self.camera(id)?;
        if self.1.looks_back(id) {
            Ok(())
        } else {
            Err(ApiError::history_off())
        }
    }
}

pub(crate) fn bearer(headers: &HeaderMap) -> Option<String> {
    if let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(t) = v.strip_prefix("Bearer ")
    {
        return Some(t.trim().to_string());
    }
    // WebSocket clients that can't set headers use a subprotocol.
    headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.split(',')
                .map(str::trim)
                .find_map(|p| p.strip_prefix("camstead.bearer."))
                .map(str::to_string)
        })
}

impl FromRequestParts<AppState> for Authed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        // Requests through a remote session are already authenticated (signed offer).
        let dev = if let Some(crate::remote::TunnelDevice(id)) = parts.extensions.get::<crate::remote::TunnelDevice>() {
            state.store.device(id)?.ok_or_else(ApiError::unauthorized)?
        } else {
            let token = bearer(&parts.headers).ok_or_else(ApiError::unauthorized)?;
            state
                .store
                .device_by_token_hash(&pairing::hash_secret(&token))?
                .ok_or_else(ApiError::unauthorized)?
        };
        let grant = state.grant(&dev)?;
        // A guest past their end date is removed now if the minute check
        // hasn't done it yet.
        if grant.state() == GuestState::Ended {
            state.remove_device(&dev.id, Actor::Hub(GUEST_ENDED)).await?;
            return Err(ApiError::unauthorized());
        }
        let now = state.clock.now();
        if dev.last_seen_at.is_none_or(|t| (now - t).num_seconds() > 60) {
            let _ = state.store.touch_device(&dev.id, &now);
        }
        Ok(Authed(dev, grant))
    }
}

/// The remote session a request came through (`remote::TunnelSession`);
/// None over HTTPS.
pub struct Via(pub Option<String>);

impl FromRequestParts<AppState> for Via {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &AppState) -> Result<Self, Self::Rejection> {
        Ok(Via(parts.extensions.get::<crate::remote::TunnelSession>().map(|t| t.0.clone())))
    }
}

impl Via {
    /// Live video and video downloads: `409 relay_limit` through a relayed
    /// remote session when the home is over its allowance.
    async fn video(&self, s: &AppState, auth: &Authed) -> ApiResult<()> {
        s.video_allowed(self.0.as_deref(), &auth.0.id).await
    }
}

/// JSON body that turns parse errors into our error format.
pub struct Body<T>(pub T);

impl<S, T> axum::extract::FromRequest<S> for Body<T>
where
    T: serde::de::DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(v)) => Ok(Body(v)),
            Err(e) => Err(ApiError::bad_request(e.body_text())),
        }
    }
}

// ---------------------------------------------------------------- hub + pairing

async fn get_hub(State(s): State<AppState>) -> Json<Hub> {
    Json(s.hub())
}

/// How the hub is reached away from home (owner; ADR 0014).
async fn get_cloud(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<CloudSettings>> {
    auth.owner()?;
    Ok(Json(s.cloud.settings()))
}

/// The owner's choice: Camstead cloud, their own helper, or home only. Takes
/// effect at once; `409 locked` when set on the hub itself.
async fn put_cloud(State(s): State<AppState>, auth: Authed, Body(req): Body<CloudRequest>) -> ApiResult<Json<CloudSettings>> {
    auth.owner()?;
    let settings = s.cloud.set(&req).map_err(|e| match e {
        crate::cloud::CloudError::Locked => ApiError::conflict("locked", e.to_string()),
        crate::cloud::CloudError::BadUrl => ApiError::bad_request(e.to_string()),
    })?;
    info!(device = %auth.0.name, mode = req.mode.as_str(), "away access changed");
    s.audit(Actor::Device(&auth.0), AuditAction::CloudChanged, None, Some(req.mode.as_str()));
    Ok(Json(settings))
}

/// Alerts through Camstead cloud (owners and admins; the hub inside the app,
/// ADR 0018): on or off, and each camera's state.
async fn get_cloud_alerts(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<CloudAlerts>> {
    auth.manages()?;
    Ok(Json(s.cloud_alerts.status()))
}

/// The owner switches them on or off; answers once every camera is set up
/// (or failed, and is tried again later).
async fn put_cloud_alerts(State(s): State<AppState>, auth: Authed, Body(req): Body<CloudAlertsRequest>) -> ApiResult<Json<CloudAlerts>> {
    auth.owner()?;
    let status = s.cloud_alerts.set_enabled(req.enabled).await;
    info!(device = %auth.0.name, enabled = req.enabled, "alerts through the cloud changed");
    Ok(Json(status))
}

/// ICE servers for live video away from home: STUN, TURN credentials for
/// this device from the owner's TURN server or Camstead's relay, and the
/// home's relay allowance (`AppState::ice`).
async fn get_ice(State(s): State<AppState>, auth: Authed) -> Json<IceConfig> {
    Json(s.ice(&auth.0.id).await)
}

async fn patch_hub(State(s): State<AppState>, auth: Authed, Body(patch): Body<HubPatch>) -> ApiResult<Json<Hub>> {
    auth.owner()?;
    if let Some(name) = patch.name {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 48 {
            return Err(ApiError::bad_request("name must be 1-48 characters"));
        }
        s.store.set_meta("hub_name", name)?;
        s.audit(Actor::Device(&auth.0), AuditAction::HubRenamed, None, Some(name));
        account::changed(&s);
    }
    Ok(Json(s.hub()))
}

/// A console pairing code (`make pair`, the hub console, tests): on a fresh
/// hub the first device becomes the owner; once it has one, the next phone
/// asks for access (ADR 0107).
pub fn new_pairing_code(s: &AppState, created_by: Option<&str>) -> ApiResult<PairingCode> {
    people::new_code(s, created_by, &camstead_store::CodeGrant::default(), pairing::CODE_TTL)
}

/// The code a test pairs its next phone with: a console code on a fresh
/// hub (the owner), then what `POST /v1/pairing-codes` gives (a member who
/// sees every camera).
pub fn next_pairing_code(s: &AppState) -> ApiResult<PairingCode> {
    if s.store.device_count()? == 0 {
        new_pairing_code(s, None)
    } else {
        people::member_code(s, None)
    }
}

// ---------------------------------------------------------------- cameras

async fn list_cameras(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<CameraList>> {
    auth.active()?;
    let mut cameras = s.cameras.list();
    cameras.retain(|c| auth.1.covers(&c.id));
    Ok(Json(CameraList { cameras }))
}

async fn get_camera(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Camera>> {
    auth.camera(&id)?;
    Ok(Json(s.cameras.get(&id)?))
}

async fn add_camera(State(s): State<AppState>, auth: Authed, Body(req): Body<AddCameraRequest>) -> ApiResult<Response> {
    auth.manages()?;
    let mut req = req;
    // A Matter camera added without its address (ADR 0063): found on the
    // hub's own LAN by its setup code's discriminator, over mDNS.
    if req.host.trim().is_empty()
        && let Some(code) = req.matter_code.clone()
        && let Some(factory) = [req.brand.as_deref(), req.preset.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|b| s.cameras.factory_for(b))
    {
        let lan = s.reach.interfaces().lan;
        if let Some(host) = factory.locate(&serde_json::json!({ "matterCode": code }), &lan).await? {
            req.host = host;
        }
    }
    let take_over = req.take_over;
    // Once the camera answered: does another home claim it? (homes.md §3)
    let check = |adding| {
        let s = s.clone();
        async move { claims::check(&s, adding, take_over).await }
    };
    let cam = s.cameras.add_with(req, check).await?;
    let detail = take_over.then_some("takeOver");
    s.audit(Actor::Device(&auth.0), AuditAction::CameraAdded, Some((&cam.id, &cam.name)), detail);
    Ok((StatusCode::CREATED, Json(cam)).into_response())
}

async fn patch_camera(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<CameraPatch>,
) -> ApiResult<Json<Camera>> {
    auth.manages()?;
    match patch.name {
        Some(name) => {
            let cam = s.cameras.rename(&id, &name)?;
            s.audit(Actor::Device(&auth.0), AuditAction::CameraRenamed, Some((&cam.id, &cam.name)), None);
            Ok(Json(cam))
        }
        None => Ok(Json(s.cameras.get(&id)?)),
    }
}

async fn delete_camera(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    auth.manages()?;
    remove_camera(&s, &auth, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a camera and everything that names it: its history, claim,
/// groups and scopes (also after a factory reset, `crate::admin`).
pub(crate) async fn remove_camera(s: &AppState, auth: &Authed, id: &str) -> ApiResult<()> {
    let id = id.to_string();
    let (cid, cname) = s.camera_subject(&id);
    let in_groups = s.store.groups()?.iter().any(|g| g.camera_ids.contains(&id));
    let claim = s.cameras.serials().into_iter().find(|c| c.camera_id == id);
    s.cloud_alerts.camera_removed(&id).await;
    // Its time lapse ends before its clips go (ADR 0039).
    s.timelapse.forget_camera(&id).await;
    s.cameras.remove(&id).await?;
    // The hub's own mail forgets it.
    s.mail.forget_camera(&id);
    // Automations forget it (ADR 0038).
    crate::automations::forget_camera(s, &id);
    // Owners release a camera by removing it (homes.md §3).
    if let Some(c) = claim {
        claims::release(s, &c.brand, &c.serial);
    }
    // It left every group with its row; scopes forget it too.
    s.store.drop_from_scopes(&[], std::slice::from_ref(&id))?;
    s.audit(Actor::Device(&auth.0), AuditAction::CameraRemoved, Some((&cid, &cname)), None);
    s.access_changed();
    if in_groups {
        s.announce_groups();
    }
    s.enforce_access().await;
    Ok(())
}

fn jpeg(bytes: bytes::Bytes) -> Response {
    let mut resp = bytes.into_response();
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

#[derive(Deserialize)]
struct SnapshotQuery {
    stream: Option<String>,
}

/// `?stream=sub` (default) is a small thumbnail; `?stream=main` the full frame.
async fn camera_snapshot(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Query(q): Query<SnapshotQuery>,
) -> ApiResult<Response> {
    auth.live(&id)?;
    let stream = if q.stream.as_deref() == Some("main") {
        StreamId::Main
    } else {
        StreamId::Sub
    };
    Ok(jpeg(s.cameras.snapshot(&id, stream).await?))
}

async fn ptz(State(s): State<AppState>, auth: Authed, Path(id): Path<String>, Body(req): Body<PtzRequest>) -> ApiResult<StatusCode> {
    auth.controls_camera(&id)?;
    auth.live(&id)?;
    s.cameras.ptz(&id, req).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn siren(State(s): State<AppState>, auth: Authed, Path(id): Path<String>, Body(req): Body<SirenRequest>) -> ApiResult<StatusCode> {
    auth.controls_camera(&id)?;
    info!(device = %auth.0.name, on = req.on, "siren");
    let on = req.on;
    s.cameras.siren(&id, req).await?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(Actor::Device(&auth.0), AuditAction::Siren, Some((&cid, &cname)), Some(on_off(on)));
    Ok(StatusCode::NO_CONTENT)
}

async fn privacy(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<PrivacyRequest>,
) -> ApiResult<Json<Camera>> {
    auth.controls_camera(&id)?;
    info!(device = %auth.0.name, on = req.on, "privacy mode");
    let cam = s.cameras.set_privacy(&id, req.on).await?;
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::Privacy,
        Some((&cam.id, &cam.name)),
        Some(on_off(req.on)),
    );
    Ok(Json(cam))
}

async fn get_light(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<LightState>> {
    auth.controls_camera(&id)?;
    Ok(Json(s.cameras.light(&id).await?))
}

async fn put_light(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<LightRequest>,
) -> ApiResult<Json<LightState>> {
    auth.controls_camera(&id)?;
    info!(device = %auth.0.name, on = req.on, "floodlight");
    let on = req.on;
    let state = s.cameras.set_light(&id, req).await?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(Actor::Device(&auth.0), AuditAction::Light, Some((&cid, &cname)), Some(on_off(on)));
    Ok(Json(state))
}

async fn discovery(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<DiscoveryResponse>> {
    auth.manages()?;
    // The brands' fingerprints look only where the hub was told it is.
    let own = s.reach.interfaces().lan;
    let devices = crate::presets::discover(&s.cameras, &crate::net::lan_ips(), &own).await;
    Ok(Json(DiscoveryResponse { devices }))
}

#[derive(Deserialize)]
struct CatalogQuery {
    #[serde(default)]
    all: bool,
}

/// The brand presets (ADR 0052): brands, lines, setup lines; `?all=true`
/// adds the ones left out by default, with why.
async fn brand_catalog(
    State(s): State<AppState>,
    auth: Authed,
    Query(q): Query<CatalogQuery>,
) -> ApiResult<Json<camstead_core::catalog::CatalogResponse>> {
    auth.manages()?;
    let mut catalog = camstead_presets::catalog().wire(q.all);
    // A preset added only through a driver of the hub's own (Ring, HomeKit,
    // Matter) is offered only where the hub has that driver: adding it
    // anywhere else fails.
    for brand in &mut catalog.brands {
        brand
            .presets
            .retain(|p| p.driver.as_deref().is_none_or(|d| s.cameras.factory_for(d).is_some()));
    }
    catalog.brands.retain(|b| !b.presets.is_empty());
    Ok(Json(catalog))
}

// ---------------------------------------------------------------- live

/// The phone can't decode the camera's video (an H.265 stream, no H.264
/// one, and an offer without H.265; ADR 0049). The app says so in one line
/// and what the owner can do: set the camera to H.264.
fn codec_unsupported(codec: VideoCodec) -> ApiError {
    ApiError::conflict(
        "codec_unsupported",
        format!("this phone can't play the camera's {codec} video; set the camera to H.264"),
    )
}

/// Which stream a phone's offer gets (ADR 0049): the one asked for when
/// the offer can take its codec, else another of the camera's streams it
/// can (an H.265 main and an H.264 sub: Standard), else `codec_unsupported`.
/// An offer that names no codec the hub sends is left to the engine (a
/// malformed offer is a 400 there).
fn pick_live_stream(s: &AppState, camera_id: &str, asked: StreamId, sdp: &str) -> ApiResult<(StreamId, VideoCodec)> {
    let streams = s.cameras.streams(camera_id)?;
    let codec_of = |id: StreamId| {
        let said = streams.iter().find(|x| x.id == id).and_then(|x| VideoCodec::from_name(&x.codec));
        s.engine.stream_codec(&SourceKey::new(camera_id, id), said)
    };
    let wanted = codec_of(asked);
    let offered = camstead_media::webrtc::offer_codecs(sdp);
    if offered.is_empty() || offered.contains(&wanted) {
        return Ok((asked, wanted));
    }
    streams
        .iter()
        .filter(|x| x.id != asked)
        .map(|x| (x.id, codec_of(x.id)))
        .find(|(_, c)| offered.contains(c))
        .ok_or_else(|| codec_unsupported(wanted))
}

pub async fn open_live_for(s: &AppState, device_id: &str, camera_id: &str, offer: LiveOffer) -> ApiResult<LiveAnswer> {
    s.cameras.ensure_not_private(camera_id)?;
    // Video through the maker's cloud waits for the owner's yes (ADR 0061).
    s.cameras.ensure_cloud_video(camera_id)?;
    s.cameras.ensure_certificate(camera_id)?;
    if !s.cameras.has_stream(camera_id, offer.stream)? {
        return Err(ApiError::conflict("unsupported", "this camera has no such stream"));
    }
    if offer.sdp.len() > 64 * 1024 {
        return Err(ApiError::bad_request("offer too large"));
    }
    let (stream, codec) = pick_live_stream(s, camera_id, offer.stream, &offer.sdp)?;
    if stream != offer.stream {
        info!(
            camera = %camera_id,
            asked = offer.stream.as_str(),
            serving = stream.as_str(),
            "the phone can't play this stream's codec; serving another"
        );
    }
    let session_id = camstead_core::ids::new_id();
    let key = SourceKey::new(camera_id, stream);
    let sdp = s
        .engine
        .open_viewer(&session_id, &key, &offer.sdp, codec)
        .await
        .map_err(|e| match e {
            camstead_media::WebRtcError::BadOffer(m) => ApiError::bad_request(m),
            camstead_media::WebRtcError::Codec(c) => codec_unsupported(c),
            camstead_media::WebRtcError::Private => ApiError::conflict("privacy", "camera is in privacy mode"),
            other => ApiError::internal(other),
        })?;
    s.live.lock().expect("poisoned").insert(
        session_id.clone(),
        LiveSession {
            device_id: device_id.to_string(),
            camera_id: camera_id.to_string(),
        },
    );
    Ok(LiveAnswer {
        session_id,
        sdp,
        stream: Some(stream),
        codec: Some(codec.as_str().to_string()),
    })
}

async fn open_live(
    State(s): State<AppState>,
    auth: Authed,
    via: Via,
    Path(id): Path<String>,
    Body(offer): Body<LiveOffer>,
) -> ApiResult<Json<LiveAnswer>> {
    auth.live(&id)?;
    via.video(&s, &auth).await?;
    let asked = offer.stream;
    let answer = open_live_for(&s, &auth.0.id, &id, offer).await?;
    let stream = answer.stream.unwrap_or(asked);
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::Watched,
        Some((&cid, &cname)),
        Some(stream.as_str()),
    );
    Ok(Json(answer))
}

async fn close_live(State(s): State<AppState>, auth: Authed, Path(session): Path<String>) -> ApiResult<StatusCode> {
    let owner_of = s.live.lock().expect("poisoned").get(&session).map(|l| l.device_id.clone());
    match owner_of {
        Some(dev) if dev == auth.0.id || auth.0.role.manages() => {
            s.live.lock().expect("poisoned").remove(&session);
            s.talk.stop(&session).await;
            s.engine.close_viewer(&session).await;
            Ok(StatusCode::NO_CONTENT)
        }
        Some(_) => Err(ApiError::forbidden()),
        None => Err(ApiError::not_found("live session")),
    }
}

fn talk_camera(s: &AppState, auth: &Authed, session: &str) -> ApiResult<String> {
    let camera = {
        let live = s.live.lock().expect("poisoned");
        let live = live.get(session).ok_or_else(|| ApiError::not_found("live session"))?;
        if live.device_id != auth.0.id {
            return Err(ApiError::forbidden());
        }
        live.camera_id.clone()
    };
    auth.controls_camera(&camera)?;
    auth.live(&camera)?;
    s.cameras.get(&camera)?;
    Ok(camera)
}

async fn start_talk(State(s): State<AppState>, auth: Authed, Path(session): Path<String>) -> ApiResult<StatusCode> {
    let camera = talk_camera(&s, &auth, &session)?;
    s.talk.start(&camera, &session).await?;
    let (cid, cname) = s.camera_subject(&camera);
    s.audit(Actor::Device(&auth.0), AuditAction::Talked, Some((&cid, &cname)), None);
    Ok(StatusCode::NO_CONTENT)
}

async fn renew_talk(State(s): State<AppState>, auth: Authed, Path(session): Path<String>) -> ApiResult<StatusCode> {
    talk_camera(&s, &auth, &session)?;
    s.talk.renew(&session)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop_talk(State(s): State<AppState>, auth: Authed, Path(session): Path<String>) -> ApiResult<StatusCode> {
    talk_camera(&s, &auth, &session)?;
    s.talk.stop(&session).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- SD card recordings

#[derive(Deserialize)]
struct DaysQuery {
    /// `YYYY-MM`, camera-local.
    month: String,
    /// Which of the card's files (`sub` by default; 2026-10-17).
    stream: Option<StreamId>,
}

#[derive(Deserialize)]
struct DayQuery {
    /// `YYYY-MM-DD`, camera-local.
    date: String,
    /// Which of the card's files (`sub` by default; 2026-10-17).
    stream: Option<StreamId>,
}

async fn recording_days(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Query(q): Query<DaysQuery>,
) -> ApiResult<Json<RecordingDays>> {
    auth.history(&id)?;
    let first =
        chrono::NaiveDate::parse_from_str(&format!("{}-01", q.month), "%Y-%m-%d").map_err(|_| ApiError::bad_request("month is YYYY-MM"))?;
    use chrono::Datelike;
    let days = s
        .cameras
        .recording_days(&id, first.year(), first.month(), q.stream.unwrap_or(StreamId::Sub))
        .await?;
    Ok(Json(RecordingDays { days }))
}

async fn list_recordings(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Query(q): Query<DayQuery>,
) -> ApiResult<Json<RecordingList>> {
    auth.history(&id)?;
    let date = chrono::NaiveDate::parse_from_str(&q.date, "%Y-%m-%d").map_err(|_| ApiError::bad_request("date is YYYY-MM-DD"))?;
    Ok(Json(RecordingList {
        recordings: s.cameras.recordings(&id, date, q.stream.unwrap_or(StreamId::Sub)).await?,
    }))
}

/// `bytes=a-b` or `bytes=a-` (inclusive; open end as `u64::MAX`).
fn request_range(headers: &HeaderMap) -> Option<(u64, u64)> {
    let v = headers.get(header::RANGE)?.to_str().ok()?.strip_prefix("bytes=")?;
    let (a, b) = v.split_once('-')?;
    let a = a.trim().parse().ok()?;
    let b = if b.trim().is_empty() { u64::MAX } else { b.trim().parse().ok()? };
    (a <= b).then_some((a, b))
}

/// A recording from the camera's SD card, proxied with `Range`.
async fn recording_video(
    State(s): State<AppState>,
    auth: Authed,
    via: Via,
    Path((id, recording)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    auth.history(&id)?;
    via.video(&s, &auth).await?;
    let range = request_range(&headers);
    let body = s.cameras.recording(&id, &recording, range).await?;
    if range.is_none() || range == Some((0, u64::MAX)) {
        let (cid, cname) = s.camera_subject(&id);
        s.audit(Actor::Device(&auth.0), AuditAction::Watched, Some((&cid, &cname)), Some("sd"));
    }
    let (status, length, content_range) = match body.range {
        Some((a, b)) => (
            StatusCode::PARTIAL_CONTENT,
            b - a + 1,
            Some(format!("bytes {a}-{b}/{}", body.total)),
        ),
        None => (StatusCode::OK, body.total, None),
    };
    let mut resp = (status, axum::body::Body::from_stream(body.stream)).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if length > 0 {
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    }
    if let Some(cr) = content_range.and_then(|v| HeaderValue::from_str(&v).ok()) {
        h.insert(header::CONTENT_RANGE, cr);
    }
    Ok(resp)
}

// ---------------------------------------------------------------- cloud recording

fn cloud_clip_error(e: crate::cloud_recording::CloudClipError) -> ApiError {
    use crate::cloud_recording::CloudClipError as E;
    match e {
        E::Unavailable => ApiError::conflict("cloud_unavailable", e.to_string()),
        E::NotFound => ApiError::not_found("cloud clip"),
        E::Damaged => ApiError::new(StatusCode::BAD_GATEWAY, "cloud_clip_damaged", e.to_string()),
        E::NeedsKey(ref id) => ApiError {
            details: Some(serde_json::json!({ "keyId": id })),
            ..ApiError::conflict("needs_key", e.to_string())
        },
        E::Storage(why) => ApiError::new(StatusCode::BAD_GATEWAY, "cloud_unreachable", why),
    }
}

/// Every camera the device sees, with its plan and what the hub measured.
async fn get_cloud_recording(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<camstead_core::recording::CloudRecording>> {
    auth.active()?;
    Ok(Json(s.cloud_recording.status(|id| auth.1.sees(id))))
}

/// `PUT /v1/cloud-recording/keys` (owner, the hub inside the app): the
/// owner's clip keys, kept in memory (ADR 0035).
async fn put_cloud_recording_keys(
    State(s): State<AppState>,
    auth: Authed,
    Json(req): Json<camstead_core::recording::CloudRecordingKeys>,
) -> ApiResult<StatusCode> {
    auth.owner()?;
    if !s.cloud.this_phone() {
        return Err(ApiError::conflict("not_this_phone", "only the hub inside the app holds clip keys"));
    }
    if req.keys.len() > 256 {
        return Err(ApiError::bad_request("too many keys"));
    }
    let keys: Vec<(String, String)> = req.keys.into_iter().map(|k| (k.key_id, k.seed)).collect();
    s.cloud_recording.set_clip_keys(&keys).map_err(ApiError::bad_request)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The plan changed in the app: ask the cloud now. The answer waits for
/// cloud recording only; the rest of what follows the plan is asked behind it.
async fn refresh_cloud_recording(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<camstead_core::recording::CloudRecording>> {
    auth.owner()?;
    let state = s.clone();
    tokio::spawn(async move { crate::cloud_plan::changed(&state).await });
    s.cloud_recording.refresh().await;
    Ok(Json(s.cloud_recording.status(|id| auth.1.sees(id))))
}

async fn cloud_clip_days(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Query(q): Query<DaysQuery>,
) -> ApiResult<Json<RecordingDays>> {
    auth.history(&id)?;
    chrono::NaiveDate::parse_from_str(&format!("{}-01", q.month), "%Y-%m-%d").map_err(|_| ApiError::bad_request("month is YYYY-MM"))?;
    let days = s.cloud_recording.days(&id, &q.month).await.map_err(cloud_clip_error)?;
    Ok(Json(RecordingDays { days }))
}

async fn list_cloud_clips(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Query(q): Query<DayQuery>,
) -> ApiResult<Json<camstead_core::recording::CloudClipList>> {
    auth.history(&id)?;
    let date = chrono::NaiveDate::parse_from_str(&q.date, "%Y-%m-%d").map_err(|_| ApiError::bad_request("date is YYYY-MM-DD"))?;
    let clips = s
        .cloud_recording
        .clips(&id, &date.format("%Y-%m-%d").to_string())
        .await
        .map_err(cloud_clip_error)?;
    Ok(Json(camstead_core::recording::CloudClipList { clips }))
}

/// A cloud clip, fetched from the bucket and opened by the hub, with `Range`.
async fn cloud_clip_video(
    State(s): State<AppState>,
    auth: Authed,
    via: Via,
    Path((id, clip)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    auth.history(&id)?;
    via.video(&s, &auth).await?;
    let bytes = s.cloud_recording.video(&id, &clip).await.map_err(cloud_clip_error)?;
    let range = request_range(&headers);
    if range.is_none() || range.is_some_and(|(a, _)| a == 0) {
        let (cid, cname) = s.camera_subject(&id);
        s.audit(Actor::Device(&auth.0), AuditAction::Watched, Some((&cid, &cname)), Some("cloud"));
    }
    serve_bytes(bytes.to_vec(), &headers)
}

// ---------------------------------------------------------------- events

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventQuery {
    camera_id: Option<String>,
    kind: Option<String>,
    before: Option<String>,
    limit: Option<u32>,
}

async fn list_events(State(s): State<AppState>, auth: Authed, Query(q): Query<EventQuery>) -> ApiResult<Json<EventPage>> {
    let only = auth.listed(&s, q.camera_id.as_deref())?;
    let kind = match q.kind.as_deref() {
        Some(k) => Some(Detection::parse(k).ok_or_else(|| ApiError::bad_request("unknown kind"))?),
        None => None,
    };
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let rows = s
        .store
        .events_in(only.as_deref(), q.camera_id.as_deref(), kind, q.before.as_deref(), limit)?;
    let next_before = (rows.len() as u32 == limit).then(|| rows.last().map(|r| r.id.clone())).flatten();
    let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
    let mut ai = s.store.event_ai(&ids)?;
    Ok(Json(EventPage {
        events: rows
            .iter()
            .map(|r| Event {
                ai: ai.remove(&r.id),
                ..to_api_event(r)
            })
            .collect(),
        next_before,
    }))
}

/// The widest window `GET /v1/events/counts` counts.
const COUNTS_WINDOW: chrono::TimeDelta = chrono::TimeDelta::days(31);

#[derive(Deserialize)]
struct CountsQuery {
    since: Option<String>,
    until: Option<String>,
}

/// Events per camera and kind in a window (owners, admins; ADR 0123): which
/// camera is busy, and what tuning it changed.
async fn event_counts(
    State(s): State<AppState>,
    auth: Authed,
    Query(q): Query<CountsQuery>,
) -> ApiResult<Json<camstead_core::local_ai::EventCounts>> {
    auth.manages()?;
    let only = auth.listed(&s, None)?;
    let time = |v: Option<&str>| {
        v.map(|v| chrono::DateTime::parse_from_rfc3339(v).map(|t| t.to_utc()))
            .transpose()
            .map_err(|_| ApiError::bad_request("a time that can't be read"))
    };
    let until = time(q.until.as_deref())?.unwrap_or_else(|| s.clock.now());
    let since = match time(q.since.as_deref())? {
        Some(t) => t,
        None => until.checked_sub_signed(chrono::TimeDelta::hours(24)).unwrap_or(until),
    };
    if since >= until {
        return Err(ApiError::bad_request("since must be before until"));
    }
    let since = since.max(until.checked_sub_signed(COUNTS_WINDOW).unwrap_or(since));
    let mut counts = s.store.event_counts(&since, &until)?;
    let cameras = s.cameras.list();
    Ok(Json(camstead_core::local_ai::EventCounts {
        since,
        until,
        cameras: cameras
            .into_iter()
            .filter(|c| only.as_ref().is_none_or(|o| o.contains(&c.id)))
            .map(|c| {
                let kinds = counts.remove(&c.id).unwrap_or_default();
                camstead_core::local_ai::CameraEventCounts {
                    total: kinds.values().sum(),
                    camera_id: c.id,
                    kinds,
                }
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchQuery {
    q: String,
    camera_id: Option<String>,
    limit: Option<u32>,
}

/// Events by what their picture shows (ADR 0113): the search model where
/// it's on, else labels and captions. Scoped like `GET /v1/events`.
async fn search_events(
    State(s): State<AppState>,
    auth: Authed,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Json<camstead_core::local_ai::EventSearch>> {
    let only = auth.listed(&s, q.camera_id.as_deref())?;
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    // Each search scores thousands of pictures: a few a minute per device,
    // and one or two at once on the whole hub.
    if !s
        .access
        .device_attempt(crate::access::DeviceLimit::Search, &auth.0.id, s.clock.now())
    {
        return Err(ApiError::rate_limited("too many searches; wait a minute"));
    }
    let slot = s.ai.search_slot().await.ok_or_else(ApiError::busy)?;
    let ai = std::sync::Arc::clone(&s.ai);
    let store = std::sync::Arc::clone(&s.store);
    let page = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let (by, hits) = ai.search(&q.q, only.as_deref(), q.camera_id.as_deref(), limit)?;
        Ok::<_, ApiError>(crate::ai::search_page(&store, by, hits))
    })
    .await
    .map_err(ApiError::internal)??;
    Ok(Json(page))
}

/// The local AI: what this hub can run and what's on (owners, admins).
async fn get_ai(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<camstead_core::local_ai::AiStatus>> {
    auth.manages()?;
    Ok(Json(s.ai.status()))
}

/// Turns the AI's tasks on or off (the owner): on downloads the model.
async fn put_ai(
    State(s): State<AppState>,
    auth: Authed,
    Body(patch): Body<camstead_core::local_ai::AiPatch>,
) -> ApiResult<Json<camstead_core::local_ai::AiStatus>> {
    auth.owner()?;
    let before = s.ai.status();
    let status = s.ai.apply(&patch)?;
    info!(by = %auth.0.name, "local AI switched");
    for task in &status.tasks {
        let was = before.tasks.iter().find(|t| t.task == task.task).is_some_and(|t| t.on);
        if was != task.on {
            let detail = format!("{} {}", task.task.as_str(), crate::audit::on_off(task.on));
            s.audit(Actor::Device(&auth.0), AuditAction::AiSwitched, None, Some(&detail));
        }
    }
    Ok(Json(status))
}

/// Whether the owner turned Cloud AI on on this hub (any role: whether
/// pictures leave the home is everyone's to know).
async fn get_cloud_ai(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<camstead_core::local_ai::CloudAiSwitch>> {
    auth.active()?;
    Ok(Json(camstead_core::local_ai::CloudAiSwitch {
        on: crate::cloud_ai::hub_on(&s.store),
    }))
}

/// The owner's yes on the hub itself (ADR 0116, 2026-12-10): without it no
/// picture goes to Cloud AI, whatever the helper says. A switch is audited.
async fn put_cloud_ai(
    State(s): State<AppState>,
    auth: Authed,
    Body(body): Body<camstead_core::local_ai::CloudAiSwitch>,
) -> ApiResult<Json<camstead_core::local_ai::CloudAiSwitch>> {
    auth.owner()?;
    // The helper's last word may be from before the plan or the switch.
    s.cloud_ai.ask_again();
    if crate::cloud_ai::set_hub_on(&s.store, body.on)? {
        info!(by = %auth.0.name, on = body.on, "Cloud AI switched on the hub");
        let detail = format!("cloud {}", crate::audit::on_off(body.on));
        s.audit(Actor::Device(&auth.0), AuditAction::AiSwitched, None, Some(&detail));
    }
    Ok(Json(camstead_core::local_ai::CloudAiSwitch {
        on: crate::cloud_ai::hub_on(&s.store),
    }))
}

/// An event the device sees; one outside its scope is a `404` like a
/// missing one.
fn find_event(s: &AppState, auth: &Authed, id: &str) -> ApiResult<camstead_store::EventRecord> {
    auth.active()?;
    if !camstead_core::ids::is_id(id) {
        return Err(ApiError::not_found("event"));
    }
    let event = s
        .store
        .event(id)?
        .filter(|e| auth.1.covers(&e.camera_id))
        .ok_or_else(|| ApiError::not_found("event"))?;
    if !auth.1.looks_back(&event.camera_id) {
        return Err(ApiError::history_off());
    }
    Ok(event)
}

/// One event as it is now (its end, picture and clip may have come since
/// an alert carried it), with `ai` like `GET /v1/events`. Scoped like its
/// snapshot and clip: out of scope or unknown is `404`.
async fn get_event(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Event>> {
    let event = find_event(&s, &auth, &id)?;
    let mut ai = s.store.event_ai(std::slice::from_ref(&event.id))?;
    Ok(Json(Event {
        ai: ai.remove(&event.id),
        ..to_api_event(&event)
    }))
}

async fn event_snapshot(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Response> {
    find_event(&s, &auth, &id)?;
    let path = s.snapshots_dir().join(format!("{id}.jpg"));
    let bytes = tokio::fs::read(&path).await.map_err(|_| ApiError::not_found("snapshot"))?;
    Ok(jpeg(bytes.into()))
}

async fn delete_event(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    auth.manages()?;
    let event = if camstead_core::ids::is_id(&id) {
        s.store.event(&id)?
    } else {
        None
    };
    let clip = event.as_ref().and_then(|e| e.clip_id.clone());
    if !camstead_core::ids::is_id(&id) || !s.store.delete_event(&id)? {
        return Err(ApiError::not_found("event"));
    }
    let _ = tokio::fs::remove_file(s.snapshots_dir().join(format!("{id}.jpg"))).await;
    if let Some(clip) = clip {
        s.recorder.release_for_event(&clip);
    }
    if let Some(e) = &event {
        let (cid, cname) = s.camera_subject(&e.camera_id);
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::EventDeleted,
            Some((&cid, &cname)),
            Some(e.kind.as_str()),
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n` → (start, end inclusive), clamped to `len`.
pub fn parse_range(header: &str, len: u64) -> Option<(u64, u64)> {
    let spec = header.strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => {
            let n: u64 = n.parse().ok()?;
            (len.checked_sub(n.min(len))?, len.checked_sub(1)?)
        }
        (a, "") => (a.parse().ok()?, len.checked_sub(1)?),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(len.checked_sub(1)?)),
    };
    (start <= end && end < len).then_some((start, end))
}

async fn event_clip(State(s): State<AppState>, auth: Authed, via: Via, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<Response> {
    let clip = find_event(&s, &auth, &id)?.clip_id.ok_or_else(|| ApiError::not_found("clip"))?;
    via.video(&s, &auth).await?;
    serve_clip(&s, &clip, &headers).await
}

// ---------------------------------------------------------------- clips

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClipQuery {
    camera_id: Option<String>,
    kind: Option<String>,
    kept: Option<bool>,
    before: Option<String>,
    limit: Option<u32>,
}

fn clip_error(e: crate::recorder::ClipError) -> ApiError {
    use crate::recorder::ClipError as E;
    match e {
        E::NotFound => ApiError::not_found("clip"),
        E::Recording => ApiError::conflict("clip_recording", "the clip is still recording"),
        E::EmptySelection => ApiError::bad_request("the selection is empty or outside the clip"),
        E::Busy => ApiError::conflict("recording_busy", "camera is already recording"),
        E::Forbidden => ApiError::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "only the recording device, the owner or an admin can stop this recording",
        ),
        E::NoVideo => ApiError::conflict("no_video", "no video was recorded"),
        E::Unavailable => ApiError::conflict("recording_unavailable", "recording unavailable; check History"),
        E::DiskFull => ApiError::new(StatusCode::INSUFFICIENT_STORAGE, "disk_full", "the hub's disk is full"),
        E::Continuous => ApiError::bad_request(e.to_string()),
        other => ApiError::internal(other),
    }
}

/// A clip the device sees; one outside its scope is a `404` like a
/// missing one.
fn find_clip(s: &AppState, auth: &Authed, id: &str) -> ApiResult<camstead_store::ClipRecord> {
    auth.active()?;
    if !camstead_core::ids::is_id(id) {
        return Err(ApiError::not_found("clip"));
    }
    let clip = s
        .store
        .clip(id)?
        .filter(|c| auth.1.covers(&c.camera_id))
        .ok_or_else(|| ApiError::not_found("clip"))?;
    if !auth.1.looks_back(&clip.camera_id) {
        return Err(ApiError::history_off());
    }
    Ok(clip)
}

async fn list_clips(State(s): State<AppState>, auth: Authed, Query(q): Query<ClipQuery>) -> ApiResult<Json<ClipPage>> {
    let only = auth.listed(&s, q.camera_id.as_deref())?;
    let kind = match q.kind.as_deref() {
        Some(k) => Some(Detection::parse(k).ok_or_else(|| ApiError::bad_request("unknown kind"))?),
        None => None,
    };
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let rows = s
        .store
        .clips_in(only.as_deref(), q.camera_id.as_deref(), kind, q.kept, q.before.as_deref(), limit)?;
    let next_before = (rows.len() as u32 == limit).then(|| rows.last().map(|r| r.id.clone())).flatten();
    Ok(Json(ClipPage {
        clips: rows.iter().map(|c| s.recorder.to_api(c)).collect(),
        next_before,
    }))
}

async fn clip_meta(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Clip>> {
    Ok(Json(s.recorder.to_api(&find_clip(&s, &auth, &id)?)))
}

async fn clip_video(State(s): State<AppState>, auth: Authed, via: Via, Path(id): Path<String>, headers: HeaderMap) -> ApiResult<Response> {
    let clip = find_clip(&s, &auth, &id)?;
    via.video(&s, &auth).await?;
    serve_clip(&s, &clip.id, &headers).await
}

async fn clip_thumbnail(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Response> {
    let clip = find_clip(&s, &auth, &id)?;
    // A recording clip has no thumbnail yet: its event's picture stands in.
    let path = s.recorder.picture_path(&clip).ok_or_else(|| ApiError::not_found("thumbnail"))?;
    let bytes = tokio::fs::read(path).await.map_err(|_| ApiError::not_found("thumbnail"))?;
    Ok(jpeg(bytes.into()))
}

async fn patch_clip(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<ClipPatch>,
) -> ApiResult<Json<Clip>> {
    let clip = find_clip(&s, &auth, &id)?;
    auth.controls()?;
    if let Some(title) = patch.title.as_deref() {
        let title = title.trim();
        if title.chars().count() > 80 {
            return Err(ApiError::bad_request("title must be at most 80 characters"));
        }
        s.recorder
            .set_title(&clip.id, (!title.is_empty()).then_some(title))
            .map_err(clip_error)?;
    }
    if let Some(kept) = patch.kept {
        s.recorder.set_kept(&clip.id, kept).map_err(clip_error)?;
    }
    Ok(Json(s.recorder.to_api(&find_clip(&s, &auth, &id)?)))
}

async fn trim_clip(State(s): State<AppState>, auth: Authed, Path(id): Path<String>, Body(req): Body<TrimRequest>) -> ApiResult<Json<Clip>> {
    let clip = find_clip(&s, &auth, &id)?;
    auth.controls()?;
    // A clip that only lives on the NAS or bucket comes back to be cut.
    s.archive.restore(&clip.id).await.map_err(archive_error)?;
    let recorder = Arc::clone(&s.recorder);
    // Reading and rewriting a clip is blocking file work.
    let trimmed = tokio::task::spawn_blocking(move || recorder.trim(&clip.id, req.start_ms, req.end_ms, req.save_as_new))
        .await
        .map_err(ApiError::internal)?
        .map_err(clip_error)?;
    if trimmed.id == id {
        s.archive.changed(&id);
    }
    Ok(Json(s.recorder.to_api(&trimmed)))
}

async fn delete_clip(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    auth.manages()?;
    let clip = find_clip(&s, &auth, &id)?;
    s.recorder.delete(&clip.id).map_err(clip_error)?;
    let (cid, cname) = s.camera_subject(&clip.camera_id);
    s.audit(Actor::Device(&auth.0), AuditAction::ClipDeleted, Some((&cid, &cname)), None);
    // Its NAS or bucket copy goes in the background.
    let archive = Arc::clone(&s.archive);
    tokio::spawn(async move { archive.run_once().await });
    Ok(StatusCode::NO_CONTENT)
}

async fn storage(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<Storage>> {
    auth.manages()?;
    let stats = s.store.clip_stats()?;
    let (continuous_count, continuous_bytes) = s.store.continuous_totals()?;
    let (free, total) = crate::disk::space(&s.data_dir);
    Ok(Json(Storage {
        clip_count: stats.count,
        clip_bytes: stats.bytes,
        kept_count: stats.kept_count,
        kept_bytes: stats.kept_bytes,
        retention_days: s.recorder.retention_days() as u32,
        disk_free_bytes: free,
        disk_total_bytes: total,
        recording_paused: s.recorder.paused(),
        continuous_count,
        continuous_bytes,
    }))
}

fn archive_error(e: crate::archive::ArchiveError) -> ApiError {
    use crate::archive::ArchiveError as E;
    match e {
        E::Invalid(m) => ApiError::bad_request(m),
        E::Unreachable(m) => ApiError::new(StatusCode::BAD_GATEWAY, "storage_unreachable", m),
        E::NotFound => ApiError::not_found("clip"),
        E::Store(e) => ApiError::internal(e),
    }
}

async fn get_storage_target(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<StorageTarget>> {
    auth.manages()?;
    Ok(Json(s.archive.get()))
}

async fn put_storage_target(State(s): State<AppState>, auth: Authed, Body(req): Body<StorageTarget>) -> ApiResult<Json<StorageTarget>> {
    auth.manages()?;
    let saved = s.archive.set(req).await.map_err(archive_error)?;
    let kind = match saved.target {
        ClipTarget::Hub => "hub",
        ClipTarget::Folder { .. } => "folder",
        ClipTarget::S3 { .. } => "s3",
    };
    s.audit(Actor::Device(&auth.0), AuditAction::StorageSaved, None, Some(kind));
    // Copy what's waiting now rather than at the next tick.
    let archive = Arc::clone(&s.archive);
    tokio::spawn(async move { archive.run_once().await });
    Ok(Json(saved))
}

/// A clip's video from the hub's disk, or from its NAS or bucket copy.
async fn serve_clip(s: &AppState, clip_id: &str, headers: &HeaderMap) -> ApiResult<Response> {
    let path = s.recorder.clip_path(clip_id);
    if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return serve_mp4(&path, headers).await;
    }
    let (target, key, len) = s.archive.locate(clip_id).await.map_err(archive_error)?;
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| parse_range(r, len));
    let (status, span, content_range) = match range {
        Some((a, b)) => (StatusCode::PARTIAL_CONTENT, a..b + 1, Some(format!("bytes {a}-{b}/{len}"))),
        None => (StatusCode::OK, 0..len, None),
    };
    let size = span.end - span.start;
    let stream = crate::archive::Archive::read(target.as_ref(), &key, span, len)
        .await
        .map_err(archive_error)?;
    let mut resp = (status, axum::body::Body::from_stream(stream)).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    if let Some(cr) = content_range.and_then(|v| HeaderValue::from_str(&v).ok()) {
        h.insert(header::CONTENT_RANGE, cr);
    }
    Ok(resp)
}

/// An MP4 file with `Range` support, streamed from the disk: a long
/// manual recording or an export can be gigabytes (2026-10-17: it was read
/// whole for every request).
pub(crate) async fn serve_mp4(path: &std::path::Path, headers: &HeaderMap) -> ApiResult<Response> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = tokio::fs::File::open(path).await.map_err(|_| ApiError::not_found("clip"))?;
    let len = file.metadata().await.map_err(|_| ApiError::not_found("clip"))?.len();
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| parse_range(r, len));
    let (status, start, size, content_range) = match range {
        Some((a, b)) => (StatusCode::PARTIAL_CONTENT, a, b - a + 1, Some(format!("bytes {a}-{b}/{len}"))),
        None => (StatusCode::OK, 0, len, None),
    };
    if start > 0 {
        file.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|_| ApiError::not_found("clip"))?;
    }
    let stream = futures::stream::unfold((file, size), |(mut file, left)| async move {
        if left == 0 {
            return None;
        }
        let mut buf = vec![0u8; left.min(256 * 1024) as usize];
        match file.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(bytes::Bytes::from(buf)), (file, left - n as u64)))
            }
            Err(e) => Some((Err(e), (file, 0))),
        }
    });
    let mut resp = (status, axum::body::Body::from_stream(stream)).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    if let Some(cr) = content_range.and_then(|v| HeaderValue::from_str(&v).ok()) {
        h.insert(header::CONTENT_RANGE, cr);
    }
    Ok(resp)
}

/// An MP4 in memory with `Range` support.
fn serve_bytes(bytes: Vec<u8>, headers: &HeaderMap) -> ApiResult<Response> {
    let len = bytes.len() as u64;
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| parse_range(r, len));
    let (status, body, content_range) = match range {
        Some((a, b)) => (
            StatusCode::PARTIAL_CONTENT,
            bytes[a as usize..=b as usize].to_vec(),
            Some(format!("bytes {a}-{b}/{len}")),
        ),
        None => (StatusCode::OK, bytes, None),
    };
    let mut resp = (status, body).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(cr) = content_range.and_then(|v| HeaderValue::from_str(&v).ok()) {
        h.insert(header::CONTENT_RANGE, cr);
    }
    Ok(resp)
}

// ---------------------------------------------------------------- mode

async fn get_mode(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<Mode>> {
    auth.controls()?;
    Ok(Json(s.mode()))
}

async fn put_mode(State(s): State<AppState>, auth: Authed, Body(req): Body<ModeRequest>) -> ApiResult<Json<Mode>> {
    auth.controls()?;
    let m = s.set_mode(req.mode, Some(auth.0.name.clone())).map_err(ApiError::internal)?;
    s.audit(Actor::Device(&auth.0), AuditAction::Mode, None, Some(m.mode.as_str()));
    info!(mode = ?m.mode, by = %auth.0.name, "mode changed");
    Ok(Json(m))
}

async fn get_automation(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<ModeAutomation>> {
    auth.controls()?;
    Ok(Json(s.automation()))
}

async fn put_automation(State(s): State<AppState>, auth: Authed, Body(req): Body<ModeAutomation>) -> ApiResult<Json<ModeAutomation>> {
    auth.manages()?;
    let zone_before = crate::camera_time::hub_zone(&s);
    let saved = s.set_automation(req).map_err(ApiError::bad_request)?;
    // Cameras follow the hub's zone (ADR 0043).
    if crate::camera_time::hub_zone(&s) != zone_before {
        crate::camera_time::zone_changed(&s);
    }
    s.audit(Actor::Device(&auth.0), AuditAction::AutomationSaved, None, None);
    info!(presence = saved.presence, rules = saved.schedule.len(), by = %auth.0.name, "mode automation saved");
    Ok(Json(saved))
}

async fn put_presence(State(s): State<AppState>, auth: Authed, Body(req): Body<PresenceRequest>) -> ApiResult<StatusCode> {
    // Viewers' and guests' presence never counts for Home/Away.
    auth.controls()?;
    s.set_presence(&auth.0.id, &auth.0.name, Some(req.home))
        .map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_presence(State(s): State<AppState>, auth: Authed) -> ApiResult<StatusCode> {
    s.set_presence(&auth.0.id, &auth.0.name, None).map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- audit

#[derive(Deserialize)]
struct AuditQuery {
    before: Option<String>,
    limit: Option<u32>,
}

async fn list_audit(State(s): State<AppState>, auth: Authed, Query(q): Query<AuditQuery>) -> ApiResult<Json<AuditPage>> {
    auth.manages()?;
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let entries = s.store.audit(q.before.as_deref(), limit)?;
    let next_before = (entries.len() as u32 == limit)
        .then(|| entries.last().map(|e| e.id.clone()))
        .flatten();
    Ok(Json(AuditPage { entries, next_before }))
}

// ---------------------------------------------------------------- devices

async fn put_push(State(s): State<AppState>, auth: Authed, Body(reg): Body<PushRegistration>) -> ApiResult<StatusCode> {
    let reg = if reg.provider.is_some() && reg.token.as_deref().is_some_and(|t| !t.is_empty()) {
        Some(reg)
    } else {
        None
    };
    // UnifiedPush: the hub POSTs to this endpoint itself, so it must be
    // https (or http on a private network), with keys to encrypt to.
    if let Some(r) = &reg
        && r.provider == Some(PushProvider::Unifiedpush)
    {
        let loopback_lan = s.reach.interfaces().lan.iter().any(std::net::IpAddr::is_loopback);
        let endpoint_ok = r
            .token
            .as_deref()
            .is_some_and(|u| crate::webpush::endpoint_allowed_on(u, loopback_lan));
        let keys_ok = r.web_push.as_ref().is_some_and(|k| crate::webpush::valid_keys(&k.p256dh, &k.auth));
        if !endpoint_ok || !keys_ok || r.public_key.is_none() {
            return Err(ApiError::bad_request(
                "unifiedpush needs an https endpoint (or http on a private network), webPush keys and a publicKey",
            ));
        }
    }
    s.store.set_device_push(&auth.0.id, reg.as_ref())?;
    // Alerts through the cloud go to the new address too.
    s.cloud_alerts.changed();
    Ok(StatusCode::NO_CONTENT)
}

/// A test alert to this device only (the setup guide's "Send test"; any
/// role): a notice, through the same path as alerts. `sent` is 0 when it
/// has no push address or the push didn't go.
async fn post_push_test(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<serde_json::Value>> {
    let now = s.clock.now();
    // One a spell per phone with a push address (one without sends nothing).
    if auth.0.push.is_some() && !s.access.device_attempt(crate::access::DeviceLimit::PushTest, &auth.0.id, now) {
        return Err(ApiError::rate_limited("one test alert every 20 seconds"));
    }
    let text = camstead_alerts::push::notice(&s.identity.hub_id, camstead_alerts::push::TEST, &auth.0.name, &now);
    let sent = s.notices.notice(std::slice::from_ref(&auth.0), &text).await;
    Ok(Json(serde_json::json!({ "sent": sent })))
}

/// The cameras this device sees, as its alert switches know them.
fn alert_cameras(s: &AppState, auth: &Authed) -> Vec<camstead_core::notify::CameraKinds> {
    s.cameras
        .list()
        .iter()
        .filter(|c| auth.1.covers(&c.id))
        .map(|c| s.cameras.alert_kinds(&c.id))
        .collect()
}

/// What this device hears about (any role: it's its own phone).
async fn get_notifications(State(s): State<AppState>, auth: Authed) -> Json<NotificationSettings> {
    let cameras = alert_cameras(&s, &auth);
    Json(camstead_core::notify::answer(&auth.0.notifications, &cameras, s.clock.now()))
}

async fn put_notifications(
    State(s): State<AppState>,
    auth: Authed,
    Body(body): Body<NotificationSettings>,
) -> ApiResult<Json<NotificationSettings>> {
    // Only cameras that exist and this device sees: anything else would
    // sit in its settings (and the cloud's copy) for nothing.
    let (cameras, now) = (alert_cameras(&s, &auth), s.clock.now());
    let new = camstead_core::notify::replace(&auth.0.notifications, &body, &cameras, now).map_err(ApiError::bad_request)?;
    save_notifications(&s, &auth, &new, &cameras, now)
}

/// An alert's "Snooze 1 hour": one camera, from now.
async fn post_snooze(
    State(s): State<AppState>,
    auth: Authed,
    Body(req): Body<camstead_core::api::SnoozeRequest>,
) -> ApiResult<Json<NotificationSettings>> {
    let (cameras, now) = (alert_cameras(&s, &auth), s.clock.now());
    if !cameras.iter().any(|c| c.id == req.camera_id) {
        return Err(ApiError::not_found("camera"));
    }
    let new =
        camstead_core::notify::snooze(&auth.0.notifications, &req.camera_id, req.minutes, &cameras, now).map_err(ApiError::bad_request)?;
    save_notifications(&s, &auth, &new, &cameras, now)
}

fn save_notifications(
    s: &AppState,
    auth: &Authed,
    new: &NotificationSettings,
    cameras: &[camstead_core::notify::CameraKinds],
    now: chrono::DateTime<chrono::Utc>,
) -> ApiResult<Json<NotificationSettings>> {
    s.store.set_device_notifications(&auth.0.id, new)?;
    // The cloud filters the alerts cameras post while no hub runs.
    s.cloud_alerts.changed();
    Ok(Json(camstead_core::notify::answer(new, cameras, now)))
}

// ---------------------------------------------------------------- websocket

async fn ws(State(s): State<AppState>, headers: HeaderMap, auth: Authed, upgrade: WebSocketUpgrade) -> Response {
    let via_protocol = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.split(',')
                .map(str::trim)
                .find(|p| p.starts_with("camstead.bearer."))
                .map(str::to_string)
        });
    let upgrade = match via_protocol {
        Some(p) => upgrade.protocols([p]),
        None => upgrade,
    };
    let device = auth.0.id.clone();
    upgrade.on_upgrade(move |socket| ws_session(s, socket, device))
}

/// Live updates for one device, each passed through its current grant
/// (`crate::access`). The socket closes when the device is removed.
async fn ws_session(s: AppState, mut socket: WebSocket, device: String) {
    let mut rx = s.ws.subscribe();
    let Some(mut grant) = crate::access::LiveGrant::open(&s, &device) else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    let mut ping = tokio::time::interval(Duration::from_secs(30));
    ping.tick().await;
    loop {
        tokio::select! {
            msg = rx.recv() => {
                let msg = match msg {
                    Ok(m) => m,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        warn!(device, n, "websocket client lagged; it will refetch");
                        break; // client reconnects and refetches
                    }
                    Err(_) => break,
                };
                let msg = match grant.view(&msg) {
                    Ok(Some(m)) => m,
                    Ok(None) => continue,
                    Err(_) => break,
                };
                let Ok(text) = serde_json::to_string(&msg) else { continue };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            gone = grant.changed() => if gone.is_err() {
                // Removed: close, so the app's next request gets 401.
                let _ = socket.send(Message::Close(None)).await;
                break;
            },
            _ = ping.tick() => {
                let text = serde_json::to_string(&WsMessage::Ping).unwrap_or_default();
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            }
        }
    }
}
