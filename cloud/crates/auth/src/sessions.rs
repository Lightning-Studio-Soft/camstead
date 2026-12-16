//! Refresh sessions.
//!
//! Item: pk `SESSION#<sid>`, sk `SESSION`; listed per user through GSI1
//! (`gsi1pk = USER#<uid>#SESSIONS`, `gsi1sk = <sid>`).
//!
//! The refresh token is `<sid>.<secret>`; only SHA-256(secret) is stored.
//! Every refresh rotates the secret. For 30 s the previous secret still
//! works and returns the *same* new secret (two requests racing with one
//! token both end up holding the current one). Presenting any older secret
//! is treated as theft and ends the session, which deletes the item, as
//! signing out does.

use aws_sdk_dynamodb::types::AttributeValue;
use camstead_aws::ddb::{self, Item};
use camstead_domain::auth::{Session, User};
use camstead_domain::common::Platform;
use camstead_platform::auth::mint_access;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::{ct_eq, new_id, random_token, sha256_hex};
use chrono::{DateTime, Utc};

use crate::profile::Profile;
use crate::state::AuthState;

/// Sliding refresh lifetime.
pub const REFRESH_TTL_SECS: i64 = 60 * 24 * 3600;
/// How long a just-rotated secret keeps working.
pub const GRACE_SECS: i64 = 30;
/// Older secrets remembered for reuse detection.
const OLD_HASHES_KEPT: usize = 5;

pub fn session_pk(sid: &str) -> String {
    format!("SESSION#{sid}")
}

pub fn sessions_gsi_pk(uid: &str) -> String {
    format!("USER#{uid}#SESSIONS")
}

/// Client-supplied session metadata.
#[derive(Debug, Clone, Default)]
pub struct DeviceInfo {
    pub platform: Option<Platform>,
    pub device_name: Option<String>,
}

impl DeviceInfo {
    /// From optional `X-Camstead-Platform` / `X-Camstead-Device-Name` headers.
    pub fn from_headers(headers: &http::HeaderMap) -> Self {
        let h = |n: &str| {
            headers
                .get(n)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        };
        Self {
            platform: h("x-camstead-platform").and_then(Platform::parse),
            device_name: h("x-camstead-device-name").map(|s| s.chars().take(60).collect()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SessionRow {
    pub sid: String,
    pub uid: String,
    pub secret_hash: String,
    pub prev_hash: Option<String>,
    pub prev_valid_until: i64,
    pub grace_wrapped: Option<String>,
    /// Legacy in-flight field read for up to 30 s across a deploy; never written.
    pub grace_secret: Option<String>,
    pub old_hashes: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: DateTime<Utc>,
    pub expires_at: i64,
    /// Only on items from before signing out deleted them.
    pub revoked: bool,
    pub platform: Option<Platform>,
    pub device_name: Option<String>,
}

/// Seals `new_secret` under `prev_secret` with AES-256-GCM so a DynamoDB read
/// cannot recover the rotated refresh token without presenting `prev_secret`.
fn wrap_grace(sid: &str, prev_secret: &str, new_secret: &str) -> Result<String, ApiError> {
    use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
    use aws_lc_rs::digest::{SHA256, digest};
    use base64::Engine as _;

    let key_material = digest(
        &SHA256,
        format!("camstead-grace-v1:{sid}:{prev_secret}").as_bytes(),
    );
    let nonce_material = digest(
        &SHA256,
        format!("camstead-grace-nonce:{sid}:{prev_secret}").as_bytes(),
    );
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, key_material.as_ref())
            .map_err(|_| ApiError::internal("grace key"))?,
    );
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&nonce_material.as_ref()[..12]);
    let mut in_out = new_secret.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(sid.as_bytes()),
        &mut in_out,
    )
    .map_err(|_| ApiError::internal("grace seal"))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(in_out))
}

fn unwrap_grace(sid: &str, prev_secret: &str, wrapped: &str) -> Option<String> {
    use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
    use aws_lc_rs::digest::{SHA256, digest};
    use base64::Engine as _;

    let mut in_out = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(wrapped)
        .ok()?;
    let key_material = digest(
        &SHA256,
        format!("camstead-grace-v1:{sid}:{prev_secret}").as_bytes(),
    );
    let nonce_material = digest(
        &SHA256,
        format!("camstead-grace-nonce:{sid}:{prev_secret}").as_bytes(),
    );
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key_material.as_ref()).ok()?);
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&nonce_material.as_ref()[..12]);
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(sid.as_bytes()),
            &mut in_out,
        )
        .ok()?;
    std::str::from_utf8(plain).ok().map(str::to_string)
}

fn parse_time(item: &Item, name: &str) -> DateTime<Utc> {
    ddb::get_s(item, name)
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_default()
}

impl SessionRow {
    fn from_item(item: &Item) -> Result<Self, ApiError> {
        Ok(Self {
            sid: ddb::req_s(item, "sid")?,
            uid: ddb::req_s(item, "uid")?,
            secret_hash: ddb::req_s(item, "secretHash")?,
            prev_hash: ddb::get_s(item, "prevHash").map(str::to_string),
            prev_valid_until: ddb::get_n(item, "prevValidUntil").unwrap_or(0),
            grace_wrapped: ddb::get_s(item, "graceWrapped").map(str::to_string),
            grace_secret: ddb::get_s(item, "graceSecret").map(str::to_string),
            old_hashes: ddb::get_list_s(item, "oldHashes"),
            created_at: parse_time(item, "createdAt"),
            last_used_at: parse_time(item, "lastUsedAt"),
            expires_at: ddb::get_n(item, "expiresAt").unwrap_or(0),
            revoked: ddb::get_bool(item, "revoked"),
            platform: ddb::get_s(item, "platform").and_then(Platform::parse),
            device_name: ddb::get_s(item, "deviceName").map(str::to_string),
        })
    }

    pub fn is_live(&self, now: i64) -> bool {
        !self.revoked && self.expires_at >= now
    }
}

/// Creates a session and returns the full `Session` response.
pub async fn issue(
    state: &AuthState,
    profile: &Profile,
    device: &DeviceInfo,
    is_new_user: bool,
) -> Result<Session, ApiError> {
    let now = state.clock.now();
    let now_s = now.timestamp();
    let sid = new_id();
    let secret = random_token(32);
    let mut item = ddb::key(session_pk(&sid), "SESSION");
    item.insert("sid".into(), ddb::s(&sid));
    item.insert("uid".into(), ddb::s(&profile.id));
    item.insert("secretHash".into(), ddb::s(sha256_hex(&secret)));
    item.insert(
        "createdAt".into(),
        ddb::s(camstead_platform::clock::rfc3339(now)),
    );
    item.insert(
        "lastUsedAt".into(),
        ddb::s(camstead_platform::clock::rfc3339(now)),
    );
    item.insert("expiresAt".into(), ddb::n(now_s + REFRESH_TTL_SECS));
    item.insert(
        ddb::TTL.into(),
        ddb::n(now_s + REFRESH_TTL_SECS + 7 * 24 * 3600),
    );
    item.insert("revoked".into(), ddb::b(false));
    item.insert(ddb::GSI1_PK.into(), ddb::s(sessions_gsi_pk(&profile.id)));
    item.insert(ddb::GSI1_SK.into(), ddb::s(&sid));
    if let Some(p) = device.platform {
        item.insert("platform".into(), ddb::s(p.as_str()));
    }
    if let Some(n) = &device.device_name {
        item.insert("deviceName".into(), ddb::s(n));
    }
    state
        .ddb
        .put_item()
        .table_name(&state.tables.identity)
        .set_item(Some(item))
        .send()
        .await
        .map_err(ddb::sdk_err("put session"))?;
    respond(state, profile, &sid, &secret, is_new_user)
}

/// Builds the `Session` response for an existing session id + secret.
pub fn respond(
    state: &AuthState,
    profile: &Profile,
    sid: &str,
    secret: &str,
    is_new_user: bool,
) -> Result<Session, ApiError> {
    let (access_token, exp) = mint_access(
        &state.keys,
        state.clock.as_ref(),
        &profile.id,
        sid,
        profile.kind,
    )?;
    Ok(Session {
        access_token,
        access_token_expires_at: DateTime::from_timestamp(exp, 0).unwrap_or_default(),
        refresh_token: format!("{sid}.{secret}"),
        is_new_user,
        // Sign-in answers carry no `terms` (`session.json`).
        user: User {
            terms: None,
            ..profile.to_user()
        },
    })
}

pub async fn get(state: &AuthState, sid: &str) -> Result<Option<SessionRow>, ApiError> {
    let out = state
        .ddb
        .get_item()
        .table_name(&state.tables.identity)
        .set_key(Some(ddb::key(session_pk(sid), "SESSION")))
        .consistent_read(true)
        .send()
        .await
        .map_err(ddb::sdk_err("get session"))?;
    out.item.as_ref().map(SessionRow::from_item).transpose()
}

fn split_token(token: &str) -> Result<(&str, &str), ApiError> {
    token
        .split_once('.')
        .filter(|(sid, secret)| {
            !sid.is_empty() && sid.len() <= 64 && secret.len() >= 20 && secret.len() <= 128
        })
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized))
}

/// Outcome of presenting a refresh token.
pub struct Refreshed {
    pub uid: String,
    pub sid: String,
    pub secret: String,
}

/// Validates a refresh token without rotating it (used by merge to prove
/// ownership of the guest session).
pub async fn validate(state: &AuthState, token: &str) -> Result<SessionRow, ApiError> {
    let (sid, secret) = split_token(token)?;
    let now = state.clock.now_secs();
    let row = get(state, sid)
        .await?
        .filter(|r| r.is_live(now))
        .ok_or_else(|| ApiError::new(ErrorCode::SessionRevoked))?;
    let h = sha256_hex(secret);
    let in_grace =
        row.prev_hash.as_deref().is_some_and(|p| ct_eq(p, &h)) && now <= row.prev_valid_until;
    if ct_eq(&row.secret_hash, &h) || in_grace {
        Ok(row)
    } else {
        Err(ApiError::new(ErrorCode::Unauthorized))
    }
}

/// Rotates a refresh token (see module docs).
pub async fn refresh(state: &AuthState, token: &str) -> Result<Refreshed, ApiError> {
    let (sid, secret) = split_token(token)?;
    let h = sha256_hex(secret);
    for _ in 0..3 {
        let now = state.clock.now();
        let now_s = now.timestamp();
        let row = get(state, sid)
            .await?
            .ok_or_else(|| ApiError::new(ErrorCode::SessionRevoked))?;
        if !row.is_live(now_s) {
            return Err(ApiError::new(ErrorCode::SessionRevoked));
        }
        if ct_eq(&row.secret_hash, &h) {
            let new_secret = random_token(32);
            let wrapped = wrap_grace(sid, secret, &new_secret)?;
            let mut old = vec![h.clone()];
            old.extend(row.old_hashes.iter().take(OLD_HASHES_KEPT - 1).cloned());
            let result = state
                .ddb
                .update_item()
                .table_name(&state.tables.identity)
                .set_key(Some(ddb::key(session_pk(sid), "SESSION")))
                .update_expression(
                    "SET secretHash = :nh, prevHash = :h, prevValidUntil = :pvu, graceWrapped = :gw, oldHashes = :old, \
                     lastUsedAt = :now, expiresAt = :exp, #ttl = :ttl REMOVE graceSecret",
                )
                .condition_expression("secretHash = :h AND revoked = :f")
                .expression_attribute_names("#ttl", ddb::TTL)
                .expression_attribute_values(":nh", ddb::s(sha256_hex(&new_secret)))
                .expression_attribute_values(":h", ddb::s(&h))
                .expression_attribute_values(":pvu", ddb::n(now_s + GRACE_SECS))
                .expression_attribute_values(":gw", ddb::s(wrapped))
                .expression_attribute_values(":old", AttributeValue::L(old.into_iter().map(AttributeValue::S).collect()))
                .expression_attribute_values(":now", ddb::s(camstead_platform::clock::rfc3339(now)))
                .expression_attribute_values(":exp", ddb::n(now_s + REFRESH_TTL_SECS))
                .expression_attribute_values(":ttl", ddb::n(now_s + REFRESH_TTL_SECS + 7 * 24 * 3600))
                .expression_attribute_values(":f", ddb::b(false))
                .send()
                .await;
            match result {
                Ok(_) => {
                    return Ok(Refreshed {
                        uid: row.uid,
                        sid: sid.to_string(),
                        secret: new_secret,
                    });
                }
                // Someone rotated first; loop and take the grace path.
                Err(e) if ddb::is_conditional_failure(&e) => continue,
                Err(e) => return Err(ApiError::internal(format!("rotate session: {e:?}"))),
            }
        }
        let is_prev = row.prev_hash.as_deref().is_some_and(|p| ct_eq(p, &h));
        if is_prev && now_s <= row.prev_valid_until {
            let grace = row
                .grace_wrapped
                .as_deref()
                .and_then(|w| unwrap_grace(sid, secret, w))
                .or(row.grace_secret);
            if let Some(grace) = grace {
                return Ok(Refreshed {
                    uid: row.uid,
                    sid: sid.to_string(),
                    secret: grace,
                });
            }
        }
        if is_prev || row.old_hashes.iter().any(|o| ct_eq(o, &h)) {
            tracing::warn!(sid = %sid, "refresh token reuse; revoking session");
            revoke(state, sid).await?;
            return Err(ApiError::new(ErrorCode::SessionRevoked));
        }
        return Err(ApiError::new(ErrorCode::Unauthorized));
    }
    Err(ApiError::internal("refresh: too much contention"))
}

/// Ends a session: its record is deleted. Nothing needs a marker: a refresh
/// token whose session isn't there answers `session_revoked`, whichever of
/// its secrets is shown, and a refresh racing with this writes nothing back
/// (its update needs the record's current secret).
pub async fn revoke(state: &AuthState, sid: &str) -> Result<(), ApiError> {
    state
        .ddb
        .delete_item()
        .table_name(&state.tables.identity)
        .set_key(Some(ddb::key(session_pk(sid), "SESSION")))
        .send()
        .await
        .map_err(ddb::sdk_err("delete session"))?;
    Ok(())
}

/// Every session of a user (GSI, eventually consistent).
pub async fn list(state: &AuthState, uid: &str) -> Result<Vec<SessionRow>, ApiError> {
    let mut rows = Vec::new();
    let mut start = None;
    loop {
        let out = state
            .ddb
            .query()
            .table_name(&state.tables.identity)
            .index_name(ddb::GSI1)
            .key_condition_expression("gsi1pk = :pk")
            .expression_attribute_values(":pk", ddb::s(sessions_gsi_pk(uid)))
            .set_exclusive_start_key(start)
            .send()
            .await
            .map_err(ddb::sdk_err("list sessions"))?;
        for item in out.items() {
            rows.push(SessionRow::from_item(item)?);
        }
        match out.last_evaluated_key() {
            Some(k) if !k.is_empty() => start = Some(k.clone()),
            _ => break,
        }
    }
    Ok(rows)
}

/// Ends every session of a user.
pub async fn revoke_all(state: &AuthState, uid: &str) -> Result<(), ApiError> {
    for row in list(state, uid).await? {
        revoke(state, &row.sid).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grace_secret_is_sealed_under_previous_secret_and_bound_to_sid() {
        let prev = random_token(32);
        let next = random_token(32);
        let wrapped = wrap_grace("sid-1", &prev, &next).unwrap();
        assert!(!wrapped.contains(&next));
        assert_eq!(
            unwrap_grace("sid-1", &prev, &wrapped).as_deref(),
            Some(next.as_str())
        );
        assert_eq!(unwrap_grace("sid-2", &prev, &wrapped), None, "bound to sid");
        assert_eq!(unwrap_grace("sid-1", "wrong-prev", &wrapped), None);
    }
}
