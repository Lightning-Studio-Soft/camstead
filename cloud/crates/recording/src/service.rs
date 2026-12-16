//! The account documents in use: read, decide (`plans.rs`), save, retry
//! when another request saved first; and what a hub is told.

use std::sync::Arc;

use camstead_domain::Timestamp;
use camstead_domain::plans::CloudPlan;
use camstead_domain::recording::{
    ClipKey, ClipKeys, FtpsAuth, HubCameraState, HubRecording, HubRecordingRequest,
    RecordingEntitlement, RecordingSubscription, SealTo, camera_prefixes,
};
use camstead_plans::HubOwners;
use camstead_platform::clock::Clock;
use camstead_platform::error::{ApiError, ErrorCode};
use camstead_platform::ids::{ct_eq, random_token, sha256_hex};
use chrono::Duration;

use crate::minter::{Access, Minter};
use crate::plans::{AccountRecording, FtpsRecord};
use crate::store::{RecordingStore, Versioned};
use crate::subscriptions::RecordingSubscriptions;

/// A hub with cameras listed asks again this often; one without, rarely.
pub const CHECK_WITH_CAMERAS: Duration = Duration::minutes(15);
pub const CHECK_WITHOUT: Duration = Duration::hours(6);
/// Ask again this long before credentials expire.
const BEFORE_EXPIRY: Duration = Duration::minutes(5);
const SAVE_TRIES: usize = 4;

/// The recording subscription and the paid cloud bundle.
pub type Paid = (Option<RecordingSubscription>, Option<CloudPlan>);

pub struct RecordingService {
    pub store: Arc<dyn RecordingStore>,
    pub subscriptions: Arc<dyn RecordingSubscriptions>,
    pub owners: Arc<dyn HubOwners>,
    pub minter: Arc<dyn Minter>,
    pub clock: Arc<dyn Clock>,
}

impl RecordingService {
    async fn subscription(&self, account: &str) -> Result<Option<RecordingSubscription>, ApiError> {
        self.subscriptions.recording_subscription(account).await
    }

    /// The recording tier and the paid cloud bundle (ADR 0118).
    async fn paid(&self, account: &str) -> Result<Paid, ApiError> {
        futures::try_join!(
            self.subscription(account),
            self.subscriptions.cloud_plan(account)
        )
    }

    /// Reads the account's document, applies `change` and the rules, and
    /// saves it (again from a fresh read if another request saved first).
    /// Returns the document as saved and the subscription.
    pub async fn update<F>(
        &self,
        account: &str,
        change: F,
    ) -> Result<(AccountRecording, Option<RecordingSubscription>), ApiError>
    where
        F: FnMut(&mut AccountRecording, Timestamp) -> Result<(), ApiError> + Send,
    {
        let (doc, (sub, _)) = self.update_paid(account, change).await?;
        Ok((doc, sub))
    }

    /// [`Self::update`], also answering the paid cloud bundle.
    pub async fn update_paid<F>(
        &self,
        account: &str,
        mut change: F,
    ) -> Result<(AccountRecording, Paid), ApiError>
    where
        F: FnMut(&mut AccountRecording, Timestamp) -> Result<(), ApiError> + Send,
    {
        let (sub, cloud) = self.paid(account).await?;
        for _ in 0..SAVE_TRIES {
            let now = self.clock.now();
            let current = self.store.load(account).await?;
            let (mut doc, version) = match &current {
                Some(Versioned { doc, version }) => (doc.clone(), Some(*version)),
                None => (AccountRecording::default(), None),
            };
            let before = doc.clone();
            change(&mut doc, now)?;
            doc.decide_with(sub.as_ref(), cloud, now);
            if doc == before {
                return Ok((doc, (sub, cloud)));
            }
            if self
                .store
                .save(account, &doc, version, now.timestamp())
                .await?
            {
                return Ok((doc, (sub, cloud)));
            }
        }
        Err(ApiError::conflict())
    }

    /// The account's plans now (deciding, so a lapse shows at once).
    pub async fn entitlement(&self, account: &str) -> Result<RecordingEntitlement, ApiError> {
        let (doc, (sub, cloud)) = self.update_paid(account, |_, _| Ok(())).await?;
        Ok(doc.entitlement_with(sub.as_ref(), cloud, self.clock.now()))
    }

    /// The same, read only (nothing saved: the hub's next request, the app
    /// or the sweep saves the decisions). `recording` in the entitlements.
    pub async fn view(&self, account: &str) -> Result<RecordingEntitlement, ApiError> {
        let (current, (sub, cloud)) =
            futures::try_join!(self.store.load(account), self.paid(account))?;
        let mut doc = current.map(|v| v.doc).unwrap_or_default();
        doc.decide_with(sub.as_ref(), cloud, self.clock.now());
        Ok(doc.entitlement_with(sub.as_ref(), cloud, self.clock.now()))
    }

    /// `PUT /v1/recording/covered/{hubId}/{cameraId}`: leave a camera out of
    /// the bundle or put it back (`404` for a camera its hub never reported).
    pub async fn set_covered(
        &self,
        account: &str,
        hub_id: &str,
        camera_id: &str,
        off: bool,
    ) -> Result<RecordingEntitlement, ApiError> {
        let (doc, (sub, cloud)) = self
            .update_paid(account, |doc, _| {
                let b = doc
                    .bundle
                    .cameras
                    .iter_mut()
                    .find(|b| b.is(hub_id, camera_id))
                    .ok_or_else(|| ApiError::new(ErrorCode::NotFound))?;
                b.off = off;
                Ok(())
            })
            .await?;
        Ok(doc.entitlement_with(sub.as_ref(), cloud, self.clock.now()))
    }

    /// What the sweep measured (or the local server's `/_local/recording/usage`).
    pub async fn set_usage(
        &self,
        account: &str,
        used_bytes: u64,
        thinned: bool,
    ) -> Result<AccountRecording, ApiError> {
        let (doc, _) = self
            .update(account, |doc, now| {
                doc.bundle.used_bytes = used_bytes;
                doc.bundle.measured_at = Some(now);
                if thinned {
                    doc.bundle.thinned_at = Some(now);
                }
                Ok(())
            })
            .await?;
        Ok(doc)
    }
}

/// What the sweep measured of one account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Measured {
    /// The bundle's bytes, and whether its oldest days were deleted
    /// (`None`: no bundle).
    pub bundle: Option<(u64, bool)>,
    /// The per-camera plans' bytes.
    pub own: u64,
}

impl RecordingService {
    pub async fn set_measured(&self, account: &str, m: Measured) -> Result<(), ApiError> {
        self.update(account, |doc, now| {
            if let Some((used, thinned)) = m.bundle {
                doc.bundle.used_bytes = used;
                doc.bundle.measured_at = Some(now);
                if thinned {
                    doc.bundle.thinned_at = Some(now);
                }
            }
            if m.own > 0 || doc.own.measured_at.is_some() || doc.asked_total() > 0 {
                doc.own.used_bytes = m.own;
                doc.own.measured_at = Some(now);
            }
            Ok(())
        })
        .await
        .map(|_| ())
    }
}

#[async_trait::async_trait]
impl camstead_commerce::RecordingView for RecordingService {
    async fn recording(&self, account: &str) -> Result<RecordingEntitlement, ApiError> {
        self.view(account).await
    }
}

impl RecordingService {
    /// Whether `account` owns `hub`.
    pub async fn owns(&self, account: &str, hub_id: &str) -> Result<bool, ApiError> {
        Ok(self.owners.owner_of(hub_id).await?.as_deref() == Some(account))
    }

    /// `POST /v1/recording/hub`: what this hub uploads, with credentials
    /// scoped to exactly that. The hub's figures are kept for prices.
    pub async fn hub(
        &self,
        hub_id: &str,
        req: &HubRecordingRequest,
    ) -> Result<HubRecording, ApiError> {
        let now = self.clock.now();
        let nothing = HubRecording {
            cameras: vec![],
            storage: None,
            upload: None,
            read: None,
            check_again_at: now + CHECK_WITHOUT,
        };
        let Some(account) = self.owners.owner_of(hub_id).await? else {
            return Ok(nothing);
        };
        let reported: Vec<(String, String)> = req
            .cameras
            .iter()
            .map(|c| (c.camera_id.clone(), c.name.clone()))
            .collect();
        let (doc, _) = self
            .update(&account, |doc, _| {
                doc.bundle.report(hub_id, &reported);
                for c in &req.cameras {
                    if let Some(stored) = doc.camera_mut(hub_id, &c.camera_id) {
                        if stored.hub_usage.as_ref() != Some(&c.usage)
                            && worth_saving(stored.hub_usage.as_ref(), &c.usage)
                        {
                            stored.hub_usage = Some(c.usage.clone());
                        }
                        let name = c.name.trim();
                        if !name.is_empty() && name.len() <= 64 && stored.name != name {
                            stored.name = name.to_string();
                        }
                    }
                }
                Ok(())
            })
            .await?;
        let cameras = doc.hub_cameras(hub_id, now);
        if cameras.is_empty() {
            return Ok(nothing);
        }
        let write: Vec<String> = cameras
            .iter()
            .filter(|c| c.state == HubCameraState::Active)
            .flat_map(|c| c.streams.iter().map(|s| s.prefix.clone()))
            .collect();
        let read: Vec<String> = cameras
            .iter()
            .flat_map(|c| camera_prefixes(hub_id, &c.camera_id))
            .collect();
        let upload = if write.is_empty() {
            None
        } else {
            Some(self.minter.mint(Access::Upload, &write, now).await?)
        };
        let read = Some(self.minter.mint(Access::Read, &read, now).await?);
        let expiry = upload
            .iter()
            .chain(read.iter())
            .map(|c| c.expires_at)
            .min()
            .unwrap_or(now + CHECK_WITH_CAMERAS);
        Ok(HubRecording {
            cameras,
            storage: Some(self.minter.storage()),
            upload,
            read,
            check_again_at: (now + CHECK_WITH_CAMERAS).min(expiry - BEFORE_EXPIRY),
        })
    }
}

impl RecordingService {
    /// `POST /v1/recording/ftps`: a new FTPS login (user, password) for a
    /// camera of the hub with a plan on its owner's account (ADR 0034). The
    /// camera's last login stops working.
    pub async fn ftps_login(
        &self,
        hub_id: &str,
        camera_id: &str,
    ) -> Result<(String, String), ApiError> {
        let Some(account) = self.owners.owner_of(hub_id).await? else {
            return Err(ApiError::new(ErrorCode::NotLinked));
        };
        // Short and plain: cameras keep these in small fields.
        let user = format!("c{}", &sha256_hex(random_token(16))[..15]);
        let password = sha256_hex(random_token(32))[..32].to_string();
        let record = FtpsRecord {
            user: user.clone(),
            password_hash: sha256_hex(&password),
        };
        let mut old = None;
        self.update(&account, |doc, _| {
            let camera = doc
                .camera_mut(hub_id, camera_id)
                .ok_or_else(ApiError::not_found)?;
            old = camera.ftps.replace(record.clone()).map(|r| r.user);
            Ok(())
        })
        .await?;
        let now = self.clock.now_secs();
        self.store.set_ftps(&user, Some(&account), now).await?;
        if let Some(old) = old.filter(|o| *o != user) {
            self.store.set_ftps(&old, None, now).await?;
        }
        Ok((user, password))
    }

    /// `POST /v1/recording/ftps/auth`: the camera behind a login, and where
    /// it may upload now: its plan's stream (the camera sends one) with
    /// credentials for that prefix only. `None`: not a login.
    pub async fn ftps_auth(
        &self,
        user: &str,
        password: &str,
    ) -> Result<Option<FtpsAuth>, ApiError> {
        let Some(account) = self.store.ftps_account(user).await? else {
            return Ok(None);
        };
        let now = self.clock.now();
        // Decided (and saved) first, so a lapse refuses uploads at once.
        let (doc, _) = self.update(&account, |_, _| Ok(())).await?;
        let Some(camera) = doc
            .cameras
            .iter()
            .find(|c| c.ftps.as_ref().is_some_and(|r| r.user == user))
        else {
            return Ok(None);
        };
        let hash = camera
            .ftps
            .as_ref()
            .map(|r| r.password_hash.as_str())
            .unwrap_or_default();
        if !ct_eq(&sha256_hex(password), hash) {
            return Ok(None);
        }
        // An unlinked hub's camera stops receiving upload credentials at once.
        let owns = self.owns(&account, &camera.hub_id).await?;
        let stream = owns
            .then(|| {
                doc.hub_cameras(&camera.hub_id, now)
                    .into_iter()
                    .find(|c| c.camera_id == camera.camera_id && c.state == HubCameraState::Active)
                    .and_then(|c| c.streams.into_iter().next())
            })
            .flatten();
        let upload = match &stream {
            Some(s) => Some(
                self.minter
                    .mint(Access::Upload, std::slice::from_ref(&s.prefix), now)
                    .await?,
            ),
            None => None,
        };
        // Encrypted with the account's key (ADR 0035), when it has one.
        let seal_to = stream.as_ref().and(doc.clip_key.as_ref()).map(|k| SealTo {
            key_id: k.key_id.clone(),
            public_key: k.public_key.clone(),
        });
        Ok(Some(FtpsAuth {
            hub_id: camera.hub_id.clone(),
            camera_id: camera.camera_id.clone(),
            storage: stream.as_ref().map(|_| self.minter.storage()),
            seal_to,
            stream,
            upload,
        }))
    }
}

impl RecordingService {
    /// `GET /v1/recording/clip-key`: the account's current clip key (ADR 0035).
    pub async fn clip_key(&self, account: &str) -> Result<Option<ClipKey>, ApiError> {
        Ok(self.store.load(account).await?.and_then(|v| v.doc.clip_key))
    }

    /// `PUT /v1/recording/clip-key`: the ingest seals with this public key from
    /// now on. Only the phones hold the private key.
    pub async fn set_clip_key(&self, account: &str, public_key: &str) -> Result<ClipKey, ApiError> {
        let raw = camstead_clipseal::decode_key(public_key)
            .map_err(|_| ApiError::bad_request("Not an X25519 public key"))?;
        let mut set = None;
        self.update(account, |doc, now| {
            let key = ClipKey {
                key_id: camstead_clipseal::key_id_text(&raw),
                public_key: public_key.trim().to_string(),
                set_at: now,
            };
            if doc.clip_key.as_ref().map(|k| &k.key_id) != Some(&key.key_id) {
                doc.clip_key = Some(key);
            }
            set = doc.clip_key.clone();
            Ok(())
        })
        .await?;
        set.ok_or_else(|| ApiError::internal("clip key not saved"))
    }

    /// `DELETE /v1/recording/clip-key`: new clips are stored plain again.
    pub async fn clear_clip_key(&self, account: &str) -> Result<(), ApiError> {
        self.update(account, |doc, _| {
            doc.clip_key = None;
            Ok(())
        })
        .await
        .map(|_| ())
    }

    /// `GET /v1/recording/clip-keys`: the keyring as the phone sealed it.
    pub async fn clip_keys(&self, account: &str) -> Result<Option<ClipKeys>, ApiError> {
        Ok(self
            .store
            .load(account)
            .await?
            .and_then(|v| v.doc.clip_keys))
    }

    /// `PUT /v1/recording/clip-keys`: kept as it is; the cloud can't read it.
    pub async fn set_clip_keys(
        &self,
        account: &str,
        sealed: &str,
        code_key_id: &str,
    ) -> Result<(), ApiError> {
        self.update(account, |doc, now| {
            doc.clip_keys = Some(ClipKeys {
                sealed: sealed.to_string(),
                code_key_id: code_key_id.to_string(),
                updated_at: now,
            });
            Ok(())
        })
        .await
        .map(|_| ())
    }
}
/// Saving a hub's figures costs a write: only when one moved by a tenth or
/// more, or a field stopped being an estimate.
fn worth_saving(
    old: Option<&camstead_domain::recording::CameraUsage>,
    new: &camstead_domain::recording::CameraUsage,
) -> bool {
    let Some(old) = old else { return true };
    let moved = |a: u64, b: u64| a.abs_diff(b) * 10 >= a.max(1);
    old.estimated != new.estimated
        || moved(old.main_bps, new.main_bps)
        || moved(old.sub_bps, new.sub_bps)
        || moved(u64::from(old.events_per_day), u64::from(new.events_per_day))
        || moved(
            u64::from(old.event_seconds_per_day),
            u64::from(new.event_seconds_per_day),
        )
        || moved(u64::from(old.away_permille), u64::from(new.away_permille))
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_domain::recording::CameraUsage;

    #[test]
    fn small_changes_in_the_hubs_figures_arent_saved() {
        let a = CameraUsage::defaults();
        assert!(worth_saving(None, &a));
        let mut b = a.clone();
        b.sub_bps = a.sub_bps + 1000;
        assert!(!worth_saving(Some(&a), &b));
        b.sub_bps = a.sub_bps * 2;
        assert!(worth_saving(Some(&a), &b));
        let mut c = a.clone();
        c.estimated.clear();
        assert!(worth_saving(Some(&a), &c));
    }
}
