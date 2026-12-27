//! What the homes service keeps, and the store behind it: memory here
//! ([`crate::memory::MemoryHomes`]), DynamoDB in Camstead cloud
//! (`camstead_aws::DdbHomes`). Every store passes
//! [`crate::testing::store_scenarios`].

use std::sync::Arc;

use async_trait::async_trait;
use camstead_domain::Timestamp;
use camstead_domain::homes::{BackupMeta, Home, JoinState};
use camstead_domain::relay::millis;
use camstead_plans::HubOwners;
use camstead_platform::error::ApiError;
use serde::{Deserialize, Serialize};

/// A hub linked to its owner's account (§1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub hub_id: String,
    pub account_id: String,
    pub name: String,
    pub public_key: String,
    pub cert_fingerprint: String,
    pub lan_addresses: Vec<String>,
    #[serde(with = "millis")]
    pub linked_at: Timestamp,
    #[serde(with = "millis")]
    pub updated_at: Timestamp,
}

impl Link {
    pub fn home(&self) -> Home {
        Home {
            hub_id: self.hub_id.clone(),
            name: self.name.clone(),
            public_key: self.public_key.clone(),
            cert_fingerprint: self.cert_fingerprint.clone(),
            lan_addresses: self.lan_addresses.clone(),
            linked_at: self.linked_at,
            updated_at: self.updated_at,
            owner: true,
        }
    }

    /// The same home, as one of its members sees it.
    pub fn home_of(&self, member: &Member) -> Home {
        Home {
            linked_at: member.since,
            owner: false,
            ..self.home()
        }
    }
}

/// An account that belongs to a hub without owning it (§1a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub hub_id: String,
    pub account_id: String,
    #[serde(with = "millis")]
    pub since: Timestamp,
}

/// A camera an account holds (§3), by its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub camera: String,
    pub account_id: String,
    /// The hub it was added to.
    pub hub_id: String,
    /// The owner's name for it.
    pub camera_name: String,
    #[serde(with = "millis")]
    pub claimed_at: Timestamp,
}

/// An "Ask to join": a claimed camera (§3), or a whole home (§2a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRecord {
    pub id: String,
    /// The camera's hash; empty with `home`.
    pub camera: String,
    /// The whole home `owner_hub`: both names are the home's then.
    #[serde(default)]
    pub home: bool,
    pub owner_account: String,
    pub owner_hub: String,
    pub owner_camera_name: String,
    pub asker_account: String,
    pub asker_camera_name: String,
    /// The asker's X25519 key.
    pub public_key: String,
    pub device_name: String,
    pub state: JoinState,
    #[serde(with = "millis")]
    pub created_at: Timestamp,
    #[serde(with = "millis")]
    pub expires_at: Timestamp,
    #[serde(default)]
    pub invite: Option<String>,
}

impl JoinRecord {
    /// `expired` once its time is up, whatever it was.
    pub fn state_at(&self, now: Timestamp) -> JoinState {
        if now >= self.expires_at {
            JoinState::Expired
        } else {
            self.state
        }
    }
}

/// A hub's encrypted backup (§4). `sealed` is empty in listings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRecord {
    pub hub_id: String,
    /// The hub's owner account when it was uploaded.
    pub account_id: String,
    pub hub_name: String,
    pub key_id: String,
    pub cameras: u32,
    pub bytes: u64,
    #[serde(default)]
    pub sealed: String,
    #[serde(with = "millis")]
    pub uploaded_at: Timestamp,
    /// When the account was last seen with a plan that includes backups.
    #[serde(with = "millis")]
    pub paid_seen_at: Timestamp,
    /// The end of the paid period known then (None: lifetime, or granted).
    #[serde(with = "millis::option")]
    pub paid_until: Option<Timestamp>,
    /// When its hub was first seen not linked to the account any more; the
    /// backup is kept 90 days from then (None: linked).
    #[serde(default, with = "millis::option")]
    pub unlinked_at: Option<Timestamp>,
}

impl BackupRecord {
    /// Which write of the record this is: what a later change or deletion
    /// is conditional on, so it never hits a backup uploaded (or a date
    /// moved) meanwhile.
    pub fn stamp(&self) -> String {
        let ms = |t: &Timestamp| t.timestamp_millis();
        format!(
            "{}|{}|{}",
            ms(&self.uploaded_at),
            ms(&self.paid_seen_at),
            self.unlinked_at.as_ref().map(ms).unwrap_or(0)
        )
    }

    pub fn meta(&self, restorable_until: Option<Timestamp>) -> BackupMeta {
        BackupMeta {
            hub_id: self.hub_id.clone(),
            hub_name: self.hub_name.clone(),
            key_id: self.key_id.clone(),
            cameras: self.cameras,
            bytes: self.bytes,
            uploaded_at: self.uploaded_at,
            restorable_until,
        }
    }
}

/// An account's synced app settings (§5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsRecord {
    pub account_id: String,
    pub settings: serde_json::Value,
    pub revision: u64,
    #[serde(with = "millis")]
    pub updated_at: Timestamp,
}

/// One sealed alert in a history stream (§6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRecord {
    pub id: String,
    #[serde(with = "millis")]
    pub at: Timestamp,
    pub sealed: String,
    /// Unix seconds; gone from then on.
    pub expires_at: i64,
}

/// A history stream of a deleted account, waiting for the sweep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPurge {
    pub stream: String,
    pub hub_id: String,
    /// When the account was deleted: what a later owner of the same hub
    /// uploads stays.
    #[serde(with = "millis")]
    pub before: Timestamp,
}

#[async_trait]
pub trait HomeStore: Send + Sync {
    // ---- links ------------------------------------------------------------

    /// Stores the hub's link, replacing any (and its old account's index).
    async fn put_link(&self, link: &Link) -> Result<(), ApiError>;
    async fn link(&self, hub_id: &str) -> Result<Option<Link>, ApiError>;
    async fn links_of(&self, account_id: &str) -> Result<Vec<Link>, ApiError>;
    /// Removes the link; returns what was there.
    async fn delete_link(&self, hub_id: &str) -> Result<Option<Link>, ApiError>;

    // ---- members (§1a) ------------------------------------------------------

    async fn put_member(&self, member: &Member) -> Result<(), ApiError>;
    async fn member(&self, hub_id: &str, account_id: &str) -> Result<Option<Member>, ApiError>;
    async fn members_of(&self, hub_id: &str) -> Result<Vec<Member>, ApiError>;
    /// The hubs the account is a member of.
    async fn memberships_of(&self, account_id: &str) -> Result<Vec<Member>, ApiError>;
    async fn delete_member(&self, hub_id: &str, account_id: &str) -> Result<(), ApiError>;

    /// Marks a single-use token id as spent until `expires_at` (unix
    /// seconds); false if it already was.
    async fn spend(&self, jti: &str, expires_at: i64, now: i64) -> Result<bool, ApiError>;

    // ---- claims -----------------------------------------------------------

    async fn claim(&self, camera: &str) -> Result<Option<Claim>, ApiError>;
    /// Writes `claim` if the camera's holder is still `expected` (`None`:
    /// unclaimed); false when it changed meanwhile.
    async fn swap_claim(&self, claim: &Claim, expected: Option<&str>) -> Result<bool, ApiError>;
    /// Removes the claim if `account_id` holds it.
    async fn release_claim(&self, camera: &str, account_id: &str) -> Result<bool, ApiError>;
    async fn claims_of(&self, account_id: &str) -> Result<Vec<Claim>, ApiError>;

    // ---- join requests ------------------------------------------------------

    async fn put_join(&self, join: &JoinRecord) -> Result<(), ApiError>;
    async fn join(&self, id: &str) -> Result<Option<JoinRecord>, ApiError>;
    /// The requests the account made or received.
    async fn joins_of(&self, account_id: &str) -> Result<Vec<JoinRecord>, ApiError>;
    async fn delete_join(&self, id: &str) -> Result<(), ApiError>;

    // ---- backups ------------------------------------------------------------

    /// One per hub, replacing the last (and moving its account's index).
    async fn put_backup(&self, backup: &BackupRecord) -> Result<(), ApiError>;
    async fn backup(&self, hub_id: &str) -> Result<Option<BackupRecord>, ApiError>;
    /// The account's backups, without `sealed`.
    async fn backups_of(&self, account_id: &str) -> Result<Vec<BackupRecord>, ApiError>;
    /// Every backup, without `sealed`, a page at a time: the sweep's list.
    /// `after` is the last hub id of the page before.
    async fn backups_page(
        &self,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BackupRecord>, ApiError>;
    /// Sets the dates beside the sealed bytes to `next`'s, if the backup is
    /// still as `seen` (its [`BackupRecord::stamp`]); false when it changed.
    async fn update_backup(
        &self,
        seen: &BackupRecord,
        next: &BackupRecord,
    ) -> Result<bool, ApiError>;
    /// Deletes the backup if it's still as `seen`; false when it changed.
    async fn expire_backup(&self, seen: &BackupRecord) -> Result<bool, ApiError>;
    async fn delete_backup(&self, hub_id: &str) -> Result<(), ApiError>;

    // ---- settings -----------------------------------------------------------

    async fn settings(&self, account_id: &str) -> Result<Option<SettingsRecord>, ApiError>;
    /// Writes if the stored revision is `expected` (0: nothing stored yet).
    async fn put_settings(&self, rec: &SettingsRecord, expected: u64) -> Result<bool, ApiError>;
    async fn delete_settings(&self, account_id: &str) -> Result<(), ApiError>;

    // ---- history ------------------------------------------------------------

    /// Binds the stream to the hub on first use, until `expires_at` (unix
    /// seconds; moved on as it's used); false if another hub's.
    async fn bind_stream(
        &self,
        stream: &str,
        hub_id: &str,
        expires_at: i64,
    ) -> Result<bool, ApiError>;
    /// The streams bound to the hub.
    async fn streams_of(&self, hub_id: &str) -> Result<Vec<String>, ApiError>;
    /// Queues everything in the stream up to `before` for deletion.
    async fn queue_history_purge(&self, purge: &HistoryPurge) -> Result<(), ApiError>;
    async fn history_purges(&self) -> Result<Vec<HistoryPurge>, ApiError>;
    /// Deletes the stream's entries older than `purge.before`, then (when
    /// nothing newer is there) its binding, and takes it off the queue.
    async fn purge_history(&self, purge: &HistoryPurge) -> Result<u64, ApiError>;
    async fn put_history(&self, stream: &str, entries: &[HistoryRecord]) -> Result<(), ApiError>;
    /// Newest first, strictly older than `before_ms` (unix milliseconds),
    /// and unexpired at `now` (unix seconds).
    async fn history(
        &self,
        stream: &str,
        before_ms: Option<i64>,
        limit: usize,
        now: i64,
    ) -> Result<Vec<HistoryRecord>, ApiError>;
}

/// [`HubOwners`] from any [`HomeStore`]: a hub's owner is the account it's
/// linked to (the relay allowance and alert limits read it).
pub struct StoreOwners(pub Arc<dyn HomeStore>);

#[async_trait]
impl HubOwners for StoreOwners {
    async fn owner_of(&self, hub_id: &str) -> Result<Option<String>, ApiError> {
        Ok(self.0.link(hub_id).await?.map(|l| l.account_id))
    }
}
