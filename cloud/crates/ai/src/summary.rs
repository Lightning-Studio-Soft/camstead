//! The daily summary (ADR 0116), on the Message Batches API (half price;
//! results within 24 hours, most within the hour). The job runs hourly:
//!
//! 1. **Collect**: each open batch that has ended is read; each
//!    `succeeded` result whose `stop_reason` is `end_turn` becomes the
//!    home's summary for that day. `refusal`, `errored` and `expired` leave
//!    the card as it was. A batch still open after 26 hours is dropped.
//! 2. **Start**: one batch for every home that is due:
//!    - today, from local noon, when events came since its last summary
//!      and that is at least 3 hours old (at most 5 a day);
//!    - yesterday, once, when its last summary was made before the day
//!      ended and events came after it.

use std::collections::BTreeMap;
use std::sync::Arc;

use camstead_platform::error::ApiError;
use chrono::Timelike;

use crate::anthropic::{BatchOutcome, BatchRequest, valid_custom_id};
use crate::prompts::{self, SummaryLine};
use crate::service::{AiService, local_day, local_time, utc_day};
use crate::store::{AiEvent, BatchItem, DayUsage, PendingBatch, StoredSummary};

const REFRESH_MS: i64 = 3 * 3_600_000;
const DROP_AFTER_MS: i64 = 26 * 3_600_000;
const FROM_LOCAL_HOUR: u32 = 12;

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SummaryReport {
    pub collected: u32,
    pub refused: u32,
    pub failed: u32,
    pub started: u32,
    pub batch: Option<String>,
}

pub struct SummaryJob(pub Arc<AiService>);

fn custom_id(hub_id: &str, day: &str) -> String {
    format!("s-{}-{}", hub_id.replace('-', ""), day.replace('-', ""))
}

impl SummaryJob {
    pub async fn run(&self) -> Result<SummaryReport, ApiError> {
        let mut report = SummaryReport::default();
        self.collect(&mut report).await?;
        self.start(&mut report).await?;
        if report.started + report.collected + report.failed > 0 {
            tracing::info!(?report, "ai summaries");
        }
        Ok(report)
    }

    async fn collect(&self, report: &mut SummaryReport) -> Result<(), ApiError> {
        let svc = &self.0;
        let api = svc.anthropic()?.clone();
        let now = svc.clock.now_millis();
        for pending in svc.store.batches().await? {
            let batch = match api.batch(&pending.id).await {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!(error = %e, batch = %pending.id, "summary batch unreadable");
                    if now - pending.created_ms > DROP_AFTER_MS {
                        svc.store.delete_batch(&pending.id).await?;
                    }
                    continue;
                }
            };
            if !batch.ended() {
                if now - pending.created_ms > DROP_AFTER_MS {
                    svc.store.delete_batch(&pending.id).await?;
                }
                continue;
            }
            let results = match api.batch_results(&pending.id).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!(error = %e, batch = %pending.id, "summary results unreadable");
                    continue;
                }
            };
            for r in results {
                let Some(item) = pending.items.iter().find(|i| i.custom_id == r.custom_id) else {
                    continue;
                };
                let BatchOutcome::Succeeded { message } = r.result else {
                    report.failed += 1;
                    continue;
                };
                let mut d = DayUsage {
                    summaries: 1,
                    ..DayUsage::default()
                };
                d.tokens(&message.usage, true);
                svc.store
                    .add_usage(&item.account, &utc_day(svc.clock.now()), &d)
                    .await?;
                let text = message.text().trim().to_string();
                match message.stop() {
                    "end_turn" | "stop_sequence" if !text.is_empty() => {
                        svc.store
                            .put_summary(&StoredSummary {
                                hub_id: item.hub_id.clone(),
                                account: item.account.clone(),
                                day: item.day.clone(),
                                text: prompts::label(&text, 600),
                                events: item.events,
                                updated_ms: now,
                                expires: now / 1000 + camstead_domain::ai::EVENT_DAYS * 86_400,
                            })
                            .await?;
                        report.collected += 1;
                    }
                    "refusal" => report.refused += 1,
                    _ => report.failed += 1,
                }
            }
            svc.store.delete_batch(&pending.id).await?;
        }
        Ok(())
    }

    async fn start(&self, report: &mut SummaryReport) -> Result<(), ApiError> {
        let svc = &self.0;
        let api = svc.anthropic()?.clone();
        let now = svc.clock.now();
        let now_ms = now.timestamp_millis();
        let open: Vec<(String, String)> = svc
            .store
            .batches()
            .await?
            .into_iter()
            .flat_map(|b| b.items.into_iter().map(|i| (i.hub_id, i.day)))
            .collect();
        let mut items = vec![];
        let mut requests = vec![];
        for home in svc.store.enabled_homes().await? {
            if svc.owners.owner_of(&home.hub_id).await?.as_deref() != Some(home.account.as_str())
                || !svc.access.has_ai(&home.account).await?
            {
                continue;
            }
            let minutes = home.utc_offset_minutes;
            let local_hour = now.with_timezone(&crate::service::offset(minutes)).hour();
            let (today, start, end) = local_day(now, minutes);
            let (yesterday, y_start, y_end) = local_day(now - chrono::Duration::days(1), minutes);
            let mut days = vec![(yesterday, y_start, y_end, true)];
            if local_hour >= FROM_LOCAL_HOUR {
                days.push((today, start, end, false));
            }
            for (day, from, to, ended) in days {
                if open.iter().any(|(h, d)| *h == home.hub_id && *d == day) {
                    continue;
                }
                // Only this owner's events: a hub that changed hands that day
                // keeps the previous owner's out of the new owner's summary.
                let events: Vec<_> = svc
                    .store
                    .events(&home.hub_id, from, to, 5000)
                    .await?
                    .into_iter()
                    .filter(|e| e.account == home.account)
                    .collect();
                let Some(newest) = events.first().map(|e| e.at_ms) else {
                    continue;
                };
                let last = svc
                    .store
                    .summary(&home.hub_id, &day)
                    .await?
                    .filter(|s| s.account == home.account);
                let due = match &last {
                    None => true,
                    Some(s) if ended => s.updated_ms < to && newest > s.updated_ms - 60_000,
                    Some(s) => {
                        now_ms - s.updated_ms >= REFRESH_MS && newest > s.updated_ms - 60_000
                    }
                };
                if !due {
                    continue;
                }
                let lines: Vec<SummaryLine> = events
                    .iter()
                    .rev()
                    .map(|e| SummaryLine {
                        local_time: local_time(e.at_ms, minutes)
                            .get(11..)
                            .unwrap_or("")
                            .to_string(),
                        camera_name: e.camera_name.clone(),
                        kind: e.kind.clone(),
                        description: e.caption.clone(),
                    })
                    .collect();
                let id = custom_id(&home.hub_id, &day);
                if !valid_custom_id(&id) {
                    continue;
                }
                requests.push(BatchRequest {
                    custom_id: id.clone(),
                    params: prompts::summary_request(&day, "Home", &lines, &not_described(&events)),
                });
                items.push(BatchItem {
                    custom_id: id,
                    hub_id: home.hub_id.clone(),
                    account: home.account.clone(),
                    day,
                    events: events.len() as u32,
                });
            }
        }
        if requests.is_empty() {
            return Ok(());
        }
        match api.create_batch(&requests).await {
            Ok(batch) => {
                report.started = items.len() as u32;
                report.batch = Some(batch.id.clone());
                svc.store
                    .put_batch(&PendingBatch {
                        id: batch.id,
                        created_ms: now_ms,
                        items,
                    })
                    .await?;
            }
            Err(e) => tracing::warn!(error = %e, homes = items.len(), "summary batch not created"),
        }
        Ok(())
    }
}

/// What the hubs saw and didn't send (ADR 0123), by camera and kind.
fn not_described(events: &[AiEvent]) -> BTreeMap<(String, String), u32> {
    let mut out = BTreeMap::new();
    for e in events {
        for (kind, n) in &e.skipped {
            *out.entry((e.camera_name.clone(), kind.clone()))
                .or_default() += n;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_ids_fit_the_api() {
        let id = custom_id("0192f3a4-5b6c-7d8e-9f00-112233445566", "2026-12-04");
        assert!(valid_custom_id(&id), "{id}");
    }
}
