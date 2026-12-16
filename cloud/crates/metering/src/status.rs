//! The rules of the free relay allowance (ADR 0015, `contracts/relay.md`),
//! as pure functions: calendar months (UTC), the state a home is in, who
//! gets TURN credentials, and the monthly budget estimate.

use camstead_domain::relay::{RelayState, RelayStatus};
use chrono::{DateTime, Datelike as _, NaiveDate, TimeZone as _, Utc};

use crate::allowance::Allowance;

/// Free relay per home per month: 1 GB (decimal, as Cloudflare bills).
pub const FREE_RELAY_BYTES: u64 = 1_000_000_000;
/// After the allowance, controls, events and snapshots keep working
/// within this much more relay a month; past it, credentials are revoked.
pub const CONTROL_BUDGET_BYTES: u64 = 100_000_000;
/// `warning` from this share of the allowance.
pub const WARNING_PERCENT: u64 = 80;
/// Cloudflare Realtime's free egress a month (1,000 GB, account-wide).
pub const CLOUDFLARE_FREE_BYTES: u64 = 1_000_000_000_000;
/// $0.05 per GB past the free 1,000 GB = 1 micro-dollar per 20,000 bytes.
pub const BYTES_PER_MICRO_USD: u64 = 20_000;
/// The free-relay budget when SSM `relay/budget_usd` is absent.
pub const DEFAULT_BUDGET_USD: f64 = 50.0;

/// `2026-10` for any time in October 2026 (UTC).
pub fn month_key(now: DateTime<Utc>) -> String {
    format!("{:04}-{:02}", now.year(), now.month())
}

fn first_of(year: i32, month: u32) -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(year, month, 1)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|d| Utc.from_utc_datetime(&d))
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

/// 00:00 UTC on the 1st of `now`'s month.
pub fn month_start(now: DateTime<Utc>) -> DateTime<Utc> {
    first_of(now.year(), now.month())
}

/// 00:00 UTC on the 1st of the next month (`resetsAt`).
pub fn next_month_start(now: DateTime<Utc>) -> DateTime<Utc> {
    if now.month() == 12 {
        first_of(now.year() + 1, 1)
    } else {
        first_of(now.year(), now.month() + 1)
    }
}

/// The month before `month_key(now)`.
pub fn previous_month_key(now: DateTime<Utc>) -> String {
    month_key(month_start(now) - chrono::Duration::days(1))
}

/// What a home gets this month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub status: RelayStatus,
    /// Whether to hand out TURN credentials.
    pub turn: bool,
}

/// The home's state, given what it used this month, its allowance and the
/// budget guard:
/// 1. `paused` (free homes, while the budget guard is on): no TURN;
/// 2. `limited` from the allowance: TURN only within the control budget;
/// 3. `warning` from 80 %;
/// 4. else `ok`.
pub fn decide(
    used_bytes: u64,
    allowance: &Allowance,
    paused: bool,
    control_bytes: u64,
    now: DateTime<Utc>,
) -> Decision {
    let limit = allowance.limit_bytes;
    let (state, turn) = if paused && allowance.free {
        (RelayState::Paused, false)
    } else if used_bytes >= limit {
        (
            RelayState::Limited,
            !past_control(used_bytes, allowance, control_bytes),
        )
    } else if u128::from(used_bytes) * 100 >= u128::from(limit) * u128::from(WARNING_PERCENT) {
        (RelayState::Warning, true)
    } else {
        (RelayState::Ok, true)
    };
    Decision {
        status: RelayStatus {
            state,
            used_bytes: Some(used_bytes),
            limit_bytes: Some(limit),
            resets_at: Some(next_month_start(now)),
        },
        turn,
    }
}

/// True once a home has used its allowance and the control budget: its
/// credentials are revoked and no new ones are given.
pub fn past_control(used_bytes: u64, allowance: &Allowance, control_bytes: u64) -> bool {
    used_bytes >= allowance.limit_bytes.saturating_add(control_bytes)
}

/// The month's estimated spend in micro-dollars:
/// `max(0, all relayed bytes − 1,000 GB) × $0.05/GB`.
pub fn estimate_micro_usd(total_bytes: u64) -> u64 {
    total_bytes.saturating_sub(CLOUDFLARE_FREE_BYTES) / BYTES_PER_MICRO_USD
}

/// A budget in dollars as micro-dollars (negative or NaN = 0).
pub fn budget_micro_usd(budget_usd: f64) -> u64 {
    if budget_usd.is_finite() && budget_usd > 0.0 {
        (budget_usd * 1_000_000.0).round() as u64
    } else {
        0
    }
}

/// The budget guard: free relay pauses once the estimate passes the budget.
pub fn over_budget(total_bytes: u64, budget_usd: f64) -> bool {
    estimate_micro_usd(total_bytes) > budget_micro_usd(budget_usd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    const FREE: Allowance = Allowance::FREE;
    const PAID: Allowance = Allowance {
        limit_bytes: 20 * FREE_RELAY_BYTES,
        free: false,
    };

    #[test]
    fn months_are_calendar_months_in_utc() {
        let t = at("2026-10-09T12:00:00Z");
        assert_eq!(month_key(t), "2026-10");
        assert_eq!(month_start(t), at("2026-10-01T00:00:00Z"));
        assert_eq!(next_month_start(t), at("2026-11-01T00:00:00Z"));
        assert_eq!(previous_month_key(t), "2026-09");
        // The last instant of a month and the first of the next.
        let end = at("2026-10-31T23:59:59.999Z");
        assert_eq!(month_key(end), "2026-10");
        assert_eq!(next_month_start(end), at("2026-11-01T00:00:00Z"));
        let start = at("2026-11-01T00:00:00Z");
        assert_eq!(month_key(start), "2026-11");
        assert_eq!(month_start(start), start);
        // Local midnight elsewhere is still the old month in UTC.
        let tokyo = at("2026-11-01T08:30:00+09:00");
        assert_eq!(month_key(tokyo), "2026-10");
        // December rolls the year; January looks back to December.
        let dec = at("2026-12-15T00:00:00Z");
        assert_eq!(next_month_start(dec), at("2027-01-01T00:00:00Z"));
        assert_eq!(previous_month_key(at("2027-01-01T00:00:00Z")), "2026-12");
        assert_eq!(month_key(at("2028-02-29T23:00:00Z")), "2028-02");
    }

    #[test]
    fn states_follow_the_allowance() {
        let now = at("2026-10-09T12:00:00Z");
        let d = |used, allowance: &Allowance, paused| {
            let d = decide(used, allowance, paused, CONTROL_BUDGET_BYTES, now);
            (d.status.state, d.turn)
        };
        assert_eq!(d(0, &FREE, false), (RelayState::Ok, true));
        assert_eq!(d(799_999_999, &FREE, false), (RelayState::Ok, true));
        assert_eq!(d(800_000_000, &FREE, false), (RelayState::Warning, true));
        assert_eq!(d(999_999_999, &FREE, false), (RelayState::Warning, true));
        // At the limit: controls keep their budget.
        assert_eq!(d(1_000_000_000, &FREE, false), (RelayState::Limited, true));
        assert_eq!(d(1_099_999_999, &FREE, false), (RelayState::Limited, true));
        // Control budget spent: no TURN.
        assert_eq!(d(1_100_000_000, &FREE, false), (RelayState::Limited, false));
        assert_eq!(d(u64::MAX, &FREE, false), (RelayState::Limited, false));
        // The budget guard pauses free homes whatever they used...
        assert_eq!(d(0, &FREE, true), (RelayState::Paused, false));
        assert_eq!(d(1_050_000_000, &FREE, true), (RelayState::Paused, false));
        // ...but never paid relay.
        assert_eq!(d(1_050_000_000, &PAID, true), (RelayState::Ok, true));
        assert_eq!(d(16_000_000_000, &PAID, true), (RelayState::Warning, true));

        let full = decide(820_000_000, &FREE, false, CONTROL_BUDGET_BYTES, now);
        assert_eq!(
            full.status,
            RelayStatus {
                state: RelayState::Warning,
                used_bytes: Some(820_000_000),
                limit_bytes: Some(1_000_000_000),
                resets_at: Some(at("2026-11-01T00:00:00Z")),
            }
        );
    }

    #[test]
    fn control_budget_is_on_top_of_the_allowance() {
        assert!(!past_control(1_099_999_999, &FREE, CONTROL_BUDGET_BYTES));
        assert!(past_control(1_100_000_000, &FREE, CONTROL_BUDGET_BYTES));
        assert!(!past_control(1_100_000_000, &PAID, CONTROL_BUDGET_BYTES));
        let huge = Allowance {
            limit_bytes: u64::MAX,
            free: false,
        };
        assert!(!past_control(u64::MAX - 1, &huge, CONTROL_BUDGET_BYTES));
    }

    #[test]
    fn the_budget_counts_only_past_cloudflares_free_1000_gb() {
        assert_eq!(estimate_micro_usd(0), 0);
        assert_eq!(estimate_micro_usd(CLOUDFLARE_FREE_BYTES), 0);
        // 1 GB over = $0.05.
        assert_eq!(
            estimate_micro_usd(CLOUDFLARE_FREE_BYTES + 1_000_000_000),
            50_000
        );
        // 2,000 GB in all = 1,000 GB billed = $50: not past a $50 budget.
        assert_eq!(estimate_micro_usd(2 * CLOUDFLARE_FREE_BYTES), 50_000_000);
        assert!(!over_budget(2 * CLOUDFLARE_FREE_BYTES, 50.0));
        assert!(over_budget(2 * CLOUDFLARE_FREE_BYTES + 20_000, 50.0));
        // A $0 budget pauses as soon as anything is billed.
        assert!(!over_budget(CLOUDFLARE_FREE_BYTES, 0.0));
        assert!(over_budget(CLOUDFLARE_FREE_BYTES + 20_000, 0.0));
        assert_eq!(budget_micro_usd(-5.0), 0);
        assert_eq!(budget_micro_usd(f64::NAN), 0);
        assert_eq!(budget_micro_usd(12.345678), 12_345_678);
    }
}
