//! §1 linking a hub to its owner's account, §1a its members, §2 rejoin tokens
//! (`contracts/homes.md`).

use camstead_domain::auth::UserKind;
use camstead_domain::common::{ErrorBody, ErrorDetail};
use camstead_domain::homes::{
    HomeList, HomeMember, HomeMemberRequest, LinkRequest, LinkResponse, LinkTicket, LinkUpdate,
    MemberTicketRequest, RejoinToken, RejoinTokenRequest,
};
use camstead_domain::push::{HUB_HEADER, SIGNATURE_HEADER, TIMESTAMP_HEADER, push_signing_input};
use camstead_platform::Response;
use camstead_platform::body::{json, json_status};
use camstead_platform::ed25519;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::router::no_content;
use camstead_relay::hub_auth::bad_signature;
use camstead_rendezvous::KeyCheck;
use chrono::DateTime;
use http::{HeaderMap, StatusCode};

use crate::store::{Link, Member};
use crate::{C, HomesState, is_b64, name, tokens, valid_hub_id};

/// Addresses a hub may name, and how long each may be.
const MAX_ADDRESSES: usize = 8;

fn addresses(list: Vec<String>) -> Result<Vec<String>, ApiError> {
    let ok = list.len() <= MAX_ADDRESSES
        && list.iter().all(|a| {
            !a.is_empty()
                && a.len() <= 64
                && a.bytes().all(|b| {
                    b.is_ascii_alphanumeric()
                        || matches!(b, b'.' | b':' | b'-' | b'[' | b']' | b'%')
                })
        });
    if !ok {
        return Err(ApiError::bad_request("Invalid lanAddresses"));
    }
    Ok(list)
}

fn fingerprint(fp: &str) -> Result<String, ApiError> {
    if !is_b64(fp, 32) {
        return Err(ApiError::bad_request("Invalid certFingerprint"));
    }
    Ok(fp.trim().to_string())
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
}

/// The push relay's signature, checked with the key the request itself
/// names (a hub that never reached the rendezvous has none registered yet).
fn verify_with_key(
    headers: &HeaderMap,
    body: &[u8],
    public_key: &str,
    now: i64,
    window: i64,
) -> Result<String, ApiError> {
    let hub_id = header(headers, HUB_HEADER)
        .filter(|h| uuid_like(h))
        .ok_or_else(|| bad_signature("Missing or invalid X-Camstead-Hub"))?
        .to_string();
    let ts = header(headers, TIMESTAMP_HEADER).unwrap_or_default();
    let ts_n: i64 = ts
        .parse()
        .map_err(|_| bad_signature("Missing X-Camstead-Timestamp"))?;
    if (now - ts_n).abs() > window {
        return Err(bad_signature("Clock out of sync"));
    }
    let sig = header(headers, SIGNATURE_HEADER)
        .ok_or_else(|| bad_signature("Missing X-Camstead-Signature"))?;
    if !ed25519::verify(public_key, push_signing_input(ts, body).as_bytes(), sig) {
        return Err(bad_signature("Signature check failed"));
    }
    Ok(hub_id)
}

/// `hub_auth` takes UUIDs; so does this.
fn uuid_like(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

async fn response(st: &HomesState, link: &Link) -> Result<LinkResponse, ApiError> {
    Ok(LinkResponse {
        account_id: link.account_id.clone(),
        email: st.masked_email(&link.account_id).await?,
        issuer: st.keys.settings().issuer.clone(),
        keys: st.keys.jwks().clone(),
        linked_at: link.linked_at,
    })
}

/// `POST /v1/homes/link-tickets` (signed in).
pub async fn create_ticket(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    // A guest account (`/v1/auth/guest`, unused by the app) never owns a
    // hub in the cloud: its hubs' history, backups and claims would cost
    // the cloud with nobody signed in behind them.
    if me.kind == UserKind::Guest {
        return Err(ApiError::forbidden());
    }
    let now = st.clock.now_secs();
    st.rate
        .hit(
            "link_tickets",
            &me.user_id,
            st.limits.tickets_per_hour,
            3600,
            now,
        )
        .await?;
    let (ticket, exp) = tokens::link_ticket(&st.keys, &me.user_id, now)?;
    json_status(
        StatusCode::CREATED,
        &LinkTicket {
            ticket,
            expires_at: DateTime::from_timestamp(exp, 0).unwrap_or_default(),
        },
    )
}

/// `POST /v1/homes/link` (hub-signed, the key in the body).
pub async fn link(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.now();
    let secs = now.timestamp();
    st.rate
        .hit(
            "homes_hub_ip",
            ctx.source_ip(),
            st.limits.hub_per_ip_minute,
            60,
            secs,
        )
        .await?;
    let req: LinkRequest = ctx.json()?;
    let public_key = ed25519::canonical_public_key(&req.public_key)
        .ok_or_else(|| ApiError::bad_request("Invalid publicKey"))?;
    let hub_id = verify_with_key(
        ctx.headers(),
        ctx.req.body(),
        &public_key,
        secs,
        st.limits.timestamp_window_secs,
    )?;
    // Trust on first use, as the rendezvous' hello: the key that signed
    // must be the hub id's.
    if st
        .hub_keys
        .register_or_check(&hub_id, &public_key, secs)
        .await?
        == KeyCheck::Mismatch
    {
        tracing::info!(hub = %hub_id, "link: another key is registered");
        return Err(bad_signature("Another key is registered for this hub"));
    }
    let name = name(&req.name, 64, "Home")?;
    let cert_fingerprint = fingerprint(&req.cert_fingerprint)?;
    let lan_addresses = addresses(req.lan_addresses)?;
    let ticket = tokens::read_link_ticket(&st.keys, &req.ticket, secs)?;
    let existing = st.store.link(&hub_id).await?;
    let already_mine = existing
        .as_ref()
        .is_some_and(|old| old.account_id == ticket.sub);
    if !already_mine
        && st.store.links_of(&ticket.sub).await?.len() >= st.limits.max_hubs_per_account
    {
        return Err(ApiError::bad_request(
            "Too many hubs linked to this account",
        ));
    }
    if !st.store.spend(&ticket.jti, ticket.exp + 60, secs).await? {
        return Err(ApiError::with_message(
            ErrorCode::InvalidToken,
            "Ticket already used",
        ));
    }
    let linked_at = match existing {
        Some(old) if old.account_id == ticket.sub => old.linked_at,
        _ => now,
    };
    let link = Link {
        hub_id: hub_id.clone(),
        account_id: ticket.sub,
        name,
        public_key,
        cert_fingerprint,
        lan_addresses,
        linked_at,
        updated_at: now,
    };
    st.store.put_link(&link).await?;
    tracing::info!(hub = %hub_id, "hub linked");
    json(&response(st, &link).await?)
}

/// `PUT /v1/homes/link` (hub-signed): new name or addresses, fresh keys.
/// `404 not_linked` (as the contract words it) when the account unlinked.
pub async fn update(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let req: LinkUpdate = ctx.json()?;
    let Some(mut link) = st.store.link(&hub_id).await? else {
        return not_linked(StatusCode::NOT_FOUND);
    };
    link.name = name(&req.name, 64, "Home")?;
    link.cert_fingerprint = fingerprint(&req.cert_fingerprint)?;
    link.lan_addresses = addresses(req.lan_addresses)?;
    link.updated_at = st.now();
    st.store.put_link(&link).await?;
    // The hub knows its people: whoever it no longer names is gone.
    if let Some(known) = req.members {
        for m in st.store.members_of(&hub_id).await? {
            if !known.contains(&m.account_id) {
                st.store.delete_member(&hub_id, &m.account_id).await?;
                tracing::info!(hub = %hub_id, "member forgotten by the hub");
            }
        }
    }
    json(&response(st, &link).await?)
}

fn not_linked(status: StatusCode) -> Result<Response, ApiError> {
    json_status(
        status,
        &ErrorBody {
            error: ErrorDetail {
                code: ErrorCode::NotLinked.as_str().into(),
                message: "The hub isn't linked to an account".into(),
            },
        },
    )
}

/// `POST /v1/homes/member-tickets` (signed in): for one hub (§1a).
pub async fn create_member_ticket(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    if me.kind == UserKind::Guest {
        return Err(ApiError::forbidden());
    }
    let req: MemberTicketRequest = ctx.json()?;
    if !uuid_like(&req.hub_id) {
        return Err(ApiError::bad_request("Invalid hubId"));
    }
    let now = st.clock.now_secs();
    st.rate
        .hit(
            "member_tickets",
            &me.user_id,
            st.limits.tickets_per_hour,
            3600,
            now,
        )
        .await?;
    let (ticket, exp) = tokens::member_ticket(&st.keys, &me.user_id, &req.hub_id, now)?;
    json_status(
        StatusCode::CREATED,
        &LinkTicket {
            ticket,
            expires_at: DateTime::from_timestamp(exp, 0).unwrap_or_default(),
        },
    )
}

/// `POST /v1/homes/members` (hub-signed): the ticket's account belongs to
/// this hub (§1a). Only a hub with an owner account has members: rejoining
/// needs the keys it pinned when linked.
pub async fn add_member(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let req: HomeMemberRequest = ctx.json()?;
    let now = st.now();
    let secs = now.timestamp();
    let Some(link) = st.store.link(&hub_id).await? else {
        return not_linked(StatusCode::CONFLICT);
    };
    let ticket = tokens::read_member_ticket(&st.keys, &req.ticket, &hub_id, secs)?;
    let account = ticket.sub;
    let known = account == link.account_id || st.store.member(&hub_id, &account).await?.is_some();
    if !known
        && (st.store.members_of(&hub_id).await?.len() >= st.limits.max_members_per_hub
            || st.store.memberships_of(&account).await?.len()
                >= st.limits.max_memberships_per_account)
    {
        return Err(ApiError::bad_request("Too many members"));
    }
    if !st.store.spend(&ticket.jti, ticket.exp + 60, secs).await? {
        return Err(ApiError::with_message(
            ErrorCode::InvalidToken,
            "Ticket already used",
        ));
    }
    if !known {
        st.store
            .put_member(&Member {
                hub_id: hub_id.clone(),
                account_id: account.clone(),
                since: now,
            })
            .await?;
        tracing::info!(hub = %hub_id, "member added");
    }
    json(&HomeMember {
        account_id: account,
    })
}

/// Unlinks `hub_id` from `account`, and what that leaves behind:
/// - Its cameras' claims go first: a claim that outlives its hub would keep
///   the next home from adding the camera, with no hub left to release it.
///   (First, so an unlink that stops half way can be asked again.)
/// - Its backup stays 90 days more: a dead hub is unlinked before its
///   backup is restored onto a new one. [`crate::backup::settle`] dates it
///   here; the daily sweep would too.
/// - Its alert history runs out by itself.
/// - Its members can't rejoin without the link, so they go.
async fn unlink_hub(st: &HomesState, hub_id: &str, account: &str) -> Result<(), ApiError> {
    for c in st.store.claims_of(account).await? {
        if c.hub_id == hub_id {
            st.store.release_claim(&c.camera, account).await?;
        }
    }
    forget_members(st.store.as_ref(), hub_id).await?;
    st.store.delete_link(hub_id).await?;
    if let Some(b) = st.store.backup(hub_id).await?
        && b.account_id == account
    {
        let plan = st.entitlements.entitlements(account).await?;
        crate::backup::settle(st.store.as_ref(), &b, &plan, st.now()).await?;
    }
    Ok(())
}

/// Forgets everyone who belongs to the hub.
pub(crate) async fn forget_members(
    store: &dyn crate::store::HomeStore,
    hub_id: &str,
) -> Result<(), ApiError> {
    for m in store.members_of(hub_id).await? {
        store.delete_member(hub_id, &m.account_id).await?;
    }
    Ok(())
}

/// `DELETE /v1/homes/link` (hub-signed): the owner unlinked on the hub.
pub async fn unlink(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    if let Some(link) = st.store.link(&hub_id).await? {
        unlink_hub(st, &hub_id, &link.account_id).await?;
        tracing::info!(hub = %hub_id, "hub unlinked by its owner");
    }
    no_content()
}

/// `GET /v1/me/homes` (signed in): its own, then those it's a member of,
/// each newest first.
pub async fn homes(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let mut links = st.store.links_of(&me.user_id).await?;
    links.sort_by_key(|a| std::cmp::Reverse(a.linked_at));
    let mut homes: Vec<_> = links.iter().map(Link::home).collect();
    let mut member = st.store.memberships_of(&me.user_id).await?;
    member.sort_by_key(|m| std::cmp::Reverse(m.since));
    for m in member {
        // Linked to this very account since: it's in the list already.
        if let Some(l) = st.store.link(&m.hub_id).await?
            && l.account_id != me.user_id
        {
            homes.push(l.home_of(&m));
        }
    }
    json(&HomeList { homes })
}

/// The link of `hubId`, which `account` owns (true) or is a member of
/// (false), or `404`.
async fn mine(st: &HomesState, ctx: &C, account: &str) -> Result<(Link, bool), ApiError> {
    let hub_id = ctx.param("hubId")?;
    if !valid_hub_id(hub_id) {
        return Err(ApiError::not_found());
    }
    let link = st
        .store
        .link(hub_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if link.account_id == account {
        return Ok((link, true));
    }
    match st.store.member(hub_id, account).await? {
        Some(_) => Ok((link, false)),
        None => Err(ApiError::not_found()),
    }
}

/// `DELETE /v1/me/homes/{hubId}` (signed in): unlink a lost hub, or leave
/// the list of one it's a member of.
pub async fn forget(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let (link, owner) = mine(st, &ctx, &me.user_id).await?;
    if !owner {
        st.store.delete_member(&link.hub_id, &me.user_id).await?;
        return no_content();
    }
    unlink_hub(st, &link.hub_id, &me.user_id).await?;
    tracing::info!(hub = %link.hub_id, "hub unlinked by its account");
    no_content()
}

/// `POST /v1/me/homes/{hubId}/rejoin` (signed in, the owner account or a
/// member's). The hub decides what the phone becomes.
pub async fn rejoin_token(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let now = st.clock.now_secs();
    st.rate
        .hit(
            "rejoin_tokens",
            &me.user_id,
            st.limits.rejoin_per_hour,
            3600,
            now,
        )
        .await?;
    let (link, owner) = mine(st, &ctx, &me.user_id).await?;
    let req: RejoinTokenRequest = ctx.json()?;
    let device_key = ed25519::canonical_public_key(&req.public_key)
        .ok_or_else(|| ApiError::bad_request("Invalid publicKey"))?;
    let (token, claims) =
        tokens::rejoin_token(&st.keys, &link.hub_id, &me.user_id, &device_key, now)?;
    tracing::info!(hub = %link.hub_id, owner, "rejoin token issued");
    json_status(
        StatusCode::CREATED,
        &RejoinToken {
            token,
            expires_at: DateTime::from_timestamp(claims.exp, 0).unwrap_or_default(),
        },
    )
}
