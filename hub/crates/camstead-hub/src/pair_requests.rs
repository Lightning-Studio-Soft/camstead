//! Access requests (ADR 0107, `contracts/hub-api.md` "Pairing"): once a hub
//! has an owner, a phone that scans its console code (the first-run QR,
//! `camstead-hub pair`, the app's own hub) asks to join instead of coming in
//! as a member who sees every camera. An owner or admin approves it, with
//! the role, scope, guest hours and permissions an invite would give, or
//! denies it. The asking phone waits with its own token, which becomes its
//! device token once approved; away from home it asks through the
//! rendezvous (`crate::remote`).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_core::api::*;
use camstead_store::{CodeGrant, DeviceRecord, PairRequestRecord, PairRequestStart};
use chrono::Duration;
use serde::Deserialize;
use tracing::{info, warn};

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::error::{ApiError, ApiResult};
use crate::pairing;
use crate::people;
use crate::state::AppState;

/// How long a request waits for an answer.
pub const PENDING_FOR: Duration = Duration::hours(24);
/// How long an answered or expired request stays readable for its phone.
pub const KEPT_FOR: Duration = Duration::hours(24);
/// At most this many pending on a hub (`429`).
pub const MAX_PENDING: u32 = 5;
/// A console code starts at most this many requests (it isn't used up).
pub const PER_CODE: u32 = 5;
/// The longest long poll (`?wait=`), in seconds.
const MAX_WAIT_SECS: u64 = 25;

/// `403 approval_needed`: a console code on a hub with an owner, from an
/// app that can't ask (no `requests`).
pub fn approval_needed() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "approval_needed",
        "this hub has an owner: they invite you, or approve you from a newer app",
    )
}

fn too_many() -> ApiError {
    ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "too many requests are waiting for an answer",
    )
}

fn closed() -> ApiError {
    ApiError::conflict("request_closed", "the request was answered, cancelled or expired")
}

/// Lowercase hex SHA-256, as `tokenHash` must be.
pub fn valid_token_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_public_key(k: &str) -> bool {
    URL_SAFE_NO_PAD.decode(k.trim_end_matches('=')).is_ok_and(|b| b.len() == 32)
}

pub fn info(r: &PairRequestRecord) -> PairRequestInfo {
    PairRequestInfo {
        id: r.id.clone(),
        device_name: r.device_name.clone(),
        platform: r.platform,
        requested_at: r.requested_at,
        expires_at: r.expires_at,
        away: r.away,
    }
}

/// What the asking phone reads at `now`.
pub fn status(r: &PairRequestRecord, now: &chrono::DateTime<chrono::Utc>) -> PairRequestStatus {
    let state = r.state_at(now);
    let approved = state == PairRequestState::Approved;
    PairRequestStatus {
        state,
        role: r.role.filter(|_| approved),
        device_id: r.device_id.clone().filter(|_| approved),
    }
}

fn closed_message(id: &str, state: PairRequestState) -> WsMessage {
    WsMessage::PairRequestClosed {
        request_id: id.to_string(),
        state,
    }
}

/// Start a request with the console code `code_hash` (checked by the
/// caller to be one, on a hub that has an owner). `away`: through the
/// rendezvous. Owners and admins hear of it on their sockets and by push.
pub fn start(
    s: &AppState,
    code_hash: &str,
    device_name: &str,
    platform: Platform,
    public_key: &str,
    token_hash: &str,
    away: bool,
) -> ApiResult<PairRequested> {
    if !valid_token_hash(token_hash) {
        return Err(ApiError::bad_request("tokenHash is 64 lowercase hex"));
    }
    if !valid_public_key(public_key) {
        return Err(ApiError::bad_request("publicKey is a 32-byte Ed25519 key, base64url"));
    }
    let now = s.clock.now();
    let name: String = device_name.trim().chars().take(48).collect();
    let record = PairRequestRecord {
        id: camstead_core::ids::new_id(),
        public_key: public_key.to_string(),
        device_name: if name.is_empty() { "Phone".into() } else { name },
        platform,
        away,
        requested_at: now,
        expires_at: now + PENDING_FOR,
        state: PairRequestState::Pending,
        closed_at: None,
        role: None,
        device_id: None,
    };
    let replaced = match s
        .store
        .insert_pair_request(code_hash, &record, token_hash, &now, PER_CODE, MAX_PENDING)?
    {
        PairRequestStart::Started { replaced } => replaced,
        PairRequestStart::CodeInvalid => return Err(people::pairing_code_invalid()),
        PairRequestStart::TooMany => {
            warn!("access request refused: {MAX_PENDING} are waiting");
            return Err(too_many());
        }
    };
    for id in &replaced {
        let _ = s.ws.send(closed_message(id, PairRequestState::Cancelled));
    }
    let _ = s.ws.send(WsMessage::PairRequest { request: info(&record) });
    s.access.pair_requests_changed();
    s.audit(
        Actor::Hub(&record.device_name),
        AuditAction::PairRequested,
        Some((&record.id, &record.device_name)),
        away.then_some("away"),
    );
    info!(request = %record.id, device = %record.device_name, away, "access request");
    notify(s, &record);
    Ok(PairRequested {
        request_id: record.id,
        expires_at: record.expires_at,
        hub: s.hub(),
    })
}

/// "Wants to join" to every owner and admin with push, as a rejoin's notice
/// goes (`push.md` → Notices).
fn notify(s: &AppState, r: &PairRequestRecord) {
    let managers: Vec<DeviceRecord> = match s.store.devices() {
        Ok(d) => d.into_iter().filter(|d| d.role.manages() && d.push.is_some()).collect(),
        Err(e) => return warn!("reading devices: {e}"),
    };
    if managers.is_empty() {
        return;
    }
    let text = camstead_alerts::push::notice(
        &s.identity.hub_id,
        camstead_alerts::push::PAIR_REQUEST,
        &r.device_name,
        &r.requested_at,
    );
    let notices = Arc::clone(&s.notices);
    tokio::spawn(async move {
        let sent = notices.notice(&managers, &text).await;
        info!(sent, "access request notice sent");
    });
}

/// Every check of the guests' tick: pending requests past their day
/// expire (owners and admins hear it), and requests closed a day ago go.
pub fn tend(s: &AppState) {
    let now = s.clock.now();
    match s.store.expire_pair_requests(&now) {
        Ok(ids) if !ids.is_empty() => {
            for id in &ids {
                let _ = s.ws.send(closed_message(id, PairRequestState::Expired));
            }
            s.access.pair_requests_changed();
            info!(count = ids.len(), "access requests expired");
        }
        Ok(_) => {}
        Err(e) => warn!("expiring access requests: {e}"),
    }
    if let Err(e) = s.store.prune_pair_requests(&(now - KEPT_FOR)) {
        warn!("pruning access requests: {e}");
    }
}

// ---------------------------------------------------------------- routes

/// `GET /v1/pair/requests` (owner, admin): the requests waiting.
pub async fn list(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<PairRequestList>> {
    auth.manages()?;
    let requests = s.store.pending_pair_requests(&s.clock.now())?.iter().map(info).collect();
    Ok(Json(PairRequestList { requests }))
}

#[derive(Debug, Deserialize)]
pub struct WaitQuery {
    /// Seconds to hold the answer while the request is pending (0 to 25).
    #[serde(default)]
    wait: Option<u64>,
}

/// The asking phone's own request, found with the token it made: `404`
/// for any other token, an unknown id, or one forgotten a day after it
/// closed.
fn own(s: &AppState, headers: &HeaderMap, id: &str) -> ApiResult<(PairRequestRecord, String)> {
    let token = crate::api::bearer(headers).ok_or_else(ApiError::unauthorized)?;
    let hash = pairing::hash_secret(&token);
    let r = s.store.pair_request_for(id, &hash)?.ok_or_else(|| ApiError::not_found("request"))?;
    Ok((r, hash))
}

/// `GET /v1/pair/requests/{id}?wait=25` (the asking phone, its own token
/// as Bearer): where it stands, held up to `wait` seconds while pending.
pub async fn get(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<WaitQuery>,
) -> ApiResult<Json<PairRequestStatus>> {
    let wait = std::time::Duration::from_secs(q.wait.unwrap_or(0).min(MAX_WAIT_SECS));
    let deadline = tokio::time::Instant::now() + wait;
    let mut changes = s.access.pair_request_updates();
    loop {
        changes.borrow_and_update();
        let (r, _) = own(&s, &headers, &id)?;
        let now = s.clock.now();
        let st = status(&r, &now);
        if st.state != PairRequestState::Pending || tokio::time::Instant::now() >= deadline {
            return Ok(Json(st));
        }
        // Wake at an answer, at the deadline, or when it expires.
        let left = (r.expires_at - now).to_std().unwrap_or_default();
        let until = deadline.min(tokio::time::Instant::now() + left);
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return Ok(Json(st)) },
            _ = tokio::time::sleep_until(until) => {}
        }
    }
}

/// `DELETE /v1/pair/requests/{id}` (the asking phone): it gives up.
pub async fn cancel(State(s): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let (_, hash) = own(&s, &headers, &id)?;
    if let Some(r) = s.store.cancel_pair_request(&id, &hash)?
        && r.state_at(&s.clock.now()) == PairRequestState::Pending
    {
        let _ = s.ws.send(closed_message(&id, PairRequestState::Cancelled));
        info!(request = %id, "access request cancelled");
    }
    s.access.pair_requests_changed();
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/pair/requests/{id}/approve` (owner, admin): let them in with
/// what an invite gives (`expiresInMinutes` doesn't apply). `201 Device`.
pub async fn approve(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(req): Body<InviteRequest>,
) -> ApiResult<(StatusCode, Json<Device>)> {
    auth.manages()?;
    if !auth.0.role.can_grant(req.role) {
        return Err(ApiError::forbidden());
    }
    let now = s.clock.now();
    let asked = s.store.pair_request(&id)?.ok_or_else(|| ApiError::not_found("request"))?;
    if asked.state_at(&now) != PairRequestState::Pending {
        return Err(closed());
    }
    let grant: CodeGrant = people::checked_grant(&s, req)?;
    let dev = people::new_device(&s, grant, &asked.device_name, asked.platform, Some(asked.public_key.clone()))?;
    if !s.store.approve_pair_request(&id, &now, &dev)? {
        return Err(closed());
    }
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::PairApproved,
        Some((&dev.id, &dev.name)),
        Some(dev.role.as_str()),
    );
    people::paired(&s, &dev);
    info!(request = %id, device = %dev.name, role = dev.role.as_str(), by = %auth.0.name, "access request approved");
    s.access_changed();
    let _ = s.ws.send(closed_message(&id, PairRequestState::Approved));
    s.access.pair_requests_changed();
    Ok((StatusCode::CREATED, Json(s.device_view(&dev, false, None))))
}

/// `POST /v1/pair/requests/{id}/deny` (owner, admin).
pub async fn deny(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<StatusCode> {
    auth.manages()?;
    let asked = s.store.pair_request(&id)?.ok_or_else(|| ApiError::not_found("request"))?;
    if !s.store.deny_pair_request(&id, &s.clock.now())? {
        return Err(closed());
    }
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::PairDenied,
        Some((&id, &asked.device_name)),
        None,
    );
    info!(request = %id, device = %asked.device_name, by = %auth.0.name, "access request denied");
    let _ = s.ws.send(closed_message(&id, PairRequestState::Denied));
    s.access.pair_requests_changed();
    Ok(StatusCode::NO_CONTENT)
}
