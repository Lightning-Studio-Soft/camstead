//! §4 encrypted hub backups (Plus; `contracts/homes.md`, ADR 0028).
//!
//! The hub seals its configuration with a key derived from the owner's
//! recovery code; the cloud keeps bytes it can't open, one backup per hub.
//! A backup stays restorable while the account's plan includes backups,
//! then [`RETENTION_SECS`] from when it was last seen paid (ADR 0016 §6);
//! after that it is deleted the next time the account looks.

use camstead_domain::Timestamp;
use camstead_domain::homes::{Backup, BackupList, BackupUpload};
use camstead_domain::plans::{Entitlements, PlanState};
use camstead_platform::Response;
use camstead_platform::body::json;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::router::no_content;
use chrono::Duration;

use crate::store::{BackupRecord, HomeStore};
use crate::{C, HomesState, name, valid_hub_id};

/// How long a backup outlives the plan (90 days of 86,400 s, in UTC).
pub const RETENTION_SECS: i64 = 90 * 86_400;

/// The paid-seen time is refreshed at most this often.
const SEEN_REFRESH_SECS: i64 = 86_400;

/// Whether the plan includes backups now.
pub fn includes_backups(e: &Entitlements) -> bool {
    e.features.hub_backup && e.is_paid()
}

/// The plan lasts, or its store is still trying to charge for it (`hold`):
/// it hasn't ended.
fn plan_lasts(e: &Entitlements) -> bool {
    includes_backups(e) || e.state == PlanState::Hold
}

/// When the plan ended: the later of when the account was last seen with it
/// (the daily sweep looks) and the end of its last period. A refund ends it
/// there and then, whatever was left of the period.
fn plan_ended(b: &BackupRecord, plan: &Entitlements, now: Timestamp) -> Timestamp {
    let period = match plan.state {
        PlanState::Refunded => None,
        _ => plan.expires_at.filter(|e| *e <= now).or(b.paid_until),
    };
    period.map_or(b.paid_seen_at, |p| p.max(b.paid_seen_at))
}

/// `None` while the plan lasts and the hub is linked; else when the backup
/// stops being restorable: 90 days after the plan ended, or after the hub
/// was unlinked from the account, whichever comes first.
pub fn restorable_until(
    b: &BackupRecord,
    plan: &Entitlements,
    now: Timestamp,
) -> Option<Timestamp> {
    let keep = Duration::seconds(RETENTION_SECS);
    let plan_end = (!plan_lasts(plan)).then(|| plan_ended(b, plan, now) + keep);
    let unlinked = b.unlinked_at.map(|u| u + keep);
    match (plan_end, unlinked) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

fn key_id(raw: &str) -> Result<String, ApiError> {
    let ok = raw.len() == 16
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok {
        return Err(ApiError::bad_request("Invalid keyId"));
    }
    Ok(raw.to_string())
}

/// `PUT /v1/homes/backup` (hub-signed).
pub async fn upload(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let (account, plan) = st.owner_plan(&hub_id).await?;
    if !includes_backups(&plan) {
        return Err(ApiError::new(ErrorCode::PlanRequired));
    }
    let req: BackupUpload = ctx.json()?;
    let sealed = camstead_platform::ed25519::decode_b64url(&req.sealed)
        .ok_or_else(|| ApiError::bad_request("Invalid sealed"))?;
    if sealed.len() > st.limits.backup_max_bytes {
        return Err(ApiError::new(ErrorCode::PayloadTooLarge));
    }
    // A nonce, a tag and something sealed.
    if sealed.len() <= 12 + 16 {
        return Err(ApiError::bad_request("Invalid sealed"));
    }
    let now = st.now();
    let rec = BackupRecord {
        hub_id: hub_id.clone(),
        account_id: account,
        hub_name: name(&req.hub_name, 64, "Home")?,
        key_id: key_id(&req.key_id)?,
        cameras: req.cameras.min(10_000),
        bytes: sealed.len() as u64,
        sealed: req.sealed.trim().trim_end_matches('=').to_string(),
        uploaded_at: now,
        paid_seen_at: now,
        paid_until: plan.expires_at,
        unlinked_at: None,
    };
    st.store.put_backup(&rec).await?;
    tracing::info!(hub = %hub_id, bytes = rec.bytes, "backup stored");
    json(&rec.meta(None))
}

/// What's left of a backup now, from its owner's plan: its
/// `restorableUntil`, or `None` once it's gone (and then it's deleted).
/// First its dates are brought up to date: when the account was last seen
/// with the plan, and since when its hub isn't linked to the account. Both
/// the reads here and the daily sweep ([`crate::sweep`]) come through this.
pub async fn settle(
    store: &dyn HomeStore,
    rec: &BackupRecord,
    plan: &Entitlements,
    now: Timestamp,
) -> Result<Option<Option<Timestamp>>, ApiError> {
    let linked = store
        .link(&rec.hub_id)
        .await?
        .is_some_and(|l| l.account_id == rec.account_id);
    let mut next = rec.clone();
    next.unlinked_at = if linked {
        None
    } else {
        rec.unlinked_at.or(Some(now))
    };
    if plan_lasts(plan) && (now - rec.paid_seen_at).num_seconds() >= SEEN_REFRESH_SECS {
        next.paid_seen_at = now;
        next.paid_until = plan.expires_at;
    }
    let until = restorable_until(&next, plan, now);
    if until.is_some_and(|u| now >= u) {
        // Only the backup that was looked at: one uploaded since stays.
        if store.expire_backup(rec).await? {
            tracing::info!(hub = %rec.hub_id, "backup expired");
        }
        return Ok(None);
    }
    if next != *rec {
        store.update_backup(rec, &next).await?;
    }
    Ok(Some(until))
}

/// `GET /v1/me/backups` (signed in), newest first.
pub async fn list(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let plan = st.entitlements.entitlements(&me.user_id).await?;
    let mut backups = Vec::new();
    for rec in st.store.backups_of(&me.user_id).await? {
        if let Some(until) = settle(st.store.as_ref(), &rec, &plan, st.now()).await? {
            backups.push(rec.meta(until));
        }
    }
    backups.sort_by_key(|a| std::cmp::Reverse(a.uploaded_at));
    json(&BackupList { backups })
}

/// The account's backup of `{hubId}`, still restorable, or `404`.
async fn mine(
    st: &HomesState,
    ctx: &C,
    account: &str,
) -> Result<(BackupRecord, Option<Timestamp>), ApiError> {
    let hub_id = ctx.param("hubId")?;
    if !valid_hub_id(hub_id) {
        return Err(ApiError::not_found());
    }
    let rec = st
        .store
        .backup(hub_id)
        .await?
        .filter(|b| b.account_id == account)
        .ok_or_else(ApiError::not_found)?;
    let plan = st.entitlements.entitlements(account).await?;
    let until = settle(st.store.as_ref(), &rec, &plan, st.now())
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((rec, until))
}

/// `GET /v1/me/backups/{hubId}` (signed in).
pub async fn fetch(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let (rec, until) = mine(st, &ctx, &me.user_id).await?;
    json(&Backup {
        meta: rec.meta(until),
        sealed: rec.sealed,
    })
}

/// `DELETE /v1/me/backups/{hubId}` (signed in).
pub async fn remove(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let me = st.account(&ctx)?;
    let hub_id = ctx.param("hubId")?;
    let rec = st
        .store
        .backup(hub_id)
        .await?
        .filter(|b| b.account_id == me.user_id)
        .ok_or_else(ApiError::not_found)?;
    st.store.delete_backup(&rec.hub_id).await?;
    no_content()
}

#[cfg(test)]
mod tests {
    use camstead_domain::plans::{Features, Plan};
    use chrono::{DateTime, Utc};

    use super::*;

    fn t(s: &str) -> Timestamp {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn rec(seen: &str, until: Option<&str>) -> BackupRecord {
        BackupRecord {
            hub_id: "h".into(),
            account_id: "a".into(),
            hub_name: "Home".into(),
            key_id: "IDwHxneE3DPWEXdc".into(),
            cameras: 1,
            bytes: 100,
            sealed: String::new(),
            uploaded_at: t(seen),
            paid_seen_at: t(seen),
            paid_until: until.map(t),
            unlinked_at: None,
        }
    }

    fn plan(state: PlanState, expires: Option<&str>) -> Entitlements {
        let mut e = Entitlements::free();
        e.plan = Plan::Plus;
        e.state = state;
        e.features = match state {
            PlanState::Active | PlanState::Trial | PlanState::Grace => Features::PLUS,
            _ => Features::FREE,
        };
        e.expires_at = expires.map(t);
        e
    }

    const LATER: &str = "2027-06-01T00:00:00Z";

    #[test]
    fn restorable_while_paid_then_90_days() {
        let r = rec("2026-10-01T03:00:00Z", Some("2026-10-31T03:00:00Z"));
        let now = t(LATER);
        for state in [PlanState::Active, PlanState::Trial, PlanState::Grace] {
            assert_eq!(restorable_until(&r, &plan(state, None), now), None);
        }
        // The store still tries to charge: the plan hasn't ended.
        assert_eq!(
            restorable_until(&r, &plan(PlanState::Hold, None), now),
            None
        );
        // The period's end counts, not only the last upload.
        assert_eq!(
            restorable_until(&r, &Entitlements::free(), now),
            Some(t("2026-10-31T03:00:00Z") + Duration::days(90))
        );
        // The plan's own last period, when it's later than the one known.
        let ended = plan(PlanState::Expired, Some("2027-05-01T00:00:00Z"));
        assert_eq!(
            restorable_until(&r, &ended, now),
            Some(t("2027-05-01T00:00:00Z") + Duration::days(90))
        );
        // Lifetime (no end) that was refunded: from when it was last seen.
        let r = rec("2026-10-01T03:00:00Z", None);
        assert_eq!(
            restorable_until(&r, &plan(PlanState::Refunded, None), now),
            Some(t("2026-12-30T03:00:00Z"))
        );
        // A refunded year doesn't keep the backup for the rest of it.
        let r = rec("2026-10-01T03:00:00Z", Some("2027-10-01T03:00:00Z"));
        let refunded = plan(PlanState::Refunded, Some("2027-10-01T03:00:00Z"));
        assert_eq!(
            restorable_until(&r, &refunded, now),
            Some(t("2026-12-30T03:00:00Z"))
        );
    }

    #[test]
    fn an_unlinked_hubs_backup_lasts_90_days_even_on_a_paid_plan() {
        let mut r = rec("2026-10-01T03:00:00Z", None);
        r.unlinked_at = Some(t("2026-11-01T00:00:00Z"));
        let now = t(LATER);
        let unlinked = t("2026-11-01T00:00:00Z") + Duration::days(90);
        assert_eq!(
            restorable_until(&r, &plan(PlanState::Active, None), now),
            Some(unlinked)
        );
        // The plan ended before: the earlier of the two.
        assert_eq!(
            restorable_until(&r, &Entitlements::free(), now),
            Some(t("2026-12-30T03:00:00Z"))
        );
    }

    /// 90 days are 90 × 86,400 s in UTC: a US DST change (2026-11-01, New
    /// York) in between moves nothing.
    #[test]
    fn retention_ignores_daylight_saving() {
        let r = rec("2026-10-31T23:30:00Z", Some("2026-10-31T23:30:00Z"));
        let until = restorable_until(&r, &Entitlements::free(), t(LATER)).unwrap();
        assert_eq!((until - r.paid_seen_at).num_seconds(), 90 * 86_400);
        assert_eq!(until, t("2027-01-29T23:30:00Z"));
    }
}
