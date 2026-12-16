//! The metering pass (an EventBridge-scheduled Lambda in AWS every 2
//! minutes, a tokio interval in the local server):
//!
//! 1. Read what the whole account relayed since the 1st in one request
//!    ([`crate::usage::UsageSource::account`]): the total, and every hub's
//!    share. Hubs nearing an allowance are then read alone, for the exact
//!    number. How many hubs there are, and what they call themselves,
//!    doesn't change what is read.
//! 2. The budget guard: estimate the month's spend from the account's total
//!    (`max(0, total GB − 1,000) × $0.05`); past the budget, set `paused`
//!    and revoke every free hub's credentials. Under it again (a raised
//!    budget), clear `paused`.
//! 3. Revoke the live credentials of hubs past their allowance plus the
//!    control budget, the fastest growing first.
//! 4. Note when every hub was last read: free relay stops when that gets
//!    old ([`crate::ice`]).
//!
//! When the account can't be read, hubs are read one by one, longest unread
//! first. Months are keyed `yyyy-mm` (UTC), so the 1st starts from zero: no
//! usage, no pause; a hub still using last month's credentials is found by
//! its identifier. A failed read keeps the last reading; a failed
//! revocation is retried on the next pass.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use camstead_relay::turn::TurnProvider;
use futures::StreamExt as _;
use serde::Serialize;

use crate::allowance::{Allowance, Allowances};
use crate::status::{
    CONTROL_BUDGET_BYTES, DEFAULT_BUDGET_USD, FREE_RELAY_BYTES, decide, estimate_micro_usd,
    month_key, month_start, over_budget, past_control, previous_month_key,
};
use crate::store::{HubUsage, MeterState, MeteringStore, MonthState};
use crate::usage::{AccountUsage, UsageSource, tags};

pub struct Poller {
    pub store: Arc<dyn MeteringStore>,
    pub usage: Arc<dyn UsageSource>,
    pub provider: Arc<dyn TurnProvider>,
    pub allowances: Arc<dyn Allowances>,
    pub clock: Arc<dyn Clock>,
    /// Free-relay budget for the month, in dollars.
    pub budget_usd: f64,
    pub control_bytes: u64,
    /// Reads, writes and revocations in flight at once.
    pub concurrency: usize,
    /// Hubs read alone per pass. Cloudflare's GraphQL quota is 300 queries
    /// per 5 minutes per token, and the account read counts as two.
    pub max_reads: usize,
    /// Credentials revoked per pass; the rest wait for the next one.
    pub max_revokes: usize,
}

/// How often the deployed pass runs (`template.yaml`).
pub const PASS_SECS: i64 = 120;
/// Three passes of these fit Cloudflare's 300 queries per 5 minutes.
pub const DEFAULT_MAX_READS: usize = 90;
pub const DEFAULT_MAX_REVOKES: usize = 10_000;
/// A hub past this much is read alone too: the account read is sampled.
pub const EXACT_FROM_BYTES: u64 = FREE_RELAY_BYTES / 2;
/// Every hub's allowance is settled this often even when its usage didn't
/// change (a plan bought meanwhile gives charged top-ups back).
pub const SETTLE_SECS: i64 = 55 * 60;
/// Usage shows up in analytics a little after it happens: a hub counts as
/// read for good once it was read this long after its last expiry.
const ANALYTICS_LAG_SECS: i64 = 600;

impl Poller {
    pub fn new(
        store: Arc<dyn MeteringStore>,
        usage: Arc<dyn UsageSource>,
        provider: Arc<dyn TurnProvider>,
        allowances: Arc<dyn Allowances>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            usage,
            provider,
            allowances,
            clock,
            budget_usd: DEFAULT_BUDGET_USD,
            control_bytes: CONTROL_BUDGET_BYTES,
            concurrency: 10,
            max_reads: DEFAULT_MAX_READS,
            max_revokes: DEFAULT_MAX_REVOKES,
        }
    }
}

/// What one pass did (logged, and the local `/_local/relay/poll` answer).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PollReport {
    pub month: String,
    pub hubs: usize,
    /// The account was read in one request.
    pub account_read: bool,
    /// Hubs whose usage is known as of this pass.
    pub read: usize,
    pub read_errors: usize,
    /// Left for the next pass ([`Poller::max_reads`]).
    pub deferred: usize,
    /// Relayed under identifiers of no known hub (in the total all the same).
    pub unattributed_bytes: u64,
    pub revoked: usize,
    pub revoke_errors: usize,
    pub total_bytes: u64,
    pub estimate_usd: f64,
    pub budget_usd: f64,
    pub paused: bool,
}

/// One hub in a pass.
struct Line {
    hub: HubUsage,
    /// From the account read; `None` when it can't tell.
    grouped: Option<u64>,
    /// Its usage can't have grown since it was last read.
    done: bool,
    /// Read alone this pass.
    alone: Option<Result<u64, ()>>,
}

impl Line {
    fn used(&self) -> u64 {
        match (&self.alone, self.grouped) {
            (Some(Ok(bytes)), _) => *bytes,
            // Sampled: never below what was known.
            (_, Some(bytes)) => bytes.max(self.hub.used_bytes),
            _ => self.hub.used_bytes,
        }
    }

    fn known(&self) -> bool {
        matches!(self.alone, Some(Ok(_))) || self.grouped.is_some()
    }

    fn live(&self, now_secs: i64) -> bool {
        self.hub.last_expiry > now_secs
    }
}

impl Poller {
    /// The hub's allowance after settling it with what it used (top-ups past
    /// the monthly amount). `None` when it can't be read: the hub is left
    /// for the next pass rather than stopping this one.
    async fn settle(&self, hub_id: &str, month: &str, used: u64) -> Option<Allowance> {
        match self.allowances.settle(hub_id, month, used).await {
            Ok(a) => Some(a),
            Err(e) => {
                // Charged top-ups are a target, not an increment: the next
                // pass settles the same amount.
                tracing::warn!(hub = %hub_id, error = %e.message, "relay: settling the allowance failed; reading it");
                self.allowances
                    .allowance(hub_id, month)
                    .await
                    .inspect_err(|e| {
                        tracing::error!(hub = %hub_id, error = %e.message, "relay: no allowance; next pass");
                    })
                    .ok()
            }
        }
    }

    /// Revokes a hub's live credentials while `left` lasts; returns
    /// (revoked, failed).
    async fn revoke_hub(&self, hub_id: &str, now_secs: i64, left: &AtomicUsize) -> (usize, usize) {
        let live = match self.store.live_credentials(hub_id, now_secs).await {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!(hub = %hub_id, error = %e.message, "relay: listing credentials failed");
                return (0, 1);
            }
        };
        let take = |n: usize| n.checked_sub(1);
        futures::stream::iter(live)
            .map(|cred| async move {
                if left
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, take)
                    .is_err()
                {
                    return (0, 0);
                }
                if let Err(e) = self.provider.revoke(&cred.username).await {
                    tracing::warn!(hub = %hub_id, error = %e.message, "relay: revoke failed; retrying next pass");
                    return (0, 1);
                }
                if let Err(e) = self.store.forget(hub_id, &cred).await {
                    tracing::warn!(hub = %hub_id, error = %e.message, "relay: forgetting a revoked credential failed");
                }
                (1, 0)
            })
            .buffer_unordered(4)
            .fold((0, 0), |a, b| async move { (a.0 + b.0, a.1 + b.1) })
            .await
    }

    /// Adds hubs that relay this month on credentials from the last one,
    /// and returns what no known hub accounts for.
    async fn carried_over(
        &self,
        hubs: &mut Vec<HubUsage>,
        account: &AccountUsage,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<u64, ApiError> {
        let known: HashSet<String> = hubs.iter().flat_map(|h| tags(&h.hub_id)).collect();
        let mut unknown: HashSet<&String> = account
            .by_identifier
            .iter()
            .filter(|(id, bytes)| **bytes > 0 && !known.contains(*id))
            .map(|(id, _)| id)
            .collect();
        if unknown.is_empty() {
            return Ok(0);
        }
        for h in self.store.hubs(&previous_month_key(now)).await? {
            let mine = tags(&h.hub_id);
            if mine.iter().any(|t| unknown.contains(t)) {
                unknown.retain(|id| !mine.contains(id));
                hubs.push(HubUsage {
                    used_bytes: 0,
                    read_at: None,
                    state: None,
                    first_issued_at: None,
                    ..h
                });
            }
        }
        Ok(unknown
            .iter()
            .filter_map(|id| account.by_identifier.get(*id))
            .fold(0u64, |a, b| a.saturating_add(*b)))
    }

    /// Reads alone the hubs that need it, at most [`Poller::max_reads`]:
    /// half for those nearing an allowance (the heaviest first), half for
    /// those the account read left out (the longest unread first), and what
    /// one half doesn't use goes to the other.
    async fn read_alone(
        &self,
        lines: &mut [Line],
        from: chrono::DateTime<chrono::Utc>,
        now: chrono::DateTime<chrono::Utc>,
    ) {
        let mut heavy: Vec<(u64, usize)> = Vec::new();
        let mut blind: Vec<(i64, bool, usize)> = Vec::new();
        for (i, l) in lines.iter().enumerate().filter(|(_, l)| !l.done) {
            match l.grouped {
                Some(b) if b >= EXACT_FROM_BYTES && b > l.hub.used_bytes => heavy.push((b, i)),
                Some(_) => {}
                None => {
                    let since = l.hub.read_at.max(l.hub.first_issued_at).unwrap_or(0);
                    blind.push((since, l.hub.read_at.is_some(), i));
                }
            }
        }
        heavy.sort_by(|a, b| b.cmp(a));
        blind.sort();
        let half = self.max_reads.div_ceil(2);
        let blind_n = blind
            .len()
            .min(half.max(self.max_reads.saturating_sub(heavy.len())));
        let heavy_n = self.max_reads - blind_n.min(self.max_reads);
        let chosen: Vec<(usize, String)> = blind
            .iter()
            .take(blind_n)
            .map(|(_, _, i)| *i)
            .chain(heavy.iter().take(heavy_n).map(|(_, i)| *i))
            .map(|i| (i, lines[i].hub.hub_id.clone()))
            .collect();
        let read: Vec<(usize, Result<u64, ()>)> = futures::stream::iter(chosen)
            .map(|(i, hub)| async move {
                let bytes = self.usage.egress_bytes(&hub, from, now).await.map_err(|e| {
                    tracing::warn!(hub = %hub, error = %e.message, "relay usage read failed; keeping the last reading");
                });
                (i, bytes)
            })
            .buffer_unordered(self.concurrency.max(1))
            .collect()
            .await;
        for (i, bytes) in read {
            lines[i].alone = Some(bytes);
        }
    }

    pub async fn run_once(&self) -> Result<PollReport, ApiError> {
        let now = self.clock.now();
        let now_secs = now.timestamp();
        let month = month_key(now);
        let from = month_start(now);
        let conc = self.concurrency.max(1);
        let (mut hubs, meter, before) = futures::try_join!(
            self.store.hubs(&month),
            self.store.meter(),
            self.store.month(&month)
        )?;
        let account = match self.usage.account(from, now).await {
            Ok(a) => Some(a),
            Err(e) => {
                tracing::error!(error = %e.message, "relay: reading the account's usage failed; reading hubs one by one");
                None
            }
        };
        let unattributed_bytes = match &account {
            Some(a) => self.carried_over(&mut hubs, a, now).await?,
            None => 0,
        };
        let complete = account.as_ref().is_some_and(|a| a.complete);

        let mut lines: Vec<Line> = hubs
            .into_iter()
            .map(|hub| Line {
                grouped: account.as_ref().and_then(|a| a.hub(&hub.hub_id)),
                done: hub
                    .read_at
                    .max(meter.read_at)
                    .is_some_and(|r| r > hub.last_expiry + ANALYTICS_LAG_SECS),
                alone: None,
                hub,
            })
            .collect();
        self.read_alone(&mut lines, from, now).await;

        // The account's own total, so nothing relayed is left out; it can't
        // shrink within a month.
        let total_bytes = match &account {
            Some(a) => a.total_bytes,
            None => lines.iter().fold(0, |sum, l| l.used().saturating_add(sum)),
        }
        .max(before.total_bytes);
        let paused = over_budget(total_bytes, self.budget_usd);
        let estimate = estimate_micro_usd(total_bytes);
        if paused != before.paused {
            tracing::warn!(
                month = %month,
                paused,
                total_bytes,
                estimate_usd = estimate as f64 / 1_000_000.0,
                budget_usd = self.budget_usd,
                "relay budget guard {}",
                if paused { "on: free relay paused" } else { "off: free relay back" }
            );
        }
        // Before anything is revoked, so nothing new is handed out meanwhile.
        self.store
            .set_month(
                &month,
                &MonthState {
                    paused,
                    total_bytes,
                    estimate_micro_usd: estimate,
                    updated_at: None,
                },
                now_secs,
            )
            .await?;

        let mut report = PollReport {
            month: month.clone(),
            hubs: lines.len(),
            account_read: account.is_some(),
            read: lines.iter().filter(|l| l.known()).count(),
            read_errors: lines.iter().filter(|l| l.alone == Some(Err(()))).count(),
            deferred: lines
                .iter()
                .filter(|l| !l.known() && !l.done && l.alone.is_none())
                .count(),
            unattributed_bytes,
            total_bytes,
            estimate_usd: estimate as f64 / 1_000_000.0,
            budget_usd: self.budget_usd,
            paused,
            ..PollReport::default()
        };

        // Settle and store. A hub whose usage, state and allowance can't
        // have changed costs nothing.
        let full = meter.settled_at.is_none_or(|s| now_secs - s >= SETTLE_SECS);
        let month_ref = &month;
        let settled: Vec<Result<Option<(Line, Allowance)>, ApiError>> =
            futures::stream::iter(lines)
                .map(|l| async move {
                    let used = l.used();
                    let changed = used != l.hub.used_bytes || l.hub.state.is_none();
                    let due =
                        full || changed || used >= FREE_RELAY_BYTES || (paused && l.live(now_secs));
                    let allowance = if due {
                        self.settle(&l.hub.hub_id, month_ref, used).await
                    } else {
                        None
                    };
                    let state = match &allowance {
                        Some(a) => Some(
                            decide(used, a, paused, self.control_bytes, now)
                                .status
                                .state,
                        ),
                        None => l.hub.state,
                    };
                    let write = changed || state != l.hub.state || !complete;
                    if l.known()
                        && write
                        && let Some(state) = state
                    {
                        self.store
                            .set_usage(month_ref, &l.hub.hub_id, used, state, now_secs)
                            .await?;
                    }
                    Ok(allowance.map(|a| (l, a)))
                })
                .buffer_unordered(conc)
                .collect()
                .await;
        let mut over: Vec<(u64, u64, String)> = Vec::new();
        for s in settled {
            let Some((l, allowance)) = s? else { continue };
            let used = l.used();
            if l.live(now_secs)
                && (past_control(used, &allowance, self.control_bytes)
                    || (paused && allowance.free))
            {
                let grew = used.saturating_sub(l.hub.used_bytes);
                over.push((grew, used, l.hub.hub_id));
            }
        }
        self.store
            .set_meter(&MeterState {
                read_at: if complete {
                    Some(now_secs)
                } else {
                    meter.read_at
                },
                settled_at: if full {
                    Some(now_secs)
                } else {
                    meter.settled_at
                },
            })
            .await?;

        over.sort_by(|a, b| b.cmp(a));
        let left = AtomicUsize::new(self.max_revokes);
        let left = &left;
        let results: Vec<(usize, usize)> = futures::stream::iter(over)
            .map(|(_, _, hub)| async move {
                if left.load(Ordering::Relaxed) == 0 {
                    return (0, 0);
                }
                self.revoke_hub(&hub, now_secs, left).await
            })
            .buffer_unordered(conc)
            .collect()
            .await;
        for (ok, failed) in results {
            report.revoked += ok;
            report.revoke_errors += failed;
        }
        tracing::info!(
            month = %report.month,
            hubs = report.hubs,
            account_read = report.account_read,
            read = report.read,
            read_errors = report.read_errors,
            deferred = report.deferred,
            unattributed_bytes,
            revoked = report.revoked,
            revoke_errors = report.revoke_errors,
            total_bytes,
            paused,
            "relay metering pass"
        );
        Ok(report)
    }

    /// Runs a pass every `period` (the local server), the first right away.
    pub fn spawn_interval(self: Arc<Self>, period: Duration) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(period.max(Duration::from_secs(1)));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                if let Err(e) = self.run_once().await {
                    tracing::error!(error = %e.message, "relay metering pass failed");
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::allowance::FreeAllowances;
    use crate::fake::FakeTurn;
    use crate::status::{CLOUDFLARE_FREE_BYTES, FREE_RELAY_BYTES};
    use crate::store::{Issued, MemoryStore};
    use crate::usage::FakeUsage;
    use camstead_domain::relay::RelayState;
    use camstead_platform::clock::FakeClock;
    use chrono::{DateTime, Utc};

    struct T {
        store: Arc<MemoryStore>,
        usage: Arc<FakeUsage>,
        turn: Arc<FakeTurn>,
        clock: Arc<FakeClock>,
        poller: Poller,
    }

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn setup(now: &str) -> T {
        let store = Arc::new(MemoryStore::new());
        let usage = Arc::new(FakeUsage::new());
        let turn = Arc::new(FakeTurn::new());
        let clock = Arc::new(FakeClock::at_rfc3339(now));
        let poller = Poller::new(
            store.clone(),
            usage.clone(),
            turn.clone(),
            Arc::new(FreeAllowances),
            clock.clone(),
        );
        T {
            store,
            usage,
            turn,
            clock,
            poller,
        }
    }

    impl T {
        /// The hub got a 24 h credential now.
        async fn issue(&self, hub: &str, username: &str) {
            let now = self.clock.now();
            self.store
                .record_issued(
                    &month_key(now),
                    hub,
                    &[Issued {
                        username: username.into(),
                        expires_at: now.timestamp() + 86_400,
                    }],
                    now.timestamp(),
                )
                .await
                .unwrap();
        }

        async fn used(&self, hub: &str) -> (u64, Option<RelayState>) {
            let u = self
                .store
                .usage(&month_key(self.clock.now()), hub)
                .await
                .unwrap()
                .unwrap();
            (u.used_bytes, u.state)
        }
    }

    #[tokio::test]
    async fn reads_usage_since_the_first_of_the_month() {
        let t = setup("2026-10-09T12:00:00Z");
        t.issue("h1", "c1").await;
        t.usage.set("h1", 820_000_000);
        let r = t.poller.run_once().await.unwrap();
        assert_eq!((r.month.as_str(), r.hubs, r.read), ("2026-10", 1, 1));
        assert_eq!(t.usage.account_reads(), 1);
        // Past half its allowance: read alone too, for the exact number.
        assert_eq!(
            t.usage.calls(),
            vec![(
                "h1".to_string(),
                at("2026-10-01T00:00:00Z"),
                at("2026-10-09T12:00:00Z")
            )]
        );
        assert_eq!(t.used("h1").await, (820_000_000, Some(RelayState::Warning)));
        assert_eq!(r.revoked, 0);
        assert!(!r.paused);
    }

    #[tokio::test]
    async fn revokes_only_past_the_allowance_and_control_budget() {
        let t = setup("2026-10-09T12:00:00Z");
        t.issue("limited", "c-limited").await;
        t.issue("spent", "c-spent-1").await;
        t.issue("spent", "c-spent-2").await;
        t.usage.set("limited", FREE_RELAY_BYTES + 50_000_000);
        t.usage
            .set("spent", FREE_RELAY_BYTES + CONTROL_BUDGET_BYTES);
        let r = t.poller.run_once().await.unwrap();
        assert_eq!(r.revoked, 2);
        let mut revoked = t.turn.revoked();
        revoked.sort();
        assert_eq!(revoked, vec!["c-spent-1", "c-spent-2"]);
        assert_eq!(t.used("limited").await.1, Some(RelayState::Limited));
        let now = t.clock.now_secs();
        assert!(
            t.store
                .live_credentials("spent", now)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            t.store
                .live_credentials("limited", now)
                .await
                .unwrap()
                .len(),
            1
        );
        // Nothing left to revoke on the next pass.
        t.clock.advance(chrono::Duration::hours(1));
        assert_eq!(t.poller.run_once().await.unwrap().revoked, 0);
    }

    #[tokio::test]
    async fn the_budget_guard_pauses_and_revokes_free_homes() {
        let mut t = setup("2026-10-20T08:00:00Z");
        t.issue("big", "c-big").await;
        t.issue("tiny", "c-tiny").await;
        // 2,000 GB in all: $50, not past the $50 budget.
        t.usage.set("big", 2 * CLOUDFLARE_FREE_BYTES - 1_000);
        t.usage.set("tiny", 1_000);
        let r = t.poller.run_once().await.unwrap();
        assert!(!r.paused);
        assert_eq!(r.estimate_usd, 50.0);
        assert_eq!(t.turn.revoked(), vec!["c-big"], "past its own allowance");
        assert!(!t.store.month("2026-10").await.unwrap().paused);
        assert_eq!(t.used("tiny").await.1, Some(RelayState::Ok));

        // One more GB: $50.05, past it. Every free home's credentials go.
        t.clock.advance(chrono::Duration::hours(1));
        t.usage
            .set("big", 2 * CLOUDFLARE_FREE_BYTES - 1_000 + 1_000_000_000);
        let r = t.poller.run_once().await.unwrap();
        assert!(r.paused);
        assert_eq!(r.revoked, 1);
        assert_eq!(t.turn.revoked(), vec!["c-big", "c-tiny"]);
        let m = t.store.month("2026-10").await.unwrap();
        assert!(m.paused);
        assert_eq!(m.estimate_micro_usd, 50_050_000);
        assert_eq!(t.used("tiny").await.1, Some(RelayState::Paused));

        // The owner raises the budget: the pause lifts.
        t.clock.advance(chrono::Duration::hours(1));
        t.poller.budget_usd = 100.0;
        let r = t.poller.run_once().await.unwrap();
        assert!(!r.paused);
        assert!(!t.store.month("2026-10").await.unwrap().paused);
    }

    #[tokio::test]
    async fn a_new_month_starts_from_zero() {
        let t = setup("2026-10-31T23:30:00Z");
        t.issue("h1", "c-oct").await;
        t.usage
            .set("h1", 2 * CLOUDFLARE_FREE_BYTES + 100_000_000_000);
        let r = t.poller.run_once().await.unwrap();
        assert!(r.paused);
        assert_eq!(t.turn.revoked(), vec!["c-oct"]);

        t.clock.set(at("2026-11-01T00:30:00Z"));
        t.usage.set("h1", 0);
        let r = t.poller.run_once().await.unwrap();
        assert_eq!((r.month.as_str(), r.hubs, r.paused), ("2026-11", 0, false));
        assert!(!t.store.month("2026-11").await.unwrap().paused);
        // The hub's first November credentials put it on November's list,
        // read from November 1st.
        t.issue("h1", "c-nov").await;
        t.usage.set("h1", 10_000_000);
        let r = t.poller.run_once().await.unwrap();
        assert_eq!((r.hubs, r.revoked, r.paused), (1, 0, false));
        assert_eq!(t.used("h1").await, (10_000_000, Some(RelayState::Ok)));
    }

    #[tokio::test]
    async fn a_capped_pass_reads_the_oldest_first_and_defers_the_rest() {
        let mut t = setup("2026-10-09T12:00:00Z");
        t.poller.max_reads = 2;
        t.usage.fail_account(true);
        for h in ["h1", "h2", "h3"] {
            t.issue(h, &format!("c-{h}")).await;
            t.usage.set(h, 1_000);
        }
        let r = t.poller.run_once().await.unwrap();
        assert_eq!((r.read, r.deferred), (2, 1));
        t.clock.advance(chrono::Duration::hours(1));
        let r = t.poller.run_once().await.unwrap();
        assert_eq!((r.read, r.deferred), (2, 1));
        // The never-read hub went first on the second pass.
        let mut read: Vec<String> = t.usage.calls().into_iter().map(|c| c.0).collect();
        read.sort();
        read.dedup();
        assert_eq!(read, vec!["h1", "h2", "h3"]);
        assert_eq!(r.total_bytes, 3_000);
    }

    /// Allowances that grow by what they're told was used (a stand-in for
    /// top-ups charged past the monthly amount), recording each call.
    #[derive(Default)]
    struct Settling(std::sync::Mutex<Vec<(String, String, u64)>>);

    #[async_trait::async_trait]
    impl Allowances for Settling {
        async fn allowance(&self, _hub: &str, _month: &str) -> Result<Allowance, ApiError> {
            Ok(Allowance::FREE)
        }
        async fn settle(&self, hub: &str, month: &str, used: u64) -> Result<Allowance, ApiError> {
            self.0
                .lock()
                .unwrap()
                .push((hub.into(), month.into(), used));
            Ok(Allowance {
                limit_bytes: FREE_RELAY_BYTES + used,
                free: false,
            })
        }
    }

    #[tokio::test]
    async fn every_pass_settles_each_hub_with_its_reading() {
        let mut t = setup("2026-10-09T12:00:00Z");
        let settling = Arc::new(Settling::default());
        t.poller.allowances = settling.clone();
        t.issue("h1", "c1").await;
        t.usage.set("h1", 3 * FREE_RELAY_BYTES);
        t.poller.run_once().await.unwrap();
        // The settled allowance decides: not limited, nothing revoked.
        assert_eq!(t.used("h1").await.1, Some(RelayState::Ok));
        assert!(t.turn.revoked().is_empty());
        // Settled again on the next pass, even with no new reading.
        t.clock.advance(chrono::Duration::days(2));
        t.poller.run_once().await.unwrap();
        t.clock.advance(chrono::Duration::hours(1));
        t.poller.run_once().await.unwrap();
        let calls = settling.0.lock().unwrap().clone();
        assert_eq!(calls.len(), 3);
        assert!(calls.iter().all(|c| c
            == &(
                "h1".to_string(),
                "2026-10".to_string(),
                3 * FREE_RELAY_BYTES
            )));
    }

    #[tokio::test]
    async fn settled_hubs_are_not_read_again_and_failures_keep_the_last_reading() {
        let t = setup("2026-10-09T12:00:00Z");
        t.issue("h1", "c1").await;
        t.issue("h2", "c2").await;
        t.usage.set("h1", 5_000);
        t.usage.set("h2", 7_000);
        t.poller.run_once().await.unwrap();
        // Two days on, both credentials expired before... the next read
        // settles them; the one after skips them.
        t.clock.advance(chrono::Duration::days(2));
        t.usage.set("h1", 6_000);
        t.usage.fail("h2");
        t.usage.fail_account(true);
        let r = t.poller.run_once().await.unwrap();
        assert_eq!((r.read, r.read_errors), (1, 1));
        assert_eq!(t.used("h1").await.0, 6_000);
        assert_eq!(t.used("h2").await.0, 7_000, "kept");
        assert_eq!(r.total_bytes, 13_000);
        let calls = t.usage.calls().len();
        t.clock.advance(chrono::Duration::hours(1));
        let r = t.poller.run_once().await.unwrap();
        assert_eq!(r.read, 0, "h1 settled; h2 still failing");
        assert_eq!(t.usage.calls().len(), calls + 1, "only h2 asked again");
    }

    #[tokio::test]
    async fn burst_of_never_read_hubs_cannot_starve_active_hubs() {
        let mut t = setup("2026-10-09T12:00:00Z");
        t.poller.max_reads = 4;
        t.usage.fail_account(true);
        // Two active hubs already polled once, still within credential expiry.
        t.issue("active-1", "ca1").await;
        t.issue("active-2", "ca2").await;
        t.usage.set("active-1", 100);
        t.usage.set("active-2", 200);
        t.poller.run_once().await.unwrap();

        t.clock.advance(chrono::Duration::minutes(30));
        t.usage.set("active-1", 2 * FREE_RELAY_BYTES);
        // Ten brand-new `read_at == None` hubs arrive before the next pass.
        for i in 0..10 {
            t.issue(&format!("sybil-{i:02}"), &format!("cs-{i}")).await;
        }
        let r = t.poller.run_once().await.unwrap();
        assert_eq!(r.read, 4);
        // Both active hubs were polled and `active-1` was revoked despite the 10 new hubs.
        assert_eq!(t.used("active-1").await.0, 2 * FREE_RELAY_BYTES);
        assert!(t.turn.revoked().contains(&"ca1".to_string()));
    }
}
