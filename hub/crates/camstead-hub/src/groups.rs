//! Camera groups (ADR 0009, `contracts/hub-api.md` "Camera groups"):
//! named sets of cameras in the owner's order. Sharing a group shares the
//! cameras added to it later, so every change here can change grants.

use std::collections::HashSet;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use camstead_core::api::{AuditAction, Group, GroupList, GroupOrder, GroupRequest};

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

const MAX_GROUPS: usize = 50;
const MAX_NAME_CHARS: usize = 32;

/// Owners and admins get every group; everyone else the groups with a
/// camera they see, cut down to those cameras.
pub async fn list(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<GroupList>> {
    auth.active()?;
    Ok(Json(GroupList {
        groups: auth.1.groups_view(s.store.groups()?),
    }))
}

/// A trimmed name (1–32 characters, unique ignoring case) and known
/// cameras, each once.
fn checked(s: &AppState, req: GroupRequest, groups: &[Group], except: Option<&str>) -> ApiResult<Group> {
    let name = req.name.trim().to_string();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(ApiError::bad_request("name must be 1-32 characters"));
    }
    let known: HashSet<String> = s.store.cameras()?.into_iter().map(|c| c.id).collect();
    let mut camera_ids: Vec<String> = Vec::new();
    for id in req.camera_ids {
        if !known.contains(&id) {
            return Err(ApiError::bad_request(format!("unknown camera {id}")));
        }
        if !camera_ids.contains(&id) {
            camera_ids.push(id);
        }
    }
    let lower = name.to_lowercase();
    if groups
        .iter()
        .any(|g| Some(g.id.as_str()) != except && g.name.to_lowercase() == lower)
    {
        return Err(ApiError::conflict("name_taken", "a group already has this name"));
    }
    Ok(Group {
        id: except.map(str::to_string).unwrap_or_else(camstead_core::ids::new_id),
        name,
        camera_ids,
    })
}

fn saved(s: &AppState, id: &str) -> ApiResult<Group> {
    s.store
        .groups()?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| ApiError::not_found("group"))
}

/// Every device hears its own view; live sessions on cameras that left a
/// device's scope close.
async fn changed(s: &AppState) {
    s.access_changed();
    s.announce_groups();
    s.enforce_access().await;
}

pub async fn create(State(s): State<AppState>, auth: Authed, Body(req): Body<GroupRequest>) -> ApiResult<(StatusCode, Json<Group>)> {
    auth.manages()?;
    let groups = s.store.groups()?;
    let group = checked(&s, req, &groups, None)?;
    if groups.len() >= MAX_GROUPS {
        return Err(ApiError::conflict("too_many_groups", "a hub has at most 50 groups"));
    }
    s.store.insert_group(&group, &s.clock.now())?;
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::GroupCreated,
        Some((&group.id, &group.name)),
        None,
    );
    changed(&s).await;
    Ok((StatusCode::CREATED, Json(saved(&s, &group.id)?)))
}

/// Replaces the name and the cameras.
pub async fn update(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<GroupRequest>,
) -> ApiResult<Json<Group>> {
    auth.manages()?;
    let groups = s.store.groups()?;
    if !groups.iter().any(|g| g.id == id) {
        return Err(ApiError::not_found("group"));
    }
    let group = checked(&s, req, &groups, Some(&id))?;
    if !s.store.update_group(&group)? {
        return Err(ApiError::not_found("group"));
    }
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::GroupChanged,
        Some((&group.id, &group.name)),
        None,
    );
    changed(&s).await;
    Ok(Json(saved(&s, &id)?))
}

/// Scopes that named the group lose it.
pub async fn remove(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    auth.manages()?;
    let name = s
        .store
        .groups()?
        .into_iter()
        .find(|g| g.id == id)
        .map(|g| g.name)
        .ok_or_else(|| ApiError::not_found("group"))?;
    if !s.store.delete_group(&id)? {
        return Err(ApiError::not_found("group"));
    }
    s.store.drop_from_scopes(std::slice::from_ref(&id), &[])?;
    s.audit(Actor::Device(&auth.0), AuditAction::GroupDeleted, Some((&id, &name)), None);
    changed(&s).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Every group id exactly once, in the new order.
pub async fn reorder(State(s): State<AppState>, auth: Authed, Body(req): Body<GroupOrder>) -> ApiResult<Json<GroupList>> {
    auth.manages()?;
    let ids: HashSet<String> = s.store.groups()?.into_iter().map(|g| g.id).collect();
    let given: HashSet<&String> = req.ids.iter().collect();
    if req.ids.len() != ids.len() || given.len() != ids.len() || !req.ids.iter().all(|i| ids.contains(i)) {
        return Err(ApiError::bad_request("ids must name every group exactly once"));
    }
    s.store.set_group_order(&req.ids)?;
    s.announce_groups();
    Ok(Json(GroupList { groups: s.store.groups()? }))
}
