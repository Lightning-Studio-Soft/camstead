//! The recording service's part of an account's export and deletion
//! (`AccountHooks`, registered in `camstead_wiring::account_hooks`).
//!
//! Deleting the account deletes its clips right away (2026-12-05,
//! ADR 0029): the purge queues every camera prefix the account's document
//! knows (`REC#PURGE`) and the sweep's purge pass (hourly, and at the start
//! of the daily sweep) deletes them from the bucket, retrying until they're
//! gone. The request itself only queues, so it returns quickly.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_domain::auth::ExportResponse;
use camstead_domain::recording::{RETENTION_DAYS, camera_prefixes};
use camstead_platform::clock::Clock;
use camstead_platform::error::ApiError;
use camstead_platform::hooks::AccountHooks;
use serde_json::json;

use crate::plans::AccountRecording;
use crate::store::{RecordingStore, Versioned};

pub struct RecordingHooks {
    pub store: Arc<dyn RecordingStore>,
    pub clock: Arc<dyn Clock>,
}

/// A hub or camera id that can stand as one folder of a key: not empty,
/// no `/` (which would make it reach into another hub's or camera's
/// folder), not `.` or `..`, no control characters.
pub fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id != "."
        && id != ".."
        && !id.contains('/')
        && !id.chars().any(char::is_control)
}

/// The hub of a queued prefix if it is exactly `r<days>/<hubId>/<cameraId>/`
/// with a known retention and safe ids; `None` for anything else, which is
/// never deleted. The trailing `/` is the boundary: `r30/h/c1/` can't match
/// `r30/h/c10/…`, and no prefix shorter than one camera's is ever queued.
pub fn queued_hub(prefix: &str) -> Option<&str> {
    let mut parts = prefix.split('/');
    let (Some(days), Some(hub), Some(camera), Some(""), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return None;
    };
    let days: u32 = days.strip_prefix('r')?.parse().ok()?;
    (RETENTION_DAYS.contains(&days) && safe_id(hub) && safe_id(camera)).then_some(hub)
}

/// Every folder the account's clips can be in: `r<d>/<hubId>/<cameraId>/`
/// for every retention, for each camera it has a plan for (FTPS uploads
/// included: they go under the plan's prefixes), each camera a bundle
/// covers or covered, and each camera of a prefix it still writes or has
/// retired. A camera whose ids aren't [`safe_id`] is left out (and logged).
pub fn clip_prefixes(doc: &AccountRecording) -> Vec<String> {
    let mut cameras: Vec<(String, String)> = Vec::new();
    let mut add = |hub: &str, camera: &str| {
        let pair = (hub.to_string(), camera.to_string());
        if !cameras.contains(&pair) {
            cameras.push(pair);
        }
    };
    for c in &doc.cameras {
        add(&c.hub_id, &c.camera_id);
    }
    for c in &doc.bundle.cameras {
        add(&c.hub_id, &c.camera_id);
    }
    let listed = doc
        .writing
        .iter()
        .chain(doc.retired.iter().map(|r| &r.prefix));
    for p in listed {
        // Exactly `r<d>/<hubId>/<cameraId>/<stream>/`: an id with a `/`
        // in it makes more folders, and is left out.
        if let [_, hub, camera, _, ""] = p.split('/').collect::<Vec<_>>()[..] {
            add(hub, camera);
        }
    }
    let mut out = Vec::new();
    for (hub, camera) in cameras {
        if !(safe_id(&hub) && safe_id(&camera)) {
            tracing::warn!("recording purge: a camera with an unusable id left to its retention");
            continue;
        }
        out.extend(camera_prefixes(&hub, &camera));
    }
    out
}

#[async_trait]
impl AccountHooks for RecordingHooks {
    fn name(&self) -> &'static str {
        "recording"
    }

    async fn export(&self, user_id: &str, out: &mut ExportResponse) -> Result<(), ApiError> {
        let doc = self
            .store
            .load(user_id)
            .await?
            .map(|v| v.doc)
            .unwrap_or_default();
        let cameras: Vec<_> = doc
            .cameras
            .iter()
            .map(|c| {
                json!({
                    "hubId": c.hub_id,
                    "cameraId": c.camera_id,
                    "name": c.name,
                    "hasFtpsLogin": c.ftps.is_some(),
                })
            })
            .collect();
        out.sections.insert(
            "recording".into(),
            json!({
                "cameras": cameras,
                "hasClipKey": doc.clip_key.is_some(),
                "hasClipKeyring": doc.clip_keys.is_some(),
            }),
        );
        Ok(())
    }

    /// Queues the account's clips for deletion ([`clip_prefixes`],
    /// `REC#PURGE/<uid>`), removes FTPS camera logins and clears the account's
    /// recording document and sweep index (`REC#<uid>/PLANS`,
    /// `REC#INDEX/<uid>`, `REC#FTPS#<user>`). Queued first, so a purge that
    /// stops half way and runs again loses nothing.
    async fn purge(&self, user_id: &str) -> Result<(), ApiError> {
        let now = self.clock.now_secs();
        for _ in 0..4 {
            let Some(Versioned { doc, version }) = self.store.load(user_id).await? else {
                return Ok(());
            };
            let prefixes = clip_prefixes(&doc);
            if !prefixes.is_empty() {
                self.store.queue_purge(user_id, &prefixes, now).await?;
            }
            for c in &doc.cameras {
                if let Some(ftps) = &c.ftps {
                    self.store.set_ftps(&ftps.user, None, now).await?;
                }
            }
            if self
                .store
                .save(user_id, &AccountRecording::default(), Some(version), now)
                .await?
            {
                tracing::info!(
                    prefixes = prefixes.len(),
                    "recording purge: clips queued for deletion"
                );
                return Ok(());
            }
        }
        Err(ApiError::conflict())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plans::{BundleCamera, Retired, StoredCamera};

    #[test]
    fn only_whole_camera_folders_with_safe_ids_are_queued() {
        assert_eq!(queued_hub("r30/hub-1/cam_1/"), Some("hub-1"));
        assert_eq!(queued_hub("r180/h/c/"), Some("h"));
        for bad in [
            "",
            "r30/",
            "r30/h/",
            "r30/h/c",
            "r30/h/c/main/",
            "r30//c/",
            "r30/h//",
            "r31/h/c/",
            "x30/h/c/",
            "r30/../c/",
            "r30/h/./",
            "dev/r30/h/c/",
        ] {
            assert_eq!(queued_hub(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn every_camera_the_account_knows_every_retention() {
        let mut doc = AccountRecording::default();
        doc.cameras.push(StoredCamera::new("h1", "c1", "Porch"));
        doc.bundle.cameras.push(BundleCamera {
            hub_id: "h1".into(),
            camera_id: "c2".into(),
            name: "Yard".into(),
            off: true,
            streams: vec![],
            ended_at: None,
            delete_at: None,
        });
        doc.retired.push(Retired {
            prefix: "r7/h2/c3/sub/".into(),
            delete_at: chrono::DateTime::from_timestamp(0, 0).unwrap(),
        });
        // Ids that would reach into another folder are never queued.
        doc.cameras.push(StoredCamera::new("h1/c1", "x", "Odd"));
        doc.cameras.push(StoredCamera::new("h3", "..", "Odd"));
        doc.retired.push(Retired {
            prefix: "r7/h1/c1/x/main/".into(),
            delete_at: chrono::DateTime::from_timestamp(0, 0).unwrap(),
        });
        let p = clip_prefixes(&doc);
        assert_eq!(p.len(), 3 * RETENTION_DAYS.len());
        for d in RETENTION_DAYS {
            for (h, c) in [("h1", "c1"), ("h1", "c2"), ("h2", "c3")] {
                assert!(p.contains(&format!("r{d}/{h}/{c}/")));
            }
        }
        assert!(p.iter().all(|x| queued_hub(x).is_some()));
    }
}
