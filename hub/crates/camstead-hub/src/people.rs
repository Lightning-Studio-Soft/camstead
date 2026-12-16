//! People (ADR 0009): pairing, invites, roles, scopes and guests
//! (`contracts/hub-api.md`, "Pairing" and "People").

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use camstead_core::access::validate_guest;
use camstead_core::api::*;
use camstead_store::{CodeGrant, DeviceRecord};
use chrono::Duration;
use tracing::{info, warn};

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::error::{ApiError, ApiResult};
use crate::pairing::{self, PairLink};
use crate::state::AppState;

/// How long an invite may last (10 minutes to 7 days), and the default.
const INVITE_MINUTES: std::ops::RangeInclusive<u32> = 10..=10_080;
const INVITE_DEFAULT_MINUTES: u32 = 1440;

pub fn pairing_code_invalid() -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        "pairing_code_invalid",
        "pairing code is unknown, used or expired",
    )
}

/// A new single-use pairing link that gives `grant` for `ttl`.
pub fn new_code(s: &AppState, created_by: Option<&str>, grant: &CodeGrant, ttl: Duration) -> ApiResult<PairingCode> {
    let code = pairing::random_secret();
    let expires_at = s.clock.now() + ttl;
    s.store
        .insert_invite(&pairing::hash_secret(&code), created_by, &expires_at, grant)?;
    let (lan, vpn) = (s.reach.lan_addresses(), s.reach.vpn_addresses());
    let name = s.hub_name();
    let helper = s.reach.helper_url();
    let uri = PairLink {
        hub_id: &s.identity.hub_id,
        hub_name: &name,
        lan: &lan,
        vpn: &vpn,
        fingerprint: &s.identity.cert_fingerprint,
        code: &code,
        public_key: &s.identity.public_key,
        helper: helper.as_deref(),
    }
    .uri();
    Ok(PairingCode { uri, expires_at })
}

/// The device a code (or an approved access request) gives, not stored
/// yet: the code's role, scope and guest access. The first device on a hub
/// is always its owner. A console code (no role) gives nothing more once
/// the hub has an owner: that's an access request (ADR 0107).
pub fn new_device(s: &AppState, grant: CodeGrant, name: &str, platform: Platform, public_key: Option<String>) -> ApiResult<DeviceRecord> {
    let now = s.clock.now();
    let full = (Permissions::FULL, CameraPermissions::default());
    let limits = (grant.permissions, grant.camera_permissions);
    let (role, scope, guest, (permissions, camera_permissions)) = match grant.role {
        _ if s.store.device_count()? == 0 => (Role::Owner, Scope::everything(), None, full),
        None => return Err(crate::pair_requests::approval_needed()),
        Some(role) if role.manages() => (role, Scope::everything(), None, full),
        Some(Role::Guest) => (Role::Guest, grant.scope.normalized(), grant.guest, limits),
        Some(role) => (role, grant.scope.normalized(), None, limits),
    };
    let name: String = name.trim().chars().take(48).collect();
    Ok(DeviceRecord {
        id: camstead_core::ids::new_id(),
        name: if name.is_empty() { "Phone".into() } else { name },
        platform,
        role,
        public_key,
        push: None,
        paired_at: now,
        last_seen_at: Some(now),
        scope,
        guest,
        notifications: Default::default(),
        permissions,
        camera_permissions,
    })
}

/// A device was added: the activity log.
pub fn paired(s: &AppState, dev: &DeviceRecord) {
    s.audit(Actor::Device(dev), AuditAction::Paired, None, Some(dev.role.as_str()));
    info!(device = %dev.name, role = dev.role.as_str(), "device paired");
}

/// Add a device that used up a code, with the code's role, scope and guest
/// access. An owner code (`camstead-hub pair --owner`: shell access counts
/// as owner) on a hub that has one makes this device the owner and the old
/// owner an admin, as a rejoin does.
pub fn pair_device(
    s: &AppState,
    grant: CodeGrant,
    name: &str,
    platform: Platform,
    public_key: Option<String>,
    token_hash: &str,
) -> ApiResult<DeviceRecord> {
    let dev = new_device(s, grant, name, platform, public_key)?;
    if dev.role == Role::Owner && s.store.device_count()? > 0 {
        let demoted = s.store.rejoin_owner(&dev, token_hash)?;
        paired(s, &dev);
        for id in &demoted {
            let name = s.store.device(id)?.map(|d| d.name).unwrap_or_default();
            s.audit(
                Actor::Device(&dev),
                AuditAction::RoleChanged,
                Some((id, &name)),
                Some(Role::Admin.as_str()),
            );
        }
        info!(device = %dev.name, demoted = demoted.len(), "paired as owner with the hub's shell");
        s.access_changed();
        for id in &demoted {
            s.announce_access(id);
        }
        return Ok(dev);
    }
    s.store.insert_device(&dev, token_hash)?;
    paired(s, &dev);
    Ok(dev)
}

/// `POST /v1/pair`: `200 PairResponse` with an invite, an owner code, or
/// any code on a fresh hub; `202 PairRequested` with a console code once
/// the hub has an owner (ADR 0107), or `403 approval_needed` from an app
/// that can't ask. The code stays for the next phone then.
pub async fn pair(State(s): State<AppState>, Body(req): Body<PairRequest>) -> ApiResult<Response> {
    let now = s.clock.now();
    let code_hash = pairing::hash_secret(&req.code);
    let grant = s.store.peek_pairing_code(&code_hash, &now)?.ok_or_else(pairing_code_invalid)?;
    if grant.role.is_none() && s.store.device_count()? > 0 {
        if req.requests.unwrap_or(0) < 1 {
            return Err(crate::pair_requests::approval_needed());
        }
        let (Some(public_key), Some(token_hash)) = (req.public_key.as_deref(), req.token_hash.as_deref()) else {
            return Err(ApiError::bad_request("an access request needs publicKey and tokenHash"));
        };
        let requested = crate::pair_requests::start(&s, &code_hash, &req.device_name, req.platform, public_key, token_hash, false)?;
        return Ok((StatusCode::ACCEPTED, Json(requested)).into_response());
    }
    let grant = s.store.take_pairing_code(&code_hash, &now)?.ok_or_else(pairing_code_invalid)?;
    let token = pairing::random_secret();
    let dev = pair_device(
        &s,
        grant,
        &req.device_name,
        req.platform,
        req.public_key,
        &pairing::hash_secret(&token),
    )?;
    Ok(Json(PairResponse {
        device_id: dev.id,
        token,
        role: dev.role,
        hub: s.hub(),
    })
    .into_response())
}

/// A 10-minute link for a member who sees every camera (what a console
/// code gave a second phone before ADR 0107).
pub fn member_code(s: &AppState, created_by: Option<&str>) -> ApiResult<PairingCode> {
    let grant = CodeGrant {
        role: Some(Role::Member),
        ..CodeGrant::default()
    };
    new_code(s, created_by, &grant, pairing::CODE_TTL)
}

/// Kept for older apps: a 10-minute link for a member who sees every camera.
pub async fn create_pairing_code(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<PairingCode>> {
    auth.manages()?;
    let code = member_code(&s, Some(&auth.0.id))?;
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::InviteCreated,
        None,
        Some(Role::Member.as_str()),
    );
    Ok(Json(code))
}

/// The scope and guest access a role gets: everything for owners and
/// admins; known groups and cameras; guest access required (and valid) for
/// guests, dropped for everyone else.
fn checked_access(s: &AppState, role: Role, scope: Scope, guest: Option<GuestAccess>) -> ApiResult<(Scope, Option<GuestAccess>)> {
    let scope = if role.manages() { Scope::everything() } else { scope.normalized() };
    if !scope.all {
        let groups: HashSet<String> = s.store.groups()?.into_iter().map(|g| g.id).collect();
        let cameras: HashSet<String> = s.store.cameras()?.into_iter().map(|c| c.id).collect();
        if let Some(g) = scope.groups.iter().find(|g| !groups.contains(*g)) {
            return Err(ApiError::bad_request(format!("unknown group {g}")));
        }
        if let Some(c) = scope.cameras.iter().find(|c| !cameras.contains(*c)) {
            return Err(ApiError::bad_request(format!("unknown camera {c}")));
        }
    }
    let guest = if role == Role::Guest {
        let g = guest.ok_or_else(|| ApiError::bad_request("guests need guest access (an end date)"))?;
        validate_guest(&g, s.clock.now()).map_err(ApiError::bad_request)?;
        Some(g)
    } else {
        None
    };
    Ok((scope, guest))
}

/// Live view and history for `role` (ADR 0042): both for owners and admins,
/// at least one for everyone else.
fn checked_permissions(role: Role, p: Permissions) -> ApiResult<Permissions> {
    if role.manages() {
        return Ok(Permissions::FULL);
    }
    p.validate().map_err(ApiError::bad_request)?;
    Ok(p)
}

/// Each camera's own live view and history (ADR 0046): none for owners and
/// admins; at least one on per camera. Entries that say what `default`
/// says, or name a camera outside `scope`, are left out. An unknown camera
/// is `400` when the request named it (`strict`); one kept from before is
/// dropped.
fn checked_camera_permissions(
    s: &AppState,
    role: Role,
    scope: &Scope,
    default: Permissions,
    cameras: CameraPermissions,
    strict: bool,
) -> ApiResult<CameraPermissions> {
    if role.manages() || cameras.is_empty() {
        return Ok(CameraPermissions::default());
    }
    cameras.validate().map_err(ApiError::bad_request)?;
    let known: HashSet<String> = s.store.cameras()?.into_iter().map(|c| c.id).collect();
    if strict && let Some(c) = cameras.0.keys().find(|c| !known.contains(*c)) {
        return Err(ApiError::bad_request(format!("unknown camera {c}")));
    }
    let groups = if scope.all || scope.groups.is_empty() {
        Vec::new()
    } else {
        s.store.groups()?
    };
    let covered = |c: &str| {
        known.contains(c)
            && (scope.all
                || scope.cameras.iter().any(|x| x == c)
                || groups
                    .iter()
                    .any(|g| scope.groups.contains(&g.id) && g.camera_ids.iter().any(|x| x == c)))
    };
    Ok(cameras.normalized(default, covered))
}

/// A one-time link that gives its role, scope and guest access.
pub async fn create_invite(State(s): State<AppState>, auth: Authed, Body(req): Body<InviteRequest>) -> ApiResult<Json<PairingCode>> {
    auth.manages()?;
    if !auth.0.role.can_grant(req.role) {
        return Err(ApiError::forbidden());
    }
    let minutes = req.expires_in_minutes.unwrap_or(INVITE_DEFAULT_MINUTES);
    if !INVITE_MINUTES.contains(&minutes) {
        return Err(ApiError::bad_request("expiresInMinutes is 10 to 10080"));
    }
    let role = req.role;
    let grant = checked_grant(&s, req)?;
    let code = new_code(&s, Some(&auth.0.id), &grant, Duration::minutes(minutes as i64))?;
    s.audit(Actor::Device(&auth.0), AuditAction::InviteCreated, None, Some(role.as_str()));
    info!(by = %auth.0.name, role = role.as_str(), minutes, "invite created");
    Ok(Json(code))
}

/// What an invite (or an approval, ADR 0107) gives, checked: known groups
/// and cameras, guests' hours, live view and history. The caller checked
/// `can_grant`.
pub fn checked_grant(s: &AppState, req: InviteRequest) -> ApiResult<CodeGrant> {
    let (scope, guest) = checked_access(s, req.role, req.scope, req.guest)?;
    let permissions = checked_permissions(req.role, req.permissions)?;
    let camera_permissions = checked_camera_permissions(s, req.role, &scope, permissions, req.camera_permissions, true)?;
    Ok(CodeGrant {
        role: Some(req.role),
        scope,
        guest,
        permissions,
        camera_permissions,
    })
}

fn presence_of(s: &AppState, id: &str) -> Option<DevicePresence> {
    s.presences().into_iter().find(|(d, _)| d == id).map(|(_, p)| p)
}

/// Owners and admins get every device; everyone else only their own.
pub async fn list_devices(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<DeviceList>> {
    let mut presence: HashMap<_, _> = s.presences().into_iter().collect();
    let devices = s
        .store
        .devices()?
        .into_iter()
        .filter(|d| auth.0.role.manages() || d.id == auth.0.id)
        .map(|d| {
            let p = presence.remove(&d.id);
            s.device_view(&d, d.id == auth.0.id, p)
        })
        .collect();
    Ok(Json(DeviceList { devices }))
}

/// The calling device: its role, scope and access (also outside a guest's
/// hours).
pub async fn current_device(State(s): State<AppState>, auth: Authed) -> Json<Device> {
    Json(s.device_view(&auth.0, true, presence_of(&s, &auth.0.id)))
}

/// After a device's role, scope or guest access changed: close what it no
/// longer sees, let its sockets recompute, and tell it.
async fn applied(s: &AppState, ids: &[&str], role_changed: bool) {
    s.access_changed();
    s.enforce_access().await;
    for id in ids {
        s.announce_access(id);
    }
    // Presence counts only for owners, admins and members.
    if role_changed && let Err(e) = s.apply_automation(None) {
        warn!("mode automation: {e}");
    }
}

/// Change someone's role, scope or guest access, or hand over ownership.
pub async fn patch_device(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(patch): Body<DeviceAccessPatch>,
) -> ApiResult<Json<Device>> {
    auth.manages()?;
    if id == auth.0.id {
        return Err(ApiError::forbidden());
    }
    let target = s.store.device(&id)?.ok_or_else(|| ApiError::not_found("device"))?;
    // Admins edit members, viewers and guests (owners anyone but themselves).
    if !auth.0.role.can_grant(target.role) {
        return Err(ApiError::forbidden());
    }
    let role = patch.role.unwrap_or(target.role);

    if role == Role::Owner {
        auth.owner()?;
        if !s.store.hand_over(&auth.0.id, &id)? {
            return Err(ApiError::conflict("owner_changed", "the hub's owner changed; reload"));
        }
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::RoleChanged,
            Some((&id, &target.name)),
            Some(Role::Owner.as_str()),
        );
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::RoleChanged,
            Some((&auth.0.id, &auth.0.name)),
            Some(Role::Admin.as_str()),
        );
        info!(from = %auth.0.name, to = %target.name, "ownership handed over");
        applied(&s, &[&id, &auth.0.id], true).await;
        let now = s.store.device(&id)?.ok_or_else(|| ApiError::not_found("device"))?;
        return Ok(Json(s.device_view(&now, false, presence_of(&s, &id))));
    }

    if !auth.0.role.can_grant(role) {
        return Err(ApiError::forbidden());
    }
    let scope = patch.scope.unwrap_or_else(|| target.scope.clone());
    let guest = patch.guest.or_else(|| target.guest.clone().filter(|_| target.role == Role::Guest));
    let (scope, guest) = checked_access(&s, role, scope, guest)?;
    // Absent: what it had (an admin made member again keeps no limits it
    // didn't have before).
    let permissions = checked_permissions(role, patch.permissions.unwrap_or(target.permissions))?;
    // Per camera (ADR 0046): replaced when the patch names them; an older
    // app's `permissions` alone is for every camera; else what it had.
    let (camera_permissions, strict) = match (patch.camera_permissions, patch.permissions) {
        (Some(c), _) => (c, true),
        (None, Some(_)) => (CameraPermissions::default(), true),
        (None, None) => (target.camera_permissions.clone(), false),
    };
    let camera_permissions = checked_camera_permissions(&s, role, &scope, permissions, camera_permissions, strict)?;
    let old_scope = if target.role.manages() {
        Scope::everything()
    } else {
        target.scope.clone()
    };
    let old_guest = target.guest.clone().filter(|_| target.role == Role::Guest);
    let old_permissions = crate::access::effective_permissions(&target);
    let old_camera_permissions = crate::access::effective_camera_permissions(&target);
    let role_changed = role != target.role;
    let access_changed =
        scope != old_scope || guest != old_guest || permissions != old_permissions || camera_permissions != old_camera_permissions;
    if role_changed || access_changed {
        s.store
            .set_device_access(&id, role, &scope, guest.as_ref(), &permissions, &camera_permissions)?;
        if role_changed {
            s.audit(
                Actor::Device(&auth.0),
                AuditAction::RoleChanged,
                Some((&id, &target.name)),
                Some(role.as_str()),
            );
        }
        if access_changed {
            let detail = if scope.all { "all" } else { "some" };
            s.audit(
                Actor::Device(&auth.0),
                AuditAction::AccessChanged,
                Some((&id, &target.name)),
                Some(detail),
            );
        }
        info!(
            device = %target.name,
            role = role.as_str(),
            all = scope.all,
            cameras_of_their_own = camera_permissions.0.len(),
            by = %auth.0.name,
            "access changed"
        );
        applied(&s, &[&id], role_changed).await;
    }
    let now = s.store.device(&id)?.ok_or_else(|| ApiError::not_found("device"))?;
    Ok(Json(s.device_view(&now, false, presence_of(&s, &id))))
}

/// Owners remove anyone but themselves, admins members, viewers and
/// guests; every device may remove itself, except an owner who isn't alone.
pub async fn delete_device(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    if id == auth.0.id {
        if auth.0.role == Role::Owner && s.store.device_count()? > 1 {
            return Err(ApiError::conflict(
                "owner_must_hand_over",
                "hand the hub to someone else before removing the owner",
            ));
        }
    } else {
        auth.manages()?;
        let target = s.store.device(&id)?.ok_or_else(|| ApiError::not_found("device"))?;
        if !auth.0.role.can_grant(target.role) {
            return Err(ApiError::forbidden());
        }
    }
    if !s.remove_device(&id, Actor::Device(&auth.0)).await? {
        return Err(ApiError::not_found("device"));
    }
    Ok(StatusCode::NO_CONTENT)
}
