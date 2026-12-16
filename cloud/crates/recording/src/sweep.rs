//! The daily sweep (`recording-sweep`, `contracts/recording.md` → The daily
//! sweep): every account with plans is decided again, so a lapse is seen
//! even when no hub asks, and every retired prefix past its `deleteAt` is
//! deleted from the bucket. First, and on its own every hour, the purge
//! pass: deleted accounts' clips (`contracts/recording.md` → Deleting the
//! account).

use std::collections::BTreeSet;
use std::sync::Arc;

use camstead_platform::error::ApiError;
use futures::{StreamExt, TryStreamExt};
use serde::Serialize;

use camstead_domain::recording::{THIN_PERCENT, at_least};

use crate::bucket::RecordingBucket;
use crate::hooks::queued_hub;
use crate::service::{Measured, RecordingService};
use crate::store::PurgeJob;

const PAGE: usize = 200;

/// Folders listed at once while measuring.
const LISTINGS: usize = 16;

/// Tries at one prefix in one pass; what still fails waits for the next
/// pass (hourly).
const TRIES: usize = 3;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SweepReport {
    pub accounts: usize,
    pub prefixes_deleted: usize,
    pub objects_deleted: usize,
    pub failures: usize,
    /// Accounts whose storage was measured.
    #[serde(default)]
    pub measured: usize,
    /// Days of clips deleted past 120 % of a cap.
    #[serde(default)]
    pub days_thinned: usize,
    /// Deleted accounts whose clips are all gone now.
    #[serde(default)]
    pub purged_accounts: usize,
    /// Deleted accounts' prefixes still queued after this pass (they
    /// failed; the next pass tries again).
    #[serde(default)]
    pub purge_left: usize,
    /// Deleted accounts' prefixes not deleted because their hub is linked
    /// to another account now.
    #[serde(default)]
    pub purge_skipped: usize,
}

pub struct Sweeper {
    pub service: Arc<RecordingService>,
    pub bucket: Arc<dyn RecordingBucket>,
}

impl Sweeper {
    /// The purge pass alone (the hourly schedule).
    pub async fn run_purges(&self) -> Result<SweepReport, ApiError> {
        let mut report = SweepReport::default();
        self.purges(&mut report).await?;
        tracing::info!(
            accounts = report.purged_accounts,
            prefixes = report.prefixes_deleted,
            objects = report.objects_deleted,
            left = report.purge_left,
            skipped = report.purge_skipped,
            failures = report.failures,
            "recording purge pass"
        );
        Ok(report)
    }

    /// Every queued deletion (account deletion): each prefix is deleted
    /// unless its hub is linked to another account now, and what failed
    /// stays queued.
    async fn purges(&self, report: &mut SweepReport) -> Result<(), ApiError> {
        let mut after: Option<String> = None;
        loop {
            let page = self.service.store.purges(after.as_deref(), PAGE).await?;
            let Some(last) = page.last().map(|j| j.account_id.clone()) else {
                break;
            };
            for job in &page {
                if let Err(e) = self.purge(job, report).await {
                    report.failures += 1;
                    tracing::warn!(error = %e.message, "recording purge: an account failed");
                }
            }
            if page.len() < PAGE {
                break;
            }
            after = Some(last);
        }
        Ok(())
    }

    async fn purge(&self, job: &PurgeJob, report: &mut SweepReport) -> Result<(), ApiError> {
        let mut left = Vec::new();
        for prefix in &job.prefixes {
            let Some(hub_id) = queued_hub(prefix) else {
                // Never deleted: not exactly one camera's folder.
                tracing::warn!("recording purge: dropped a prefix that isn't a camera's");
                continue;
            };
            // The hub's clips follow the hub: one linked to another account
            // now (a camera re-added there) keeps its folder, as in the
            // daily sweep. Not knowing (a read error) keeps it queued.
            match self.service.owners.owner_of(hub_id).await {
                Ok(Some(owner)) if owner != job.account_id => {
                    tracing::info!(prefix = %prefix, "recording purge: hub linked to another account; kept");
                    report.purge_skipped += 1;
                    continue;
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(error = %e.message, "recording purge: hub owner unknown; kept queued");
                    report.failures += 1;
                    left.push(prefix.clone());
                    continue;
                }
            }
            let mut deleted = None;
            for _ in 0..TRIES {
                match self.bucket.delete_prefix(prefix).await {
                    Ok(n) => {
                        deleted = Some(n);
                        break;
                    }
                    Err(e) => {
                        tracing::warn!(prefix = %prefix, error = %e.message, "recording purge: delete failed");
                    }
                }
            }
            match deleted {
                Some(n) => {
                    report.objects_deleted += n;
                    report.prefixes_deleted += 1;
                }
                None => {
                    report.failures += 1;
                    left.push(prefix.clone());
                }
            }
        }
        let now = self.service.clock.now_secs();
        if !self.service.store.set_purge(job, &left, now).await? {
            tracing::info!("recording purge: queued again meanwhile; next pass");
            return Ok(());
        }
        report.purge_left += left.len();
        if left.is_empty() {
            report.purged_accounts += 1;
        }
        Ok(())
    }

    pub async fn run_once(&self) -> Result<SweepReport, ApiError> {
        let mut report = SweepReport::default();
        if let Err(e) = self.purges(&mut report).await {
            report.failures += 1;
            tracing::warn!(error = %e.message, "recording sweep: the purge pass failed");
        }
        let mut after: Option<String> = None;
        loop {
            let page = self.service.store.accounts(after.as_deref(), PAGE).await?;
            let Some(last) = page.last().cloned() else {
                break;
            };
            for account in &page {
                report.accounts += 1;
                if let Err(e) = self.account(account, &mut report).await {
                    report.failures += 1;
                    tracing::warn!(error = %e.message, "recording sweep: an account failed");
                }
            }
            if page.len() < PAGE {
                break;
            }
            after = Some(last);
        }
        tracing::info!(
            accounts = report.accounts,
            prefixes = report.prefixes_deleted,
            objects = report.objects_deleted,
            failures = report.failures,
            "recording sweep"
        );
        Ok(report)
    }

    async fn account(&self, account: &str, report: &mut SweepReport) -> Result<(), ApiError> {
        // Decide first: a lapse retires prefixes now.
        let (doc, _) = self.service.update(account, |_, _| Ok(())).await?;
        let now = self.service.clock.now();
        for prefix in doc.due(now) {
            // `r<days>/<hubId>/<cameraId>/<stream>/`: never sweep objects of a
            // hub that has since been linked to another account.
            let taken_over = match prefix.split('/').nth(1) {
                Some(hub_id) if !hub_id.is_empty() => self
                    .service
                    .owners
                    .owner_of(hub_id)
                    .await?
                    .is_some_and(|owner| owner != account),
                _ => false,
            };
            if taken_over {
                tracing::info!(prefix = %prefix, "skipping retired prefix sweep: hub owned by another account");
            } else {
                report.objects_deleted += self.bucket.delete_prefix(&prefix).await?;
                report.prefixes_deleted += 1;
            }
            self.service
                .update(account, |d, now| {
                    d.deleted(&prefix, now);
                    Ok(())
                })
                .await?;
        }
        self.measure(account, report).await
    }

    /// What the account stores: the bundle's folders (ADR 0118) and the
    /// per-camera plans'. The bundle past 120 % of its cap (the sub stream
    /// alone still too much): the oldest days go until it's back at the
    /// cap. The per-camera plans past what they pay for: their uploads stop
    /// (`plans.rs`), nothing is deleted.
    ///
    /// Folders are the hub's (`r<days>/<hubId>/<cameraId>/…`), so a camera
    /// whose hub is linked to another account now is the new owner's: it
    /// leaves this account's bundle and is never measured or thinned here
    /// (as the retired-prefix and purge passes).
    async fn measure(&self, account: &str, report: &mut SweepReport) -> Result<(), ApiError> {
        let cloud = self.service.subscriptions.cloud_plan(account).await?;
        let Some(mut doc) = self.service.store.load(account).await?.map(|v| v.doc) else {
            return Ok(());
        };
        let hub_of = |p: &str| p.split('/').nth(1).unwrap_or_default().to_string();
        let (bundle, own) = doc.stored_prefixes(cloud.is_some());
        let hubs: BTreeSet<String> = bundle.iter().chain(&own).map(|p| hub_of(p)).collect();
        let mut taken: Vec<String> = Vec::new();
        for hub_id in hubs {
            if self
                .service
                .owners
                .owner_of(&hub_id)
                .await?
                .is_some_and(|owner| owner != account)
            {
                taken.push(hub_id);
            }
        }
        if doc.bundle.cameras.iter().any(|b| taken.contains(&b.hub_id)) {
            tracing::info!(
                hubs = taken.len(),
                "recording sweep: bundle cameras of hubs owned by another account dropped"
            );
            doc = self
                .service
                .update(account, |d, _| {
                    d.bundle.cameras.retain(|b| !taken.contains(&b.hub_id));
                    Ok(())
                })
                .await?
                .0;
        }
        let (mut bundle, mut own) = doc.stored_prefixes(cloud.is_some());
        bundle.retain(|p| !taken.contains(&hub_of(p)));
        own.retain(|p| !taken.contains(&hub_of(p)));
        let own_days = self.days(own).await?;
        let mut measured = Measured {
            bundle: None,
            own: own_days.iter().map(|d| d.2).sum(),
        };
        if let Some(cloud) = cloud {
            let days = self.days(bundle).await?;
            measured.bundle = Some(self.thin(days, cloud.cap_bytes, report).await?);
        } else if own_days.is_empty() && doc.own.is_empty() {
            return Ok(());
        }
        self.service.set_measured(account, measured).await?;
        report.measured += 1;
        Ok(())
    }

    /// The bytes in each day of each folder: (date, folder, bytes).
    async fn days(&self, prefixes: Vec<String>) -> Result<Vec<(String, String, u64)>, ApiError> {
        let listed: Vec<Vec<(String, String, u64)>> = futures::stream::iter(prefixes)
            .map(|prefix| async move {
                let days = self.bucket.usage(&prefix).await?;
                Ok::<_, ApiError>(
                    days.into_iter()
                        .map(|(date, bytes)| (date, prefix.clone(), bytes))
                        .collect(),
                )
            })
            .buffer_unordered(LISTINGS)
            .try_collect()
            .await?;
        Ok(listed.into_iter().flatten().collect())
    }

    /// Deletes a bundle's oldest days past 120 % of its cap: the bytes left,
    /// and whether any went.
    async fn thin(
        &self,
        mut days: Vec<(String, String, u64)>,
        cap_bytes: u64,
        report: &mut SweepReport,
    ) -> Result<(u64, bool), ApiError> {
        let mut used: u64 = days.iter().map(|d| d.2).sum();
        let mut thinned = false;
        if at_least(used, cap_bytes, THIN_PERCENT) {
            days.sort();
            for (date, prefix, bytes) in days {
                if used <= cap_bytes {
                    break;
                }
                report.objects_deleted += self
                    .bucket
                    .delete_prefix(&format!("{prefix}{date}/"))
                    .await?;
                report.days_thinned += 1;
                used = used.saturating_sub(bytes);
                thinned = true;
            }
            tracing::info!(
                used,
                cap = cap_bytes,
                "recording sweep: thinned the oldest days"
            );
        }
        Ok((used, thinned))
    }

    /// Runs every `every` (the local server; hosted it's a scheduled Lambda).
    pub fn spawn_interval(self: Arc<Self>, every: std::time::Duration) {
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            tick.tick().await;
            loop {
                tick.tick().await;
                if let Err(e) = self.run_once().await {
                    tracing::warn!(error = %e.message, "recording sweep failed");
                }
            }
        });
    }
}
