//! HTTP handlers for accounts and sessions (see the crate docs for routes).

use std::sync::Arc;

use camstead_aws::ddb;
use camstead_domain::auth::*;
use camstead_platform::Response;
use camstead_platform::auth::{self as access, AuthCtx};
use camstead_platform::body::{empty, json, json_status};
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::{ct_eq, new_id, random_digits, sha256_hex};
use camstead_platform::router::{Ctx, Router, no_content};
use http::StatusCode;

use crate::email::normalize_email;
use crate::oidc::apple_nonce_matches;
use crate::profile::{self, IdentityKey, Profile};
use crate::sessions::{self, DeviceInfo};
use crate::state::AuthState;

pub(crate) type C = Ctx<AuthState>;
pub(crate) type R = Result<Response, ApiError>;

/// Every auth route.
pub fn router(state: Arc<AuthState>) -> Router<AuthState> {
    Router::new(state)
        .post("/v1/auth/guest", guest)
        .post("/v1/auth/email/start", email_start)
        .post("/v1/auth/email/verify", email_verify)
        .post("/v1/auth/apple", apple)
        .post("/v1/auth/google", google)
        .get("/v1/auth/browser", crate::browser::page)
        .get("/v1/auth/browser/providers", crate::browser::providers)
        .post("/v1/auth/browser/google", crate::browser::google_return)
        .post("/v1/auth/browser/apple", crate::browser::apple_return)
        .post("/v1/auth/browser/exchange", crate::browser::exchange)
        .get("/v1/auth/browser/done", crate::browser::done)
        .post("/v1/auth/refresh", refresh)
        .post("/v1/auth/merge", merge)
        .post("/v1/auth/logout", logout)
        .get("/v1/auth/sessions", list_sessions)
        .delete("/v1/auth/sessions/{id}", revoke_session)
        .get("/v1/me", get_me)
        .patch("/v1/me", patch_me)
        .delete("/v1/me", delete_me)
        .post("/v1/me/terms", accept_terms)
        .get("/v1/me/export", export)
        .get("/.well-known/jwks.json", jwks)
}

fn auth(ctx: &C) -> Result<AuthCtx, ApiError> {
    access::require(ctx.headers(), &ctx.state.keys, ctx.state.clock.as_ref())
}

fn now(ctx: &C) -> i64 {
    ctx.state.clock.now_secs()
}

// ---- guest --------------------------------------------------------------

async fn guest(ctx: C) -> R {
    let req: GuestRequest = ctx.json()?;
    let st = &ctx.state;
    if req.install_id.is_empty()
        || req.install_id.len() > 64
        || !req
            .install_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(ApiError::bad_request("Invalid installId"));
    }
    if req.device_secret.len() < 32 || req.device_secret.len() > 128 {
        return Err(ApiError::bad_request("Invalid deviceSecret"));
    }
    st.rate
        .hit("guest", ctx.source_ip(), 60, 3600, now(&ctx))
        .await?;
    let key = IdentityKey::Guest(req.install_id.clone());
    let secret_hash = sha256_hex(&req.device_secret);
    let device = DeviceInfo {
        platform: Some(req.platform),
        device_name: DeviceInfo::from_headers(ctx.headers()).device_name,
    };
    for _ in 0..2 {
        if let Some(row) = profile::get_identity(st, &key).await? {
            if !row
                .secret_hash
                .as_deref()
                .is_some_and(|h| ct_eq(h, &secret_hash))
            {
                return Err(ApiError::unauthorized());
            }
            let p = profile::require_profile(st, &row.uid).await?;
            return json(&sessions::issue(st, &p, &device, false).await?);
        }
        let p = Profile {
            id: new_id(),
            kind: UserKind::Guest,
            email: None,
            providers: vec![],
            idps: vec![key.tag()],
            display_name: None,
            created_at: st.clock.now(),
            deleted: false,
            apple_refresh_token: None,
            apple_refresh_client: None,
            terms_accepted: None,
            terms_accepted_at: None,
        };
        if profile::create_user(st, &p, &key, Some(&secret_hash)).await? {
            return json(&sessions::issue(st, &p, &device, true).await?);
        }
    }
    Err(ApiError::conflict())
}

// ---- shared sign-in / link ------------------------------------------------

/// A verified external identity.
pub(crate) struct Verified {
    pub key: IdentityKey,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub apple_refresh_token: Option<String>,
    /// The Services ID Apple issued that refresh token to (the browser,
    /// ADR 0111); `None`: the bundle id.
    pub apple_refresh_client: Option<String>,
}

impl Verified {
    /// Keeps Apple's refresh token, and the client it belongs to, on `p`.
    /// True when that changed `p`.
    fn keep_apple_refresh(&self, p: &mut Profile) -> bool {
        if self.apple_refresh_token.is_none()
            || (p.apple_refresh_token == self.apple_refresh_token
                && p.apple_refresh_client == self.apple_refresh_client)
        {
            return false;
        }
        p.apple_refresh_token = self.apple_refresh_token.clone();
        p.apple_refresh_client = self.apple_refresh_client.clone();
        true
    }
}

/// Signs in (or up) with `id`; with a bearer token, links it instead.
pub(crate) async fn sign_in(ctx: &C, id: Verified) -> R {
    let st = &ctx.state;
    let device = DeviceInfo::from_headers(ctx.headers());
    let caller = access::optional(ctx.headers(), &st.keys, st.clock.as_ref())?;
    for _ in 0..2 {
        let existing = profile::get_identity(st, &id.key).await?;
        if let Some(caller) = &caller {
            // Linking to the signed-in account.
            let mut me = profile::require_profile(st, &caller.user_id).await?;
            match existing {
                Some(row) if row.uid != me.id => {
                    return Err(ApiError::new(ErrorCode::ExistingAccount));
                }
                Some(_) => return issue(st, &me, &device, false, &id).await,
                None => {
                    if profile::link_identity(st, &me, &id.key, id.email.as_deref()).await? {
                        me = profile::require_profile(st, &me.id).await?;
                        if me.display_name.is_none() && id.display_name.is_some() {
                            me.display_name = id.display_name.clone();
                        }
                        id.keep_apple_refresh(&mut me);
                        profile::put_profile(st, &me).await?;
                        return issue(st, &me, &device, false, &id).await;
                    }
                    continue;
                }
            }
        }
        match existing {
            Some(row) => {
                let mut p = profile::require_profile(st, &row.uid).await?;
                if id.keep_apple_refresh(&mut p) {
                    profile::put_profile(st, &p).await?;
                }
                return issue(st, &p, &device, false, &id).await;
            }
            None => {
                let p = Profile {
                    id: new_id(),
                    kind: UserKind::Member,
                    email: id.email.clone(),
                    providers: id.key.provider().into_iter().collect(),
                    idps: vec![id.key.tag()],
                    display_name: id.display_name.clone(),
                    created_at: st.clock.now(),
                    deleted: false,
                    apple_refresh_token: id.apple_refresh_token.clone(),
                    apple_refresh_client: id
                        .apple_refresh_token
                        .as_ref()
                        .and(id.apple_refresh_client.clone()),
                    terms_accepted: None,
                    terms_accepted_at: None,
                };
                if profile::create_user(st, &p, &id.key, None).await? {
                    return issue(st, &p, &device, true, &id).await;
                }
            }
        }
    }
    Err(ApiError::conflict())
}

/// The session for [p]. The App Review account first gets what a paying user
/// has from every service (`AccountHooks::review_account`), on every sign-in.
async fn issue(
    st: &AuthState,
    p: &Profile,
    device: &DeviceInfo,
    created: bool,
    id: &Verified,
) -> R {
    if id.email.as_deref().is_some_and(|e| st.is_review(e)) {
        for hook in &st.hooks {
            hook.review_account(&p.id).await?;
        }
        tracing::info!(user = %p.id, "App Review account signed in");
    }
    json(&sessions::issue(st, p, device, created).await?)
}

// ---- email code -------------------------------------------------------------

const OTP_TTL_SECS: i64 = 600;
const OTP_MAX_ATTEMPTS: u32 = 5;
const OTP_RESEND_SECS: i64 = 30;

fn otp_pk(email: &str) -> String {
    format!("OTP#{}", sha256_hex(email))
}

fn otp_hash(pepper: &str, email: &str, code: &str) -> String {
    sha256_hex(format!("{pepper}:{email}:{code}"))
}

async fn email_start(ctx: C) -> R {
    let req: EmailStartRequest = ctx.json()?;
    let st = &ctx.state;
    let email =
        normalize_email(&req.email).ok_or_else(|| ApiError::new(ErrorCode::InvalidEmail))?;
    let t = now(&ctx);
    // e2e addresses (non-prod only) skip the per-IP limit so repeated test runs from one machine work.
    if st.e2e_code_for(&email).is_none() {
        st.rate
            .hit("email_start_ip", ctx.source_ip(), 20, 3600, t)
            .await?;
    }
    st.rate
        .hit("email_start", &sha256_hex(&email), 5, 3600, t)
        .await?;
    let out = st
        .ddb
        .get_item()
        .table_name(&st.tables.identity)
        .set_key(Some(ddb::key(otp_pk(&email), "OTP")))
        .consistent_read(true)
        .send()
        .await
        .map_err(ddb::sdk_err("get otp"))?;
    if let Some(item) = out.item {
        let sent: i64 = ddb::get_n(&item, "sentAt").unwrap_or(0);
        if t - sent < OTP_RESEND_SECS {
            return Err(ApiError::rate_limited(
                (OTP_RESEND_SECS - (t - sent)).max(1) as u64,
            ));
        }
    }
    let fixed = st.fixed_code_for(&email).map(str::to_string);
    let code = fixed.clone().unwrap_or_else(|| random_digits(6));
    let mut item = ddb::key(otp_pk(&email), "OTP");
    item.insert(
        "codeHash".into(),
        ddb::s(otp_hash(&st.otp_pepper, &email, &code)),
    );
    item.insert("attempts".into(), ddb::n(0));
    item.insert("sentAt".into(), ddb::n(t));
    item.insert("expiresAt".into(), ddb::n(t + OTP_TTL_SECS));
    item.insert(ddb::TTL.into(), ddb::n(t + OTP_TTL_SECS + 3600));
    st.ddb
        .put_item()
        .table_name(&st.tables.identity)
        .set_item(Some(item))
        .send()
        .await
        .map_err(ddb::sdk_err("put otp"))?;
    if fixed.is_none() {
        st.mailer.send_code(&email, &code, ctx.locale()).await?;
    }
    json_status(
        StatusCode::ACCEPTED,
        &EmailStartResponse {
            resend_after_seconds: OTP_RESEND_SECS as u32,
        },
    )
}

async fn email_verify(ctx: C) -> R {
    let req: EmailVerifyRequest = ctx.json()?;
    let st = &ctx.state;
    let email =
        normalize_email(&req.email).ok_or_else(|| ApiError::new(ErrorCode::InvalidEmail))?;
    let code = req.code.trim();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::new(ErrorCode::InvalidCode));
    }
    let t = now(&ctx);
    if st.e2e_code_for(&email).is_none() {
        st.rate
            .hit("email_verify_ip", ctx.source_ip(), 30, 3600, t)
            .await?;
    }
    let attempt = st
        .ddb
        .update_item()
        .table_name(&st.tables.identity)
        .set_key(Some(ddb::key(otp_pk(&email), "OTP")))
        .update_expression("ADD attempts :one")
        .condition_expression("attribute_exists(pk) AND expiresAt >= :now AND attempts < :max")
        .expression_attribute_values(":one", ddb::n(1))
        .expression_attribute_values(":now", ddb::n(t))
        .expression_attribute_values(":max", ddb::n(OTP_MAX_ATTEMPTS))
        .return_values(aws_sdk_dynamodb::types::ReturnValue::AllOld)
        .send()
        .await;
    let item = match attempt {
        Ok(out) => out
            .attributes
            .ok_or_else(|| ApiError::new(ErrorCode::InvalidCode))?,
        Err(e) if ddb::is_conditional_failure(&e) => {
            let out = st
                .ddb
                .get_item()
                .table_name(&st.tables.identity)
                .set_key(Some(ddb::key(otp_pk(&email), "OTP")))
                .consistent_read(true)
                .send()
                .await
                .map_err(ddb::sdk_err("get otp"))?;
            if let Some(item) = out.item {
                let expires: i64 = ddb::get_n(&item, "expiresAt").unwrap_or(0);
                let attempts: u32 = ddb::get_n(&item, "attempts").unwrap_or(0);
                if expires >= t && attempts >= OTP_MAX_ATTEMPTS {
                    return Err(ApiError::rate_limited(OTP_RESEND_SECS as u64));
                }
            }
            return Err(ApiError::new(ErrorCode::InvalidCode));
        }
        Err(e) => return Err(ApiError::internal(format!("otp attempts: {e:?}"))),
    };
    let stored = ddb::get_s(&item, "codeHash").unwrap_or_default();
    if !ct_eq(stored, &otp_hash(&st.otp_pepper, &email, code)) {
        return Err(ApiError::new(ErrorCode::InvalidCode));
    }
    // Single use: only one verify may consume the code.
    let consumed = st
        .ddb
        .delete_item()
        .table_name(&st.tables.identity)
        .set_key(Some(ddb::key(otp_pk(&email), "OTP")))
        .condition_expression("codeHash = :h")
        .expression_attribute_values(":h", ddb::s(stored))
        .send()
        .await;
    match consumed {
        Ok(_) => {}
        Err(e) if ddb::is_conditional_failure(&e) => {
            return Err(ApiError::new(ErrorCode::InvalidCode));
        }
        Err(e) => return Err(ApiError::internal(format!("consume otp: {e:?}"))),
    }
    sign_in(
        &ctx,
        Verified {
            key: IdentityKey::Email(sha256_hex(&email)),
            email: Some(email),
            display_name: None,
            apple_refresh_token: None,
            apple_refresh_client: None,
        },
    )
    .await
}

// ---- Apple / Google -------------------------------------------------------

async fn apple(ctx: C) -> R {
    let req: AppleSignInRequest = ctx.json()?;
    let st = ctx.state.clone();
    let token = st.apple.verify(&req.identity_token, now(&ctx)).await?;
    if !apple_nonce_matches(token.nonce.as_deref(), &req.raw_nonce) {
        return Err(ApiError::with_message(
            ErrorCode::InvalidToken,
            "Sign-in check failed, try again",
        ));
    }
    let mut apple_refresh = None;
    if let (Some(client), Some(code)) = (&st.apple_client, req.authorization_code.as_deref()) {
        apple_refresh = client
            .exchange_code(code, now(&ctx))
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "apple code exchange failed");
                None
            });
    }
    let display_name = req
        .display_name
        .map(|n| n.trim().chars().take(40).collect::<String>())
        .filter(|n| !n.is_empty());
    sign_in(
        &ctx,
        Verified {
            key: IdentityKey::Apple(token.sub),
            email: token.email.filter(|_| token.email_verified),
            display_name,
            apple_refresh_token: apple_refresh,
            apple_refresh_client: None,
        },
    )
    .await
}

async fn google(ctx: C) -> R {
    let req: GoogleSignInRequest = ctx.json()?;
    let token = ctx.state.google.verify(&req.id_token, now(&ctx)).await?;
    let email = token.email.filter(|_| token.email_verified);
    let display_name = token.name.map(|n| n.chars().take(40).collect());
    sign_in(
        &ctx,
        Verified {
            key: IdentityKey::Google(token.sub),
            email,
            display_name,
            apple_refresh_token: None,
            apple_refresh_client: None,
        },
    )
    .await
}

// ---- refresh / merge / sessions ----------------------------------------------

async fn refresh(ctx: C) -> R {
    let req: RefreshRequest = ctx.json()?;
    let st = &ctx.state;
    let r = sessions::refresh(st, &req.refresh_token).await?;
    let p = profile::require_profile(st, &r.uid).await?;
    json(&sessions::respond(st, &p, &r.sid, &r.secret, false)?)
}

async fn merge(ctx: C) -> R {
    let me = auth(&ctx)?;
    let st = ctx.state.clone();
    if me.kind != UserKind::Member {
        return Err(ApiError::with_message(
            ErrorCode::Forbidden,
            "Sign in first",
        ));
    }
    let req: MergeRequest = ctx.json()?;
    let guest_session = sessions::validate(&st, &req.guest_refresh_token).await?;
    if guest_session.uid == me.user_id {
        return Err(ApiError::bad_request("Same account"));
    }
    let guest = profile::require_profile(&st, &guest_session.uid).await?;
    if guest.kind != UserKind::Guest {
        return Err(ApiError::with_message(
            ErrorCode::Forbidden,
            "Only guest accounts can be merged",
        ));
    }
    let mut out = MergeResponse::default();
    for hook in &st.hooks {
        hook.merge(&guest.id, &me.user_id, &mut out).await?;
    }
    // Retire the guest: nobody can sign into it again; purge what's left.
    sessions::revoke_all(&st, &guest.id).await?;
    profile::delete_identities(&st, &guest.idps).await?;
    let mut retired = guest.clone();
    retired.deleted = true;
    retired.idps = vec![];
    profile::put_profile(&st, &retired).await?;
    crate::purge::dispatch(st.clone(), guest.id.clone()).await?;
    json(&out)
}

async fn logout(ctx: C) -> R {
    let me = auth(&ctx)?;
    sessions::revoke(&ctx.state, &me.session_id).await?;
    no_content()
}

/// The live sessions of `me`, most recently used first.
async fn live_sessions(st: &AuthState, me: &AuthCtx) -> Result<Vec<SessionInfo>, ApiError> {
    let t = st.clock.now_secs();
    let mut rows: Vec<SessionInfo> = sessions::list(st, &me.user_id)
        .await?
        .into_iter()
        .filter(|r| r.is_live(t))
        .map(|r| SessionInfo {
            current: r.sid == me.session_id,
            id: r.sid,
            device_name: r.device_name,
            platform: r.platform,
            created_at: r.created_at,
            last_used_at: r.last_used_at,
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.last_used_at));
    Ok(rows)
}

async fn list_sessions(ctx: C) -> R {
    let me = auth(&ctx)?;
    json(&SessionsResponse {
        sessions: live_sessions(&ctx.state, &me).await?,
    })
}

async fn revoke_session(ctx: C) -> R {
    let me = auth(&ctx)?;
    let sid = ctx.param("id")?;
    match sessions::get(&ctx.state, sid).await? {
        Some(row) if row.uid == me.user_id => {
            sessions::revoke(&ctx.state, sid).await?;
            no_content()
        }
        _ => Err(ApiError::not_found()),
    }
}

// ---- me ----------------------------------------------------------------------

async fn get_me(ctx: C) -> R {
    let me = auth(&ctx)?;
    json(
        &profile::require_profile(&ctx.state, &me.user_id)
            .await?
            .to_user(),
    )
}

async fn patch_me(ctx: C) -> R {
    let me = auth(&ctx)?;
    let req: PatchMeRequest = ctx.json()?;
    let mut p = profile::require_profile(&ctx.state, &me.user_id).await?;
    p.display_name = match req.display_name.map(|n| n.trim().to_string()) {
        Some(n) if n.chars().count() > 40 => return Err(ApiError::bad_request("Name too long")),
        Some(n) if n.is_empty() => None,
        other => other,
    };
    profile::put_profile(&ctx.state, &p).await?;
    json(&p.to_user())
}

/// `POST /v1/me/terms`: records the current version. Only the current one
/// is accepted; the first `acceptedAt` of a version is kept.
async fn accept_terms(ctx: C) -> R {
    let me = auth(&ctx)?;
    let req: AcceptTermsRequest = ctx.json()?;
    if req.version != TERMS_VERSION {
        return Err(ApiError::new(ErrorCode::TermsVersion));
    }
    let st = &ctx.state;
    let p = profile::require_profile(st, &me.user_id).await?;
    let p = if p.terms_accepted.as_deref() == Some(TERMS_VERSION) {
        p
    } else {
        profile::accept_terms(st, &p, TERMS_VERSION, st.clock.now()).await?
    };
    json(&p.to_user().terms)
}

async fn delete_me(ctx: C) -> R {
    let me = auth(&ctx)?;
    let st = ctx.state.clone();
    let mut p = profile::require_profile(&st, &me.user_id).await?;
    // Sign-in stops working immediately; data goes in the purge.
    p.deleted = true;
    profile::put_profile(&st, &p).await?;
    profile::delete_identities(&st, &p.idps).await?;
    sessions::revoke_all(&st, &p.id).await?;
    if let (Some(client), Some(token)) = (&st.apple_client, p.apple_refresh_token.as_deref())
        && let Err(e) = client
            .revoke(token, p.apple_refresh_client.as_deref(), now(&ctx))
            .await
    {
        tracing::error!(error = %e, "apple token revoke failed");
    }
    crate::purge::dispatch(st.clone(), p.id.clone()).await?;
    empty(StatusCode::ACCEPTED)
}

async fn export(ctx: C) -> R {
    let me = auth(&ctx)?;
    let p = profile::require_profile(&ctx.state, &me.user_id).await?;
    let mut out = ExportResponse {
        user: p.to_user(),
        sessions: live_sessions(&ctx.state, &me).await?,
        sections: serde_json::Map::new(),
    };
    for hook in &ctx.state.hooks {
        hook.export(&me.user_id, &mut out).await?;
    }
    json(&out)
}

async fn jwks(ctx: C) -> R {
    let mut resp = json(ctx.state.keys.jwks())?;
    resp.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("public, max-age=3600"),
    );
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn otp_hash_depends_on_everything() {
        let a = otp_hash("p", "a@b.co", "123456");
        assert_ne!(a, otp_hash("q", "a@b.co", "123456"));
        assert_ne!(a, otp_hash("p", "c@b.co", "123456"));
        assert_ne!(a, otp_hash("p", "a@b.co", "123457"));
    }
}
