//! §3 camera claims and "Ask to join" (`contracts/homes.md`, ADR 0014 §5).
//!
//! A camera is known only by the salted hash its hub computes. The hub's
//! account claims it when it's added; another account's hub gets
//! `elsewhere` and an ask ticket, or, having proved a factory reset
//! (`reset`, ADR 0028), takes the claim over and the previous owner is
//! emailed. Approving a join request is the owner's hub's job: it reads the
//! request, makes an invite and leaves it sealed to the asker's key.

use camstead_domain::homes::{
    ClaimRequest, ClaimResult, ClaimState, HubJoinRequest, IncomingJoinRequest, JoinInviteUpload,
    JoinRequestCreate, JoinRequests, JoinState, OutgoingJoinRequest,
};
use camstead_platform::Response;
use camstead_platform::body::{json, json_status};
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::new_ulid;
use camstead_platform::router::no_content;
use chrono::Duration;
use http::StatusCode;

use crate::mail::HomeEmail;
use crate::placeholders::is_placeholder;
use crate::store::{Claim, JoinRecord};
use crate::{C, HomesState, is_b64, name, tokens};

/// How long a join request (and the invite it may carry) lasts.
pub const JOIN_DAYS: i64 = 7;

const MONTH_SECS: i64 = 30 * 86_400;

fn camera_hash(raw: &str) -> Result<String, ApiError> {
    if raw.len() != 43 || !is_b64(raw, 32) {
        return Err(ApiError::bad_request("Invalid camera"));
    }
    Ok(raw.to_string())
}

/// `POST /v1/homes/claims` (hub-signed).
pub async fn claim(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let req: ClaimRequest = ctx.json()?;
    let camera = camera_hash(&req.camera)?;
    let camera_name = name(&req.camera_name, 100, "Camera")?;
    // A serial many cameras report (`0`, `unknown`, ...) names no camera: a
    // hub without the rule asks anyway; nothing is stored, nobody is refused.
    if is_placeholder(&camera) {
        return json(&ClaimResult {
            state: ClaimState::Unclaimed,
            ask: None,
        });
    }
    let owner = st.store.link(&hub_id).await?.map(|l| l.account_id);
    let now = st.now();
    let mine = |account: &str| Claim {
        camera: camera.clone(),
        account_id: account.to_string(),
        hub_id: hub_id.clone(),
        camera_name: camera_name.clone(),
        claimed_at: now,
    };
    let mut may_take_over = None;
    // A race with another hub retries with what's there now.
    for _ in 0..3 {
        let current = st.store.claim(&camera).await?;
        let state = match (&current, &owner) {
            (None, None) => ClaimState::Unclaimed,
            (None, Some(account)) => {
                if !st.store.swap_claim(&mine(account), None).await? {
                    continue;
                }
                ClaimState::Claimed
            }
            (Some(c), Some(account)) if &c.account_id == account => {
                let mut kept = mine(account);
                kept.claimed_at = c.claimed_at;
                if !st.store.swap_claim(&kept, Some(account)).await? {
                    continue;
                }
                ClaimState::Claimed
            }
            // The same hub: the claim follows the hub (re-linked, or unlinked).
            (Some(c), _) if c.hub_id == hub_id => {
                let moved = match &owner {
                    Some(account) => {
                        st.store
                            .swap_claim(&mine(account), Some(&c.account_id))
                            .await?
                    }
                    None => st.store.release_claim(&camera, &c.account_id).await?,
                };
                if !moved {
                    continue;
                }
                if owner.is_some() {
                    ClaimState::Claimed
                } else {
                    ClaimState::Unclaimed
                }
            }
            // A hub with no account adds the camera it reset; the claim
            // stays as it is (it has nobody to move to).
            (Some(_), None) if req.reset => ClaimState::Unclaimed,
            (Some(c), Some(account))
                if req.reset
                    && match may_take_over {
                        Some(yes) => yes,
                        None => {
                            let yes = take_over_allowed(st, account, &hub_id, &camera).await?;
                            may_take_over = Some(yes);
                            yes
                        }
                    } =>
            {
                if !st
                    .store
                    .swap_claim(&mine(account), Some(&c.account_id))
                    .await?
                {
                    continue;
                }
                tracing::info!(hub = %hub_id, "camera taken over after a factory reset");
                tell_previous_owner(st, c).await;
                ClaimState::TakenOver
            }
            (Some(_), _) => {
                let ask =
                    tokens::ask_ticket(&st.keys, &camera, &hub_id, &camera_name, now.timestamp())?;
                tracing::info!(hub = %hub_id, "camera claimed elsewhere");
                return json(&ClaimResult {
                    state: ClaimState::Elsewhere,
                    ask: Some(ask),
                });
            }
        };
        return json(&ClaimResult { state, ask: None });
    }
    Err(ApiError::conflict())
}

/// Whether this take-over is within the limits (`contracts/homes.md` §3):
/// a home's second-hand cameras are, the same camera over and over isn't.
/// Past them the answer is `elsewhere`, as for a camera that wasn't reset.
async fn take_over_allowed(
    st: &HomesState,
    account: &str,
    hub_id: &str,
    camera: &str,
) -> Result<bool, ApiError> {
    let now = st.now().timestamp();
    let l = &st.limits;
    for (scope, key, limit, window) in [
        ("takeover_acct_day", account, l.take_overs_per_day, 86_400),
        ("takeover_hub_day", hub_id, l.take_overs_per_day, 86_400),
        (
            "takeover_acct_month",
            account,
            l.take_overs_per_month,
            MONTH_SECS,
        ),
        (
            "takeover_hub_month",
            hub_id,
            l.take_overs_per_month,
            MONTH_SECS,
        ),
        (
            "takeover_cam_month",
            camera,
            l.take_overs_per_camera_month,
            MONTH_SECS,
        ),
    ] {
        match st.rate.hit(scope, key, limit, window, now).await {
            Ok(()) => {}
            Err(e) if e.code == ErrorCode::RateLimited => {
                tracing::warn!(hub = %hub_id, scope, "camera take-over refused: too many");
                return Ok(false);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

/// The previous owner learns their camera left (best effort: a failed
/// email never undoes the take-over).
async fn tell_previous_owner(st: &HomesState, previous: &Claim) {
    let email = HomeEmail::TakenOver {
        camera_name: previous.camera_name.clone(),
    };
    match st.accounts.email(&previous.account_id).await {
        Ok(Some(to)) => {
            if let Err(e) = st.mail.send(&to, &email, "en").await {
                tracing::warn!(error = %e.message, "take-over email not sent");
            }
        }
        Ok(None) => tracing::info!("take-over: the previous owner has no email"),
        Err(e) => tracing::warn!(error = %e.message, "take-over: no email lookup"),
    }
}

/// `DELETE /v1/homes/claims/{hash}` (hub-signed): released if this hub or
/// its account holds it. Always `204`.
pub async fn release(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let Ok(camera) = camera_hash(ctx.param("hash")?) else {
        return no_content();
    };
    if let Some(c) = st.store.claim(&camera).await? {
        let owner = st.store.link(&hub_id).await?.map(|l| l.account_id);
        if c.hub_id == hub_id || owner.as_deref() == Some(c.account_id.as_str()) {
            st.store.release_claim(&camera, &c.account_id).await?;
            tracing::info!(hub = %hub_id, "camera released");
        }
    }
    no_content()
}

fn outgoing(j: &JoinRecord, now: chrono::DateTime<chrono::Utc>) -> OutgoingJoinRequest {
    OutgoingJoinRequest {
        id: j.id.clone(),
        state: j.state_at(now),
        camera_name: j.asker_camera_name.clone(),
        created_at: j.created_at,
        expires_at: j.expires_at,
        invite: j
            .invite
            .clone()
            .filter(|_| j.state_at(now) == JoinState::Approved),
    }
}

/// `POST /v1/me/join-requests` (signed in): ask the camera's owner.
pub async fn ask(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let now = st.now();
    let req: JoinRequestCreate = ctx.json()?;
    let ask = tokens::read_ask_ticket(&st.keys, &req.ask, now.timestamp())?;
    if !is_b64(&req.public_key, 32) {
        return Err(ApiError::bad_request("Invalid publicKey"));
    }
    let device_name = name(&req.device_name, 64, "Phone")?;
    // Released meanwhile: nothing to ask, it can just be added. A claim stored
    // under a placeholder's hash (before the rule) is no claim.
    let claim = st
        .store
        .claim(&ask.sub)
        .await?
        .filter(|_| !is_placeholder(&ask.sub))
        .ok_or_else(ApiError::not_found)?;
    if claim.account_id == me.user_id {
        return Err(ApiError::with_message(
            camstead_platform::ErrorCode::Conflict,
            "This camera is already yours",
        ));
    }
    let mine = st.store.joins_of(&me.user_id).await?;
    let pending: Vec<&JoinRecord> = mine
        .iter()
        .filter(|j| j.asker_account == me.user_id && j.state_at(now) == JoinState::Pending)
        .collect();
    // Asking twice for the same camera is the same request (one email).
    if let Some(same) = pending.iter().find(|j| j.camera == claim.camera) {
        return json_status(StatusCode::CREATED, &outgoing(same, now));
    }
    if pending.len() >= st.limits.pending_joins {
        return Err(ApiError::rate_limited(3600));
    }
    let secs = now.timestamp();
    st.rate
        .hit("join_ask_ip", ctx.source_ip(), 10, 3600, secs)
        .await?;
    st.rate
        .hit("join_ask_user", &me.user_id, 10, 3600, secs)
        .await?;
    st.rate
        .hit("join_ask_cam", &claim.camera, 5, 3600, secs)
        .await?;
    let join = JoinRecord {
        id: new_ulid().to_ascii_lowercase(),
        camera: claim.camera.clone(),
        owner_account: claim.account_id.clone(),
        owner_hub: claim.hub_id.clone(),
        owner_camera_name: claim.camera_name.clone(),
        asker_account: me.user_id.clone(),
        asker_camera_name: name(&ask.cam, 100, "Camera")?,
        public_key: req.public_key.trim().to_string(),
        device_name,
        state: JoinState::Pending,
        created_at: now,
        expires_at: now + Duration::days(JOIN_DAYS),
        invite: None,
    };
    st.store.put_join(&join).await?;
    tracing::info!(join = %join.id, "join request made");
    let email = HomeEmail::JoinRequested {
        camera_name: claim.camera_name.clone(),
    };
    match st.accounts.email(&claim.account_id).await {
        Ok(Some(to)) => {
            if let Err(e) = st.mail.send(&to, &email, "en").await {
                tracing::warn!(error = %e.message, "join request email not sent");
            }
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e.message, "join request: no email lookup"),
    }
    json_status(StatusCode::CREATED, &outgoing(&join, now))
}

/// `GET /v1/me/join-requests` (signed in): received and made, newest first.
pub async fn list(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let now = st.now();
    let mut all = st.store.joins_of(&me.user_id).await?;
    // A week after they expire, requests go.
    for j in all
        .iter()
        .filter(|j| j.expires_at + Duration::days(JOIN_DAYS) <= now)
    {
        st.store.delete_join(&j.id).await?;
    }
    all.retain(|j| j.expires_at + Duration::days(JOIN_DAYS) > now);
    all.sort_by_key(|a| std::cmp::Reverse(a.created_at));
    let mut incoming = Vec::new();
    for j in all.iter().filter(|j| j.owner_account == me.user_id) {
        incoming.push(IncomingJoinRequest {
            id: j.id.clone(),
            state: j.state_at(now),
            hub_id: j.owner_hub.clone(),
            camera_name: j.owner_camera_name.clone(),
            from: st.masked_email(&j.asker_account).await?,
            device_name: j.device_name.clone(),
            created_at: j.created_at,
            expires_at: j.expires_at,
        });
    }
    let outgoing = all
        .iter()
        .filter(|j| j.asker_account == me.user_id)
        .map(|j| outgoing(j, now))
        .collect();
    json(&JoinRequests { incoming, outgoing })
}

/// `POST /v1/me/join-requests/{id}/deny` (the owner).
pub async fn deny(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let now = st.now();
    let mut join = st
        .store
        .join(ctx.param("id")?)
        .await?
        .filter(|j| j.owner_account == me.user_id)
        .ok_or_else(ApiError::not_found)?;
    if join.state_at(now) != JoinState::Pending {
        return Err(ApiError::with_message(
            camstead_platform::ErrorCode::Conflict,
            "The request isn't pending",
        ));
    }
    join.state = JoinState::Denied;
    st.store.put_join(&join).await?;
    tracing::info!(join = %join.id, "join request denied");
    no_content()
}

/// `DELETE /v1/me/join-requests/{id}` (either side).
pub async fn remove(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let join = st
        .store
        .join(ctx.param("id")?)
        .await?
        .filter(|j| j.owner_account == me.user_id || j.asker_account == me.user_id)
        .ok_or_else(ApiError::not_found)?;
    st.store.delete_join(&join.id).await?;
    no_content()
}

/// The pending request `{id}`, if this hub (or its account) holds its
/// camera; else `404`.
async fn for_hub(st: &HomesState, ctx: &C, hub_id: &str) -> Result<JoinRecord, ApiError> {
    let join = st
        .store
        .join(ctx.param("id")?)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let owner = st.store.link(hub_id).await?.map(|l| l.account_id);
    let ours = join.owner_hub == hub_id || owner.as_deref() == Some(join.owner_account.as_str());
    if !ours || join.state_at(st.now()) != JoinState::Pending {
        return Err(ApiError::not_found());
    }
    Ok(join)
}

/// `GET /v1/homes/join-requests/{id}` (hub-signed).
pub async fn hub_read(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let j = for_hub(st, &ctx, &hub_id).await?;
    json(&HubJoinRequest {
        id: j.id,
        camera: j.camera,
        public_key: j.public_key,
        device_name: j.device_name,
        state: JoinState::Pending,
    })
}

/// `POST /v1/homes/join-requests/{id}/invite` (hub-signed): the approved
/// request's invite, sealed to the asker.
pub async fn hub_invite(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let mut join = for_hub(st, &ctx, &hub_id).await?;
    let req: JoinInviteUpload = ctx.json()?;
    let ok = req.invite.len() <= 8192
        && camstead_platform::ed25519::decode_b64url(&req.invite)
            .is_some_and(|b| b.len() >= 32 + 12 + 16 + 16);
    if !ok {
        return Err(ApiError::bad_request("Invalid invite"));
    }
    join.state = JoinState::Approved;
    join.invite = Some(req.invite);
    st.store.put_join(&join).await?;
    tracing::info!(join = %join.id, hub = %hub_id, "join request approved");
    no_content()
}
