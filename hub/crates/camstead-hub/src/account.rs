//! The hub's Camstead account (`contracts/homes.md` §1–§2, ADR 0014 §4).
//!
//! An owner links the hub to their account: the app gets a link ticket from
//! Camstead cloud, the hub hands it back signed with its own key
//! (`POST /v1/homes/link`), and pins the cloud's issuer and token keys from
//! the answer. From then on a phone signed in to that account can rejoin as
//! owner, but only from the home network: the hub checks the cloud's
//! short-lived rejoin token against the pinned keys itself, once
//! (`POST /v1/rejoin`). Linking is optional; a hub that's never linked
//! works as before (rule 1). `--no-cloud` turns all of it off.
//!
//! The other people of a linked hub can come back too (ADR 0126): each
//! signed-in phone says whose it is (`PUT /v1/me/account`), and that
//! account's rejoin token gives the next phone what this one has.
//!
//! [`Homes`] is also the hub-signed client the other account features use
//! (claims, backups, alert history): they all talk to the hub's Camstead
//! cloud (`--hosted-cloud-url`), whatever its away-access choice.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use axum::Json;
use axum::extract::{FromRequestParts, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_core::api::{AccountLink, AuditAction, CloudMode, LinkAccountRequest, MyAccount, PairResponse, RejoinRequest, Role, Scope};
use camstead_core::clock::Clock;
use camstead_store::{DeviceRecord, Store};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tracing::{info, warn};

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::cloud::Cloud;
use crate::error::{ApiError, ApiResult};
use crate::identity::Identity;
use crate::net::{Cidr, Interfaces};
use crate::pairing;
use crate::state::AppState;

/// Where the pinned link lives (`meta`).
pub const LINK_KEY: &str = "account_link";
/// The activity log's actor when the account unlinked the hub.
pub const ACCOUNT_ACTOR: &str = "Camstead account";
/// How often the hub refreshes its link (keys, name, addresses).
pub const REFRESH_EVERY: Duration = Duration::from_secs(24 * 3600);
/// A rejoin token may last at most this long, and the hub's clock may be
/// this far from the cloud's.
pub const MAX_TOKEN_SECS: i64 = 600;
pub const SKEW_SECS: i64 = 60;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// One of the cloud's token keys, pinned at linking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedKey {
    pub kid: String,
    /// The raw Ed25519 public key, base64url (a JWK's `x`).
    pub x: String,
}

/// What the hub keeps about its link (`LinkResponse`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub account_id: String,
    /// Masked by the cloud (`s***@example.com`).
    pub email: Option<String>,
    pub issuer: String,
    pub keys: Vec<PinnedKey>,
    #[serde(with = "camstead_core::time")]
    pub linked_at: DateTime<Utc>,
}

impl Link {
    /// From the cloud's `LinkResponse`; `None` when it lacks an account,
    /// an issuer or an Ed25519 key.
    pub fn from_response(v: &Value, now: DateTime<Utc>) -> Option<Self> {
        let s = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let keys: Vec<PinnedKey> = v["keys"]["keys"]
            .as_array()?
            .iter()
            .filter(|k| k["kty"] == "OKP" && k["crv"] == "Ed25519")
            .filter_map(|k| {
                let (x, kid) = (k["x"].as_str()?, k["kid"].as_str()?);
                (URL_SAFE_NO_PAD.decode(x).ok()?.len() == 32).then(|| PinnedKey {
                    kid: kid.to_string(),
                    x: x.to_string(),
                })
            })
            .collect();
        if keys.is_empty() {
            return None;
        }
        let linked_at = s("linkedAt")
            .and_then(|t| DateTime::parse_from_rfc3339(&t).ok())
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or(now);
        Some(Self {
            account_id: s("accountId")?,
            email: s("email"),
            issuer: s("issuer")?,
            keys,
            linked_at,
        })
    }
}

/// Why a call to Camstead cloud didn't get an answer.
#[derive(Debug, thiserror::Error)]
pub enum CloudError {
    #[error("the hub runs with --no-cloud")]
    Off,
    #[error("Camstead cloud didn't answer: {0}")]
    Unreachable(String),
}

/// The hub's side of Camstead cloud's homes API: its link, and hub-signed
/// calls (`push.md`'s signature).
pub struct Homes {
    http: reqwest::Client,
    cloud: Arc<Cloud>,
    identity: Arc<Identity>,
    clock: Arc<dyn Clock>,
    store: Arc<Store>,
    /// `--home-network`: ranges that count as home besides the hub's own
    /// networks.
    home_networks: Vec<Cidr>,
    /// The owner's plan as the cloud last told it (`cloud_plan`).
    pub plan: crate::cloud_plan::PlanView,
    /// The owner's plan may have changed: `cloud_plan::spawn` has everything
    /// that depends on it asked again.
    pub plan_moved: tokio::sync::Notify,
    /// Held while the cloud is told of one account, or of all of them, so a
    /// list made before an account came can't have it forgotten.
    members: tokio::sync::Mutex<()>,
}

impl Homes {
    pub fn new(
        cloud: Arc<Cloud>,
        identity: Arc<Identity>,
        clock: Arc<dyn Clock>,
        store: Arc<Store>,
        home_networks: Vec<Cidr>,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            http: crate::http::client_builder().timeout(REQUEST_TIMEOUT).build()?,
            cloud,
            identity,
            clock,
            store,
            home_networks,
            plan: Default::default(),
            plan_moved: tokio::sync::Notify::new(),
            members: tokio::sync::Mutex::default(),
        })
    }

    pub fn hub_id(&self) -> &str {
        &self.identity.hub_id
    }

    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// The hub may talk to Camstead cloud (not `--no-cloud`).
    pub fn available(&self) -> bool {
        !self.cloud.locked_off()
    }

    /// The pinned link, if the hub is linked.
    pub fn link(&self) -> Option<Link> {
        let raw = self.store.meta(LINK_KEY).ok().flatten()?;
        serde_json::from_str(&raw).ok()
    }

    /// Another account's link than before forgets whose phones these are:
    /// the apps say so again, and the account it was linked to becomes one of
    /// the others (the cloud never kept it as a member).
    pub fn save_link(&self, link: &Link) -> anyhow::Result<()> {
        let moved = self.link().is_some_and(|l| l.account_id != link.account_id);
        self.store.set_meta(LINK_KEY, &serde_json::to_string(link)?)?;
        if moved {
            self.store.forget_device_accounts()?;
        }
        Ok(())
    }

    /// Forgets everyone's accounts with it: without the link's keys nobody
    /// can rejoin, and the cloud forgets them too.
    pub fn forget_link(&self) -> anyhow::Result<()> {
        self.store.delete_meta(LINK_KEY)?;
        self.store.forget_device_accounts()?;
        Ok(())
    }

    /// Camera claims are checked when the hub is linked or reached through
    /// Camstead cloud (`contracts/homes.md` §3): a home-only hub that's
    /// never linked tells the cloud nothing.
    pub fn checks_claims(&self) -> bool {
        self.available() && (self.link().is_some() || self.cloud.settings().mode == CloudMode::Camstead)
    }

    /// Whether a connection from `peer` comes from the home network.
    pub fn is_home(&self, peer: IpAddr, hub: &Interfaces) -> bool {
        crate::net::is_home(peer, hub, &self.home_networks)
    }

    pub fn account_link(&self) -> AccountLink {
        let link = self.link();
        AccountLink {
            linked: link.is_some(),
            email: link.as_ref().and_then(|l| l.email.clone()),
            linked_at: link.map(|l| l.linked_at),
            available: self.available(),
        }
    }

    /// A hub-signed call to Camstead cloud: the status and the JSON answer
    /// (`Null` when there's none).
    pub async fn call(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<(u16, Value), CloudError> {
        if !self.available() {
            return Err(CloudError::Off);
        }
        let url = format!("{}{path}", self.cloud.hosted().trim_end_matches('/'));
        let bytes = match body {
            Some(b) => serde_json::to_vec(b).map_err(|e| CloudError::Unreachable(e.to_string()))?,
            None => Vec::new(),
        };
        let ts = self.clock.now().timestamp().to_string();
        let sig = self.identity.sign(crate::push::signing_input(&ts, &bytes).as_bytes());
        let mut req = self
            .http
            .request(method, &url)
            .header("X-Camstead-Hub", &self.identity.hub_id)
            .header("X-Camstead-Timestamp", &ts)
            .header("X-Camstead-Signature", sig);
        if body.is_some() {
            req = req.header("content-type", "application/json").body(bytes);
        }
        let resp = req.send().await.map_err(|e| CloudError::Unreachable(e.to_string()))?;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }
}

// ---------------------------------------------------------------- rejoin tokens

/// What the hub keeps of a rejoin token it accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejoinClaims {
    /// The account: the linked one, or a paired phone's.
    pub account: String,
    pub jti: String,
    pub exp: i64,
}

fn decode_json(part: &str) -> Option<Value> {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).ok()?).ok()
}

/// Checks a rejoin token (`contracts/homes.md` §2) against the pinned link,
/// at `now` (unix seconds, the hub's clock), for the linked account or one
/// `known` to the hub. The error names the check that failed, never the
/// token.
pub fn verify_rejoin(
    token: &str,
    link: &Link,
    hub_id: &str,
    public_key: &str,
    now: i64,
    known: impl Fn(&str) -> bool,
) -> Result<RejoinClaims, &'static str> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    let [h, p, sig] = parts[..] else {
        return Err("not a token");
    };
    let header = decode_json(h).ok_or("not a token")?;
    if header["alg"] != "EdDSA" {
        return Err("not signed with EdDSA");
    }
    if header["typ"] != "rejoin+jwt" {
        return Err("not a rejoin token");
    }
    let kid = header["kid"].as_str().ok_or("no key id")?;
    let key = link
        .keys
        .iter()
        .find(|k| k.kid == kid)
        .ok_or("signed with a key the hub didn't pin")?;
    let key = URL_SAFE_NO_PAD.decode(&key.x).map_err(|_| "bad pinned key")?;
    let sig = URL_SAFE_NO_PAD.decode(sig).map_err(|_| "bad signature")?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(format!("{h}.{p}").as_bytes(), &sig)
        .map_err(|_| "bad signature")?;
    let claims = decode_json(p).ok_or("not a token")?;
    if claims["iss"] != link.issuer.as_str() {
        return Err("another issuer's token");
    }
    let aud = format!("camstead-hub:{hub_id}");
    let aud_ok = match &claims["aud"] {
        Value::String(a) => *a == aud,
        Value::Array(list) => list.iter().any(|a| a == aud.as_str()),
        _ => false,
    };
    if !aud_ok {
        return Err("another hub's token");
    }
    let account = claims["sub"]
        .as_str()
        .filter(|a| !a.is_empty() && (*a == link.account_id || known(a)))
        .ok_or("another account's token")?;
    let (Some(iat), Some(exp)) = (claims["iat"].as_i64(), claims["exp"].as_i64()) else {
        return Err("no lifetime");
    };
    if exp - iat > MAX_TOKEN_SECS || exp < iat {
        return Err("lasts too long");
    }
    if now < iat - SKEW_SECS {
        return Err("not valid yet");
    }
    if now >= exp + SKEW_SECS {
        return Err("expired");
    }
    if claims["dpk"] != public_key {
        return Err("another phone's token");
    }
    let jti = claims["jti"]
        .as_str()
        .filter(|j| !j.is_empty() && j.len() <= 128)
        .ok_or("no token id")?;
    Ok(RejoinClaims {
        account: account.to_string(),
        jti: jti.to_string(),
        exp,
    })
}

// ---------------------------------------------------------------- routes

/// Who's connecting: the TCP peer (`ConnectInfo`, set by the server), and
/// whether the request came through a remote session instead.
pub struct Peer {
    pub addr: Option<SocketAddr>,
    pub tunnel: bool,
}

impl<S: Send + Sync> FromRequestParts<S> for Peer {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Peer {
            addr: parts.extensions.get::<axum::extract::ConnectInfo<SocketAddr>>().map(|c| c.0),
            tunnel: parts.extensions.get::<crate::remote::TunnelSession>().is_some()
                || parts.extensions.get::<crate::remote::TunnelDevice>().is_some(),
        })
    }
}

/// `GET /v1/hub/account` (owner).
pub async fn get_account(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<AccountLink>> {
    auth.owner()?;
    Ok(Json(s.homes.account_link()))
}

/// `PUT /v1/hub/account` (owner): link with a ticket from the owner's app.
pub async fn put_account(State(s): State<AppState>, auth: Authed, Body(req): Body<LinkAccountRequest>) -> ApiResult<Json<AccountLink>> {
    auth.owner()?;
    if !s.homes.available() {
        return Err(ApiError::conflict("locked", "the hub runs with --no-cloud"));
    }
    let body = json!({
        "ticket": req.ticket.trim(),
        "publicKey": s.identity.public_key,
        "name": s.hub_name(),
        "certFingerprint": s.identity.cert_fingerprint,
        "lanAddresses": s.reach.lan_addresses(),
    });
    let (status, answer) = s
        .homes
        .call(reqwest::Method::POST, "/v1/homes/link", Some(&body))
        .await
        .map_err(|e| {
            warn!("linking: {e}");
            ApiError::cloud_unreachable()
        })?;
    match status {
        200 | 201 => {}
        400 | 401 | 403 | 404 => {
            info!(status, "linking refused by Camstead cloud");
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_ticket",
                "the link ticket is invalid, used or expired",
            ));
        }
        _ => {
            warn!(status, "linking: Camstead cloud answered");
            return Err(ApiError::cloud_unreachable());
        }
    }
    let link = Link::from_response(&answer, s.clock.now()).ok_or_else(|| {
        warn!("linking: Camstead cloud's answer has no account or keys");
        ApiError::cloud_unreachable()
    })?;
    s.homes.save_link(&link).map_err(ApiError::internal)?;
    s.audit(Actor::Device(&auth.0), AuditAction::AccountLinked, None, link.email.as_deref());
    info!(by = %auth.0.name, "hub linked to a Camstead account");
    // The account's plans apply now: an ask refused before the link isn't
    // left to its backoff.
    s.cloud_recording.poke();
    let plan = s.clone();
    tokio::spawn(async move { crate::cloud_plan::changed(&plan).await });
    // Cameras added before linking are claimed now.
    let state = s.clone();
    tokio::spawn(async move { crate::claims::claim_all(&state).await });
    Ok(Json(s.homes.account_link()))
}

/// `DELETE /v1/hub/account` (owner): the hub forgets the link (and its
/// keys) at once; the cloud is told when it answers.
pub async fn delete_account(State(s): State<AppState>, auth: Authed) -> ApiResult<StatusCode> {
    auth.owner()?;
    if s.homes.link().is_some() {
        s.homes.forget_link().map_err(ApiError::internal)?;
        s.audit(Actor::Device(&auth.0), AuditAction::AccountUnlinked, None, None);
        info!(by = %auth.0.name, "hub unlinked from its Camstead account");
        let homes = Arc::clone(&s.homes);
        tokio::spawn(async move {
            match homes.call(reqwest::Method::DELETE, "/v1/homes/link", None).await {
                Ok((status, _)) if status < 300 || status == 404 => {}
                Ok((status, _)) => warn!(status, "unlinking: Camstead cloud answered"),
                Err(e) => warn!("unlinking: {e}"),
            }
        });
    }
    Ok(StatusCode::NO_CONTENT)
}

fn my_account(s: &AppState, device: &str) -> ApiResult<Json<MyAccount>> {
    Ok(Json(MyAccount {
        linked: s.homes.available() && s.homes.link().is_some(),
        account_id: s.store.device_account(device)?,
    }))
}

/// `GET /v1/me/account` (any paired phone): whose phone it is.
pub async fn get_my_account(State(s): State<AppState>, auth: Authed) -> ApiResult<Json<MyAccount>> {
    my_account(&s, &auth.0.id)
}

/// `PUT /v1/me/account` (any paired phone, for itself): its account, by a
/// member ticket the cloud reads (`contracts/homes.md` §1a).
pub async fn put_my_account(State(s): State<AppState>, auth: Authed, Body(req): Body<LinkAccountRequest>) -> ApiResult<Json<MyAccount>> {
    let not_linked = || ApiError::conflict("not_linked", "the hub isn't linked to a Camstead account");
    if !s.homes.available() {
        return Err(ApiError::conflict("locked", "the hub runs with --no-cloud"));
    }
    let _held = s.homes.members.lock().await;
    if s.homes.link().is_none() {
        return Err(not_linked());
    }
    let body = json!({ "ticket": req.ticket.trim() });
    let (status, answer) = s
        .homes
        .call(reqwest::Method::POST, "/v1/homes/members", Some(&body))
        .await
        .map_err(|e| {
            warn!("a phone's account: {e}");
            ApiError::cloud_unreachable()
        })?;
    match status {
        200 => {}
        409 => return Err(not_linked()),
        400 | 403 => {
            info!(status, "a phone's account refused by Camstead cloud");
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_ticket",
                "the ticket is invalid, used or expired",
            ));
        }
        _ => {
            warn!(status, "a phone's account: Camstead cloud answered");
            return Err(ApiError::cloud_unreachable());
        }
    }
    let account = answer["accountId"].as_str().filter(|a| !a.is_empty()).ok_or_else(|| {
        warn!("a phone's account: Camstead cloud's answer has none");
        ApiError::cloud_unreachable()
    })?;
    // Unlinked while the cloud answered: it knows nobody's any more.
    if s.homes.link().is_none() {
        return Err(not_linked());
    }
    s.store.set_device_account(&auth.0.id, account)?;
    info!(device = %auth.0.name, "the hub knows whose phone this is");
    my_account(&s, &auth.0.id)
}

fn not_home() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "not_home", "rejoining works only from the home network")
}

fn refused(why: &str) -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "rejoin_refused", format!("rejoin refused: {why}"))
}

/// `POST /v1/rejoin` (no auth): rejoin from the home network with a rejoin
/// token (`contracts/homes.md` §2). The linked account comes back as owner,
/// any other the hub knows as what its phone is (ADR 0126).
pub async fn rejoin(State(s): State<AppState>, peer: Peer, body: axum::body::Bytes) -> ApiResult<Json<PairResponse>> {
    // 1. From the home network, over HTTPS (never through a remote session).
    let hub = s.reach.interfaces();
    let home = !peer.tunnel && peer.addr.is_some_and(|a| s.homes.is_home(a.ip(), &hub));
    if !home {
        info!(peer = ?peer.addr.map(|a| a.ip()), tunnel = peer.tunnel, "rejoin refused: not from the home network");
        return Err(not_home());
    }
    let now = s.clock.now();
    // 2. A few tries a minute.
    if !s.access.rejoin_attempt(now) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many tries; wait a minute",
        ));
    }
    let req: RejoinRequest = serde_json::from_slice(&body).map_err(|e| ApiError::bad_request(e.to_string()))?;
    // 3. Linked.
    let link = s
        .homes
        .link()
        .ok_or_else(|| ApiError::conflict("not_linked", "the hub isn't linked to a Camstead account"))?;
    // 4. The token, with the keys pinned at linking; once.
    let public_key = req.public_key.trim();
    if URL_SAFE_NO_PAD.decode(public_key).map(|k| k.len()) != Ok(32) {
        return Err(ApiError::bad_request("publicKey is a 32-byte Ed25519 key, base64url"));
    }
    let accounts = s.store.device_accounts()?;
    let known = |a: &str| accounts.iter().any(|k| k == a);
    let claims = verify_rejoin(&req.token, &link, &s.identity.hub_id, public_key, now.timestamp(), known).map_err(|why| {
        info!(why, "rejoin refused");
        refused(why)
    })?;
    let expires = DateTime::from_timestamp(claims.exp + SKEW_SECS, 0).unwrap_or(now);
    if !s.store.use_token(&claims.jti, &expires)? {
        info!("rejoin refused: token already used");
        return Err(refused("token already used"));
    }
    // 5. What the phone becomes. The linked account: owner, and the previous
    // owner an admin. Another: what its phone is, and never owner.
    let owner = claims.account == link.account_id;
    let old = match owner {
        true => None,
        // Removed since the token was checked: nobody's any more.
        false => Some(
            s.store
                .device_of_account(&claims.account)?
                .ok_or_else(|| refused("another account's token"))?,
        ),
    };
    let role = match &old {
        None => Role::Owner,
        Some(d) if d.role == Role::Owner => Role::Admin,
        Some(d) => d.role,
    };
    let name: String = req.device_name.trim().chars().take(48).collect();
    let dev = DeviceRecord {
        id: camstead_core::ids::new_id(),
        name: if name.is_empty() { "Phone".into() } else { name },
        platform: req.platform,
        role,
        public_key: Some(public_key.to_string()),
        push: None,
        paired_at: now,
        last_seen_at: Some(now),
        scope: old.as_ref().map_or_else(Scope::everything, |d| d.scope.clone()),
        guest: old.as_ref().and_then(|d| d.guest.clone()),
        notifications: Default::default(),
        permissions: old.as_ref().map(|d| d.permissions).unwrap_or_default(),
        camera_permissions: old.as_ref().map(|d| d.camera_permissions.clone()).unwrap_or_default(),
    };
    let token = pairing::random_secret();
    let hash = pairing::hash_secret(&token);
    let demoted = if owner {
        let demoted = s.store.rejoin_owner(&dev, &hash)?;
        s.store.set_device_account(&dev.id, &claims.account)?;
        demoted
    } else {
        s.store.insert_device_of(&dev, &hash, &claims.account)?;
        Vec::new()
    };
    // 6. The activity log, and every other owner and admin is told.
    s.audit(Actor::Device(&dev), AuditAction::Rejoined, None, Some(role.as_str()));
    for id in &demoted {
        let name = s.store.device(id)?.map(|d| d.name).unwrap_or_default();
        s.audit(
            Actor::Device(&dev),
            AuditAction::RoleChanged,
            Some((id, &name)),
            Some(Role::Admin.as_str()),
        );
    }
    info!(device = %dev.name, platform = dev.platform.as_str(), role = role.as_str(), demoted = demoted.len(), "rejoined from the home network");
    s.access_changed();
    s.enforce_access().await;
    for id in &demoted {
        s.announce_access(id);
    }
    let others: Vec<DeviceRecord> = s
        .store
        .devices()?
        .into_iter()
        .filter(|d| d.id != dev.id && d.role.manages() && d.push.is_some())
        .collect();
    if !others.is_empty() {
        let what = match owner {
            true => camstead_alerts::push::REJOINED,
            false => camstead_alerts::push::MEMBER_REJOINED,
        };
        let text = camstead_alerts::push::notice(&s.identity.hub_id, what, &dev.name, &now);
        let notices = Arc::clone(&s.notices);
        tokio::spawn(async move {
            let sent = notices.notice(&others, &text).await;
            info!(sent, "rejoin notice sent");
        });
    }
    Ok(Json(PairResponse {
        device_id: dev.id,
        token,
        role,
        hub: s.hub(),
    }))
}

// ---------------------------------------------------------------- refresh

/// Tells the cloud the hub's name, addresses and people's accounts, and
/// takes its current keys (`PUT /v1/homes/link`). The account unlinked it
/// (`404`): forget the link.
pub async fn refresh(s: &AppState) {
    if s.homes.link().is_none() {
        return;
    }
    let held = s.homes.members.lock().await;
    let mut body = json!({
        "name": s.hub_name(),
        "certFingerprint": s.identity.cert_fingerprint,
        "lanAddresses": s.reach.lan_addresses(),
    });
    // Left out when it can't be read: the cloud forgets nobody then.
    match s.store.device_accounts() {
        Ok(accounts) => body["members"] = json!(accounts),
        Err(e) => warn!("the phones' accounts: {e}"),
    }
    let answer = s.homes.call(reqwest::Method::PUT, "/v1/homes/link", Some(&body)).await;
    drop(held);
    match answer {
        Ok((200, answer)) => match Link::from_response(&answer, s.clock.now()) {
            Some(link) => {
                if let Err(e) = s.homes.save_link(&link) {
                    warn!("saving the account link: {e}");
                }
                crate::claims::claim_all(s).await;
                crate::cloud_plan::refresh(s).await;
            }
            None => warn!("link refresh: Camstead cloud's answer has no account or keys"),
        },
        // Only the cloud's own answer: a 404 from something else at that
        // address (a proxy, an old cloud) mustn't drop the link.
        Ok((404, answer)) if answer["error"]["code"] == "not_linked" => {
            info!("the Camstead account unlinked this hub");
            if let Err(e) = s.homes.forget_link() {
                warn!("forgetting the account link: {e}");
            }
            s.audit(Actor::Hub(ACCOUNT_ACTOR), AuditAction::AccountUnlinked, None, None);
            crate::cloud_plan::refresh(s).await;
            // The account may be gone, and the camera alert channels with it.
            s.cloud_alerts.recheck().await;
        }
        Ok((status, _)) => warn!(status, "link refresh: Camstead cloud answered"),
        Err(e) => info!("link refresh: {e}"),
    }
}

/// Refreshes the link when the hub starts and every [`REFRESH_EVERY`].
pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(REFRESH_EVERY);
        loop {
            tick.tick().await;
            refresh(&state).await;
        }
    });
}

/// Something the link carries changed (name, addresses): refresh now.
pub fn changed(state: &AppState) {
    if state.homes.link().is_some() {
        let state = state.clone();
        tokio::spawn(async move { refresh(&state).await });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vector() -> Value {
        serde_json::from_str(include_str!("../../../../contracts/fixtures/homes/rejoin_vector.json")).unwrap()
    }

    fn link_of(v: &Value) -> Link {
        Link::from_response(
            &json!({ "accountId": v["accountId"], "email": "s***@example.com", "issuer": v["issuer"],
                     "keys": v["keys"], "linkedAt": "2026-10-12T15:00:00.000Z" }),
            Utc::now(),
        )
        .unwrap()
    }

    #[test]
    fn the_contract_vector_verifies_at_its_time() {
        let v = vector();
        let link = link_of(&v);
        let (hub, pk, now) = (
            v["hubId"].as_str().unwrap(),
            v["devicePublicKey"].as_str().unwrap(),
            v["now"].as_i64().unwrap(),
        );
        let token = v["token"].as_str().unwrap();
        let claims = verify_rejoin(token, &link, hub, pk, now, |_| false).unwrap();
        assert_eq!(claims.jti, v["claims"]["jti"]);
        assert_eq!(claims.exp, v["claims"]["exp"].as_i64().unwrap());

        let exp = claims.exp;
        assert_eq!(verify_rejoin(token, &link, hub, pk, exp + SKEW_SECS, |_| false), Err("expired"));
        assert!(
            verify_rejoin(token, &link, hub, pk, exp + SKEW_SECS - 1, |_| false).is_ok(),
            "the clocks may differ a minute"
        );
        assert_eq!(
            verify_rejoin(token, &link, hub, pk, 1_791_820_800 - 61, |_| false),
            Err("not valid yet")
        );
        assert_eq!(
            verify_rejoin(token, &link, "0192a8f0-0000-7000-8000-000000000002", pk, now, |_| false),
            Err("another hub's token")
        );
        assert_eq!(
            verify_rejoin(token, &link, hub, "j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8", now, |_| false),
            Err("another phone's token")
        );
        let mut other = link.clone();
        other.account_id = "someone-else".into();
        assert_eq!(
            verify_rejoin(token, &other, hub, pk, now, |_| false),
            Err("another account's token")
        );
        other = link.clone();
        other.issuer = "https://elsewhere.example".into();
        assert_eq!(verify_rejoin(token, &other, hub, pk, now, |_| false), Err("another issuer's token"));
        other = link.clone();
        other.keys[0].x = "j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8".into();
        assert_eq!(verify_rejoin(token, &other, hub, pk, now, |_| false), Err("bad signature"));
        other.keys[0].kid = "rotated".into();
        assert_eq!(
            verify_rejoin(token, &other, hub, pk, now, |_| false),
            Err("signed with a key the hub didn't pin")
        );
        // Tampered claims break the signature.
        let parts: Vec<&str> = token.split('.').collect();
        let mut claims: Value = decode_json(parts[1]).unwrap();
        claims["exp"] = json!(exp + 3600);
        let forged = format!("{}.{}.{}", parts[0], URL_SAFE_NO_PAD.encode(claims.to_string()), parts[2]);
        assert_eq!(verify_rejoin(&forged, &link, hub, pk, now, |_| false), Err("bad signature"));
        assert_eq!(verify_rejoin("x.y", &link, hub, pk, now, |_| false), Err("not a token"));
    }

    #[test]
    fn a_link_needs_an_account_issuer_and_key() {
        let v = vector();
        let now = Utc::now();
        assert!(Link::from_response(&json!({ "accountId": "a", "issuer": "i", "keys": v["keys"] }), now).is_some());
        assert!(Link::from_response(&json!({ "accountId": "a", "issuer": "i", "keys": { "keys": [] } }), now).is_none());
        assert!(Link::from_response(&json!({ "issuer": "i", "keys": v["keys"] }), now).is_none());
        let rsa = json!({ "keys": [ { "kty": "RSA", "kid": "k", "n": "x", "e": "AQAB" } ] });
        assert!(Link::from_response(&json!({ "accountId": "a", "issuer": "i", "keys": rsa }), now).is_none());
    }
}
