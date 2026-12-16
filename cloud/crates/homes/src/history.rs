//! §6 the cloud alert history (`contracts/homes.md`: the last day free, 30
//! days with Plus). Hubs leave the
//! alerts they push, sealed with a key only the home's owners and admins
//! have; anyone who can compute the stream id reads them back. Entries are
//! kept the owner plan's `alertHistoryDays` from their own time.

use camstead_domain::Timestamp;
use camstead_domain::homes::{HistoryEntry, HistoryPage, HistoryUpload, HistoryUploaded};
use camstead_domain::plans::{Entitlements, Features};
use camstead_platform::Response;
use camstead_platform::body::json;
use camstead_platform::error::{ApiError, ErrorCode};
use chrono::DateTime;
use serde::Deserialize;

use crate::C;
use crate::store::HistoryRecord;

/// How far ahead of the cloud's clock an entry may be (a hub's clock).
pub(crate) const FUTURE_SECS: i64 = 300;

/// How long a stream stays its hub's after the last upload: past every
/// entry's own retention, then nothing of it is left.
const BOUND_SECS: i64 = 90 * 86_400;

/// How many days the plan keeps alerts: a paid plan's own days, and
/// the last day for free (or a plan that isn't paid now; ADR 0016,
/// amendment 2026-12-04).
pub fn history_days(e: &Entitlements) -> u32 {
    let free = Features::FREE.alert_history_days;
    if e.is_paid() {
        e.features.alert_history_days.max(free)
    } else {
        free
    }
}

/// 22 characters of base64url (128 bits).
fn valid_stream(s: &str) -> bool {
    s.len() == 22
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_entry_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The day's quotas: entries per hub, then per owner account (a UTC day,
/// larger on a paid plan). Past either, `429` with `Retry-After` to
/// midnight UTC and nothing is kept. Refused entries still count.
async fn quota(
    st: &crate::HomesState,
    hub_id: &str,
    account: &str,
    plan: &Entitlements,
    sent: u32,
    now: i64,
) -> Result<(), ApiError> {
    let l = &st.limits;
    let (per_hub, per_account) = if plan.is_paid() {
        (l.history_per_hub_day_paid, l.history_per_account_day_paid)
    } else {
        (l.history_per_hub_day, l.history_per_account_day)
    };
    for (scope, key, limit) in [
        ("history_hub", hub_id, per_hub),
        ("history_acct", account, per_account),
    ] {
        let taken = st.rate.take(scope, key, sent, limit, 86_400, now).await?;
        if taken.allowed < sent {
            tracing::info!(hub = %hub_id, scope, "history: daily quota reached");
            return Err(ApiError::rate_limited(taken.retry_after));
        }
    }
    Ok(())
}

/// `POST /v1/homes/history` (hub-signed).
pub async fn upload(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let hub_id = st.hub(&ctx).await?;
    let (account, plan) = st.owner_plan(&hub_id).await?;
    let days = history_days(&plan);
    if days == 0 {
        return Err(ApiError::new(ErrorCode::PlanRequired));
    }
    let req: HistoryUpload = ctx.json()?;
    if !valid_stream(&req.stream) {
        return Err(ApiError::bad_request("Invalid stream"));
    }
    if req.entries.is_empty() || req.entries.len() > st.limits.history_batch {
        return Err(ApiError::bad_request(format!(
            "Send 1 to {} entries",
            st.limits.history_batch
        )));
    }
    let sent = req.entries.len() as u32;
    let now = st.clock.now_secs();
    let keep = i64::from(days) * 86_400;
    let mut records = Vec::new();
    for e in req.entries {
        let sealed_ok = e.sealed.len() <= 12_000
            && camstead_platform::ed25519::decode_b64url(&e.sealed).is_some_and(|b| b.len() > 28);
        if !valid_entry_id(&e.id) || !sealed_ok {
            return Err(ApiError::bad_request("Invalid entry"));
        }
        if e.at.timestamp() > now + FUTURE_SECS {
            return Err(ApiError::bad_request("Entry from the future"));
        }
        let expires_at = e.at.timestamp() + keep;
        // An entry already past its retention isn't kept.
        if expires_at > now {
            records.push(HistoryRecord {
                id: e.id,
                at: e.at,
                sealed: e.sealed,
                expires_at,
            });
        }
    }
    quota(st, &hub_id, &account, &plan, sent, now).await?;
    if !st
        .store
        .bind_stream(&req.stream, &hub_id, now + BOUND_SECS)
        .await?
    {
        tracing::info!(hub = %hub_id, "history: another hub's stream");
        return Err(ApiError::forbidden());
    }
    if !records.is_empty() {
        st.store.put_history(&req.stream, &records).await?;
    }
    // The hub tells its phones how long the plan keeps alerts.
    json(&HistoryUploaded { days })
}

#[derive(Deserialize)]
struct PageQuery {
    before: Option<String>,
    limit: Option<usize>,
}

/// `GET /v1/history/{stream}?before=&limit=`: newest first.
pub async fn read(ctx: C) -> Result<Response, ApiError> {
    let st = &ctx.state;
    let now = st.clock.now_secs();
    st.rate
        .hit(
            "history_ip",
            ctx.source_ip(),
            st.limits.history_reads_per_ip_minute,
            60,
            now,
        )
        .await?;
    let stream = ctx.param("stream")?.to_string();
    if !valid_stream(&stream) {
        return Err(ApiError::not_found());
    }
    let q: PageQuery = ctx.query()?;
    let limit = q.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::bad_request("limit is 1 to 100"));
    }
    let before: Option<Timestamp> = match q.before.as_deref().filter(|s| !s.is_empty()) {
        Some(raw) => Some(
            DateTime::parse_from_rfc3339(raw)
                .map_err(|_| ApiError::bad_request("Invalid before"))?
                .with_timezone(&chrono::Utc),
        ),
        None => None,
    };
    let records = st
        .store
        .history(&stream, before.map(|b| b.timestamp_millis()), limit, now)
        .await?;
    let next_before = (records.len() == limit)
        .then(|| records.last().map(|r| r.at))
        .flatten();
    json(&HistoryPage {
        entries: records
            .into_iter()
            .map(|r| HistoryEntry {
                id: r.id,
                at: r.at,
                sealed: r.sealed,
            })
            .collect(),
        next_before,
    })
}
