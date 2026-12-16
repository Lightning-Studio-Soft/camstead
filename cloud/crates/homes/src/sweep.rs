//! What homes delete without anyone asking (`contracts/homes.md` §4, §6), in
//! the `recording-sweep` Lambda:
//!
//! - daily, every backup: one past its 90 days is deleted. While the plan
//!   lasts, the same look notes that it does, so the 90 days always count
//!   from a day the plan was really seen. A renewal, a store's grace or
//!   retries, or a notice that comes late, therefore never costs a backup:
//!   it would take 90 days of them.
//! - hourly, the purge pass: the alert history of deleted accounts.

use std::sync::Arc;

use camstead_plans::EntitlementSource;
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use serde::Serialize;

use crate::backup::settle;
use crate::store::HomeStore;

/// Backups read at once.
const PAGE: usize = 100;

pub struct HomesSweeper {
    pub store: Arc<dyn HomeStore>,
    pub entitlements: Arc<dyn EntitlementSource>,
    pub clock: Arc<dyn Clock>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomesSweepReport {
    /// Backups looked at, deleted, and left for tomorrow after an error.
    pub backups: usize,
    pub expired: usize,
    pub failed: usize,
    /// Alert history entries of deleted accounts.
    pub history_purged: u64,
}

impl HomesSweeper {
    /// The hourly pass.
    pub async fn run_purges(&self) -> Result<HomesSweepReport, ApiError> {
        let mut report = HomesSweepReport::default();
        self.purges(&mut report).await?;
        Ok(report)
    }

    async fn purges(&self, report: &mut HomesSweepReport) -> Result<(), ApiError> {
        for purge in self.store.history_purges().await? {
            report.history_purged += self.store.purge_history(&purge).await?;
        }
        if report.history_purged > 0 {
            tracing::info!(entries = report.history_purged, "alert history purged");
        }
        Ok(())
    }

    /// The daily pass: the purges, then every backup. One that can't be
    /// decided (its plan couldn't be read) is left as it is.
    pub async fn run_once(&self) -> Result<HomesSweepReport, ApiError> {
        let mut report = HomesSweepReport::default();
        self.purges(&mut report).await?;
        let mut after: Option<String> = None;
        loop {
            let page = self.store.backups_page(after.as_deref(), PAGE).await?;
            let Some(last) = page.last() else { break };
            after = Some(last.hub_id.clone());
            for rec in &page {
                report.backups += 1;
                match self.look(rec).await {
                    Ok(true) => {}
                    Ok(false) => report.expired += 1,
                    Err(e) => {
                        report.failed += 1;
                        tracing::warn!(hub = %rec.hub_id, error = %e.message, "backup not decided");
                    }
                }
            }
        }
        tracing::info!(
            backups = report.backups,
            expired = report.expired,
            failed = report.failed,
            "backup sweep"
        );
        Ok(report)
    }

    /// Whether the backup stays.
    async fn look(&self, rec: &crate::store::BackupRecord) -> Result<bool, ApiError> {
        let plan = self.entitlements.entitlements(&rec.account_id).await?;
        let left = settle(self.store.as_ref(), rec, &plan, self.clock.now()).await?;
        Ok(left.is_some())
    }
}
