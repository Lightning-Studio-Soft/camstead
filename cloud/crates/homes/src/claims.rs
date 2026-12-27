//! §3 camera claims and "Ask to join" (`contracts/homes.md`, ADR 0014 §5),
//! and asking to join a whole home (§2a, ADR 0127).
//!
//! A camera is known only by the salted hash its hub computes. The hub's
//! account claims it when it's added; another account's hub gets
//! `elsewhere` and an ask ticket, or, having proved a factory reset
//! (`reset`, ADR 0028), takes the claim over and the previous owner is
//! emailed. Approving a join request is the owner's hub's job: it reads the
//! request, makes an invite and leaves it sealed to the asker's key. For a
//! whole home the owner's app does it, signed in as the owner account.

use camstead_domain::auth::UserKind;
use camstead_domain::homes::{
    ClaimRequest, ClaimResult, ClaimState, HubJoinRequest, IncomingJoinRequest, JoinInviteUpload,
    JoinRequestCreate, JoinRequests, JoinState, OutgoingJoinRequest,
};
use camstead_platform::Response;
use camstead_platform::auth::AuthCtx;
use camstead_platform::body::{json, json_status};
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::new_ulid;
use camstead_platform::router::no_content;
use chrono::Duration;
use http::StatusCode;

use crate::mail::HomeEmail;
use crate::placeholders::is_placeholder;
use crate::store::{Claim, JoinRecord};
use crate::{C, HomesState, is_b64, name, tokens, valid_hub_id};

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
        home: j.home,
        created_at: j.created_at,
        expires_at: j.expires_at,
        invite: j
            .invite
            .clone()
            .filter(|_| j.state_at(now) == JoinState::Approved),
    }
}

/// `POST /v1/me/join-requests` (signed in): ask the camera's owner, or the
/// home's.
pub async fn ask(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let now = st.now();
    let req: JoinRequestCreate = ctx.json()?;
    if !is_b64(&req.public_key, 32) {
        return Err(ApiError::bad_request("Invalid publicKey"));
    }
    let device_name = name(&req.device_name, 64, "Phone")?;
    let ticket = match (&req.ask, &req.hub_id) {
        (Some(ask), None) => ask,
        (None, Some(hub_id)) => {
            return ask_home(&ctx, &me, hub_id, req.public_key.trim(), device_name).await;
        }
        _ => return Err(ApiError::bad_request("ask or hubId")),
    };
    let ask = tokens::read_ask_ticket(&st.keys, ticket, now.timestamp())?;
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
        home: false,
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
    tell_owner(st, &claim.account_id, &email).await;
    json_status(StatusCode::CREATED, &outgoing(&join, now))
}

async fn tell_owner(st: &HomesState, account: &str, email: &HomeEmail) {
    match st.accounts.email(account).await {
        Ok(Some(to)) => {
            if let Err(e) = st.mail.send(&to, email, "en").await {
                tracing::warn!(error = %e.message, "join request email not sent");
            }
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e.message, "join request: no email lookup"),
    }
}

/// §2a: someone whose account the hub doesn't know (§1a) found it on the
/// home network and asks its owner account to let them in.
async fn ask_home(
    ctx: &C,
    me: &AuthCtx,
    hub_id: &str,
    public_key: &str,
    device_name: String,
) -> Result<Response, ApiError> {
    let st = &ctx.state;
    if me.kind == UserKind::Guest {
        return Err(ApiError::forbidden());
    }
    if !valid_hub_id(hub_id) {
        return Err(ApiError::bad_request("Invalid hubId"));
    }
    let now = st.now();
    let secs = now.timestamp();
    // Before looking the hub up: the answer says whether it's linked.
    st.rate
        .hit("join_ask_ip", ctx.source_ip(), 10, 3600, secs)
        .await?;
    st.rate
        .hit("join_ask_user", &me.user_id, 10, 3600, secs)
        .await?;
    let link = st
        .store
        .link(hub_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if link.account_id == me.user_id {
        return Err(ApiError::with_message(
            ErrorCode::Conflict,
            "This home is already yours",
        ));
    }
    let mine = st.store.joins_of(&me.user_id).await?;
    let pending: Vec<&JoinRecord> = mine
        .iter()
        .filter(|j| j.asker_account == me.user_id && j.state_at(now) == JoinState::Pending)
        .collect();
    // Asking twice is the same request, one email. From another phone (or
    // the same one set up again), the invite goes to that one.
    if let Some(same) = pending
        .iter()
        .find(|j| j.home && j.owner_hub == link.hub_id && j.owner_account == link.account_id)
    {
        let mut same = (*same).clone();
        if same.public_key != public_key || same.device_name != device_name {
            same.public_key = public_key.to_string();
            same.device_name = device_name;
            st.store.put_join(&same).await?;
        }
        return json_status(StatusCode::CREATED, &outgoing(&same, now));
    }
    if pending.len() >= st.limits.pending_joins {
        return Err(ApiError::rate_limited(3600));
    }
    // An owner who said no isn't asked by the same person all day.
    st.rate
        .hit(
            "join_ask_home",
            &format!("{}:{}", me.user_id, link.hub_id),
            3,
            86_400,
            secs,
        )
        .await?;
    st.rate
        .hit("join_ask_hub", &link.hub_id, 5, 3600, secs)
        .await?;
    let join = JoinRecord {
        id: new_ulid().to_ascii_lowercase(),
        camera: String::new(),
        home: true,
        owner_account: link.account_id.clone(),
        owner_hub: link.hub_id.clone(),
        owner_camera_name: link.name.clone(),
        asker_account: me.user_id.clone(),
        asker_camera_name: link.name.clone(),
        public_key: public_key.to_string(),
        device_name,
        state: JoinState::Pending,
        created_at: now,
        expires_at: now + Duration::days(JOIN_DAYS),
        invite: None,
    };
    st.store.put_join(&join).await?;
    tracing::info!(join = %join.id, "request to join a home made");
    let email = HomeEmail::HomeRequested {
        home_name: link.name.clone(),
    };
    tell_owner(st, &link.account_id, &email).await;
    json_status(StatusCode::CREATED, &outgoing(&join, now))
}

/// `GET /v1/me/join-requests?homes=1`.
#[derive(serde::Deserialize)]
struct ListQuery {
    /// The app knows requests about a whole home. An older one would offer
    /// to approve them for one camera, which can't work.
    #[serde(default)]
    homes: u8,
}

/// `GET /v1/me/join-requests` (signed in): received and made, newest first.
pub async fn list(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let now = st.now();
    let homes = ctx.query::<ListQuery>()?.homes == 1;
    let mut all = st.store.joins_of(&me.user_id).await?;
    // A week after they expire, requests go.
    for j in all
        .iter()
        .filter(|j| j.expires_at + Duration::days(JOIN_DAYS) <= now)
    {
        st.store.delete_join(&j.id).await?;
    }
    all.retain(|j| j.expires_at + Duration::days(JOIN_DAYS) > now && (homes || !j.home));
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
            home: j.home,
            public_key: j.home.then(|| j.public_key.clone()),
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

/// Push v1's sealing around a link, by size: only the asker can open it.
fn sealed_invite(raw: String) -> Result<String, ApiError> {
    let ok = raw.len() <= 8192
        && camstead_platform::ed25519::decode_b64url(&raw)
            .is_some_and(|b| b.len() >= 32 + 12 + 16 + 16);
    if ok {
        Ok(raw)
    } else {
        Err(ApiError::bad_request("Invalid invite"))
    }
}

/// `POST /v1/me/join-requests/{id}/invite` (the owner, §2a): the invite
/// their hub made for the home, sealed to the asker by their app.
pub async fn owner_invite(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let now = st.now();
    let mut join = st
        .store
        .join(ctx.param("id")?)
        .await?
        .filter(|j| j.home && j.owner_account == me.user_id)
        .ok_or_else(ApiError::not_found)?;
    // The hub may have been unlinked, or moved, since they asked.
    let still = st
        .store
        .link(&join.owner_hub)
        .await?
        .is_some_and(|l| l.account_id == me.user_id);
    if !still {
        return Err(ApiError::not_found());
    }
    if join.state_at(now) != JoinState::Pending {
        return Err(ApiError::with_message(
            ErrorCode::Conflict,
            "The request isn't pending",
        ));
    }
    let req: JoinInviteUpload = ctx.json()?;
    join.invite = Some(sealed_invite(req.invite)?);
    join.state = JoinState::Approved;
    st.store.put_join(&join).await?;
    tracing::info!(join = %join.id, "request to join a home approved");
    no_content()
}

/// The pending request `{id}`, if this hub (or its account) holds its
/// camera; else `404`. One about a whole home is the owner's app's to answer.
async fn for_hub(st: &HomesState, ctx: &C, hub_id: &str) -> Result<JoinRecord, ApiError> {
    let join = st
        .store
        .join(ctx.param("id")?)
        .await?
        .filter(|j| !j.home)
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
    join.invite = Some(sealed_invite(req.invite)?);
    join.state = JoinState::Approved;
    st.store.put_join(&join).await?;
    tracing::info!(join = %join.id, hub = %hub_id, "join request approved");
    no_content()
}
