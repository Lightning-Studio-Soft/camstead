//! The homes service's part of an account's export and deletion
//! (`AccountHooks`, registered in `camstead_wiring::account_hooks`).

use std::sync::Arc;

use async_trait::async_trait;
use camstead_domain::auth::ExportResponse;
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use camstead_platform::hooks::AccountHooks;
use camstead_relay::alert_store::AlertChannels;
use chrono::Duration;
use serde_json::json;

use crate::history::FUTURE_SECS;
use crate::store::{HistoryPurge, HomeStore};

pub struct HomesHooks {
    pub store: Arc<dyn HomeStore>,
    /// The cameras' alert channels (`contracts/alerts.md`).
    pub channels: Arc<dyn AlertChannels>,
    pub clock: Arc<dyn Clock>,
}

#[async_trait]
impl AccountHooks for HomesHooks {
    fn name(&self) -> &'static str {
        "homes"
    }

    /// Linked hubs, claimed cameras (by name), backups (without their
    /// sealed bytes), join requests and synced settings.
    async fn export(&self, user_id: &str, out: &mut ExportResponse) -> Result<(), ApiError> {
        let homes: Vec<_> = self
            .store
            .links_of(user_id)
            .await?
            .iter()
            .map(|l| l.home())
            .collect();
        let member_of: Vec<_> = self
            .store
            .memberships_of(user_id)
            .await?
            .into_iter()
            .map(|m| json!({ "hubId": m.hub_id, "since": m.since }))
            .collect();
        let cameras: Vec<_> = self
            .store
            .claims_of(user_id)
            .await?
            .into_iter()
            .map(|c| json!({ "hubId": c.hub_id, "cameraName": c.camera_name, "claimedAt": c.claimed_at }))
            .collect();
        let backups: Vec<_> = self
            .store
            .backups_of(user_id)
            .await?
            .iter()
            .map(|b| b.meta(None))
            .collect();
        let joins = self.store.joins_of(user_id).await?.len();
        let settings = self.store.settings(user_id).await?.map(|s| s.settings);
        out.sections.insert(
            "homes".into(),
            json!({
                "homes": homes,
                "memberOf": member_of,
                "claimedCameras": cameras,
                "backups": backups,
                "joinRequests": joins,
                "settings": settings,
            }),
        );
        Ok(())
    }

    /// Unlinks every hub (they stop accepting rejoin tokens at their next
    /// check), with its alert history and its cameras' alert channels,
    /// releases every claim, and deletes join requests, backups and
    /// settings. A hub's link goes last, so a purge that stops half way and
    /// runs again still finds the rest. The history can be thousands of
    /// entries: it's queued, and the hourly pass deletes it
    /// ([`crate::sweep`]).
    async fn purge(&self, user_id: &str) -> Result<(), ApiError> {
        // A hub's clock may be that far ahead.
        let before = self.clock.now() + Duration::seconds(FUTURE_SECS);
        for l in self.store.links_of(user_id).await? {
            for stream in self.store.streams_of(&l.hub_id).await? {
                self.store
                    .queue_history_purge(&HistoryPurge {
                        stream,
                        hub_id: l.hub_id.clone(),
                        before,
                    })
                    .await?;
            }
            for channel in self.channels.of_hub(&l.hub_id).await? {
                self.channels.delete(&channel).await?;
            }
            crate::link::forget_members(self.store.as_ref(), &l.hub_id).await?;
            self.store.delete_link(&l.hub_id).await?;
        }
        for m in self.store.memberships_of(user_id).await? {
            self.store.delete_member(&m.hub_id, user_id).await?;
        }
        for c in self.store.claims_of(user_id).await? {
            self.store.release_claim(&c.camera, user_id).await?;
        }
        for j in self.store.joins_of(user_id).await? {
            self.store.delete_join(&j.id).await?;
        }
        for b in self.store.backups_of(user_id).await? {
            self.store.delete_backup(&b.hub_id).await?;
        }
        self.store.delete_settings(user_id).await?;
        Ok(())
    }
}
