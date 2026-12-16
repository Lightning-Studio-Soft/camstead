//! Where accounts' recording documents live: one item per account, saved
//! only if nobody saved it since it was read (a version number), and an
//! index of the accounts that have one (for the daily sweep).
//!
//! DynamoDB, in `camstead-hubs-{env}`:
//!
//! | pk | sk | attributes |
//! |---|---|---|
//! | `REC#<accountId>` | `PLANS` | doc (JSON of [`AccountRecording`]), version, updatedAt |
//! | `REC#INDEX` | `<accountId>` | updatedAt |
//! | `REC#PURGE` | `<accountId>` | prefixes (list), version, queuedAt, updatedAt: a deleted account's clips still to delete |

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use camstead_aws::ddb;
use camstead_platform::error::ApiError;

use crate::plans::AccountRecording;

/// A document and the version it was read at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Versioned {
    pub doc: AccountRecording,
    pub version: u64,
}

/// A deleted account's clips still to delete from the bucket (the camera
/// prefixes `RecordingHooks::purge` queued), as read at `version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgeJob {
    pub account_id: String,
    pub prefixes: Vec<String>,
    pub version: u64,
    /// When it was first queued (unix seconds).
    pub queued_at: i64,
}

#[async_trait]
pub trait RecordingStore: Send + Sync {
    /// The account's document (`None` before its first plan).
    async fn load(&self, account_id: &str) -> Result<Option<Versioned>, ApiError>;

    /// Saves `doc` if the stored version is still `expected` (`None`: not
    /// stored yet). An empty document is deleted. `Ok(false)`: someone saved
    /// first; read again.
    async fn save(
        &self,
        account_id: &str,
        doc: &AccountRecording,
        expected: Option<u64>,
        now: i64,
    ) -> Result<bool, ApiError>;

    /// Accounts with a document, in order, after `after`; at most `limit`.
    async fn accounts(&self, after: Option<&str>, limit: usize) -> Result<Vec<String>, ApiError>;

    /// The account a camera's FTPS login belongs to (ADR 0034).
    async fn ftps_account(&self, user: &str) -> Result<Option<String>, ApiError>;

    /// Points the login `user` at `account_id` (`None`: forgets it).
    async fn set_ftps(
        &self,
        user: &str,
        account_id: Option<&str>,
        now: i64,
    ) -> Result<(), ApiError>;

    /// Adds `prefixes` to the account's queued clip deletion (account
    /// deletion; apart from the plans, which the purge clears).
    async fn queue_purge(
        &self,
        account_id: &str,
        prefixes: &[String],
        now: i64,
    ) -> Result<(), ApiError>;

    /// Queued deletions, by account, after `after`; at most `limit`.
    async fn purges(&self, after: Option<&str>, limit: usize) -> Result<Vec<PurgeJob>, ApiError>;

    /// Keeps only `left` of `job` (empty: done, forgotten) if it's still
    /// at `job.version`. `Ok(false)`: queued again meanwhile; the next pass
    /// reads it again (deleting twice is harmless).
    async fn set_purge(&self, job: &PurgeJob, left: &[String], now: i64) -> Result<bool, ApiError>;
}

/// `prefixes` added to `current`, each once, in order.
fn union(current: &[String], prefixes: &[String]) -> Vec<String> {
    let mut out = current.to_vec();
    for p in prefixes {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    out
}

// ---- memory ------------------------------------------------------------

/// In this process (tests, the local server without DynamoDB).
#[derive(Default)]
pub struct MemoryRecordingStore(
    Mutex<BTreeMap<String, Versioned>>,
    Mutex<BTreeMap<String, String>>,
    Mutex<BTreeMap<String, PurgeJob>>,
);

impl MemoryRecordingStore {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, Versioned>>, ApiError> {
        self.0
            .lock()
            .map_err(|_| ApiError::internal("recording store lock"))
    }
}

#[async_trait]
impl RecordingStore for MemoryRecordingStore {
    async fn load(&self, account_id: &str) -> Result<Option<Versioned>, ApiError> {
        Ok(self.lock()?.get(account_id).cloned())
    }

    async fn save(
        &self,
        account_id: &str,
        doc: &AccountRecording,
        expected: Option<u64>,
        _now: i64,
    ) -> Result<bool, ApiError> {
        let mut m = self.lock()?;
        let current = m.get(account_id).map(|v| v.version);
        if current != expected {
            return Ok(false);
        }
        if doc.is_empty() {
            m.remove(account_id);
        } else {
            m.insert(
                account_id.to_string(),
                Versioned {
                    doc: doc.clone(),
                    version: expected.unwrap_or(0) + 1,
                },
            );
        }
        Ok(true)
    }

    async fn accounts(&self, after: Option<&str>, limit: usize) -> Result<Vec<String>, ApiError> {
        Ok(self
            .lock()?
            .keys()
            .filter(|k| after.is_none_or(|a| k.as_str() > a))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn ftps_account(&self, user: &str) -> Result<Option<String>, ApiError> {
        let m = self
            .1
            .lock()
            .map_err(|_| ApiError::internal("recording store lock"))?;
        Ok(m.get(user).cloned())
    }

    async fn set_ftps(
        &self,
        user: &str,
        account_id: Option<&str>,
        _now: i64,
    ) -> Result<(), ApiError> {
        let mut m = self
            .1
            .lock()
            .map_err(|_| ApiError::internal("recording store lock"))?;
        match account_id {
            Some(a) => m.insert(user.to_string(), a.to_string()),
            None => m.remove(user),
        };
        Ok(())
    }

    async fn queue_purge(
        &self,
        account_id: &str,
        prefixes: &[String],
        now: i64,
    ) -> Result<(), ApiError> {
        let mut m = self
            .2
            .lock()
            .map_err(|_| ApiError::internal("recording store lock"))?;
        let job = m.entry(account_id.to_string()).or_insert(PurgeJob {
            account_id: account_id.to_string(),
            prefixes: Vec::new(),
            version: 0,
            queued_at: now,
        });
        job.prefixes = union(&job.prefixes, prefixes);
        job.version += 1;
        Ok(())
    }

    async fn purges(&self, after: Option<&str>, limit: usize) -> Result<Vec<PurgeJob>, ApiError> {
        let m = self
            .2
            .lock()
            .map_err(|_| ApiError::internal("recording store lock"))?;
        Ok(m.iter()
            .filter(|(k, _)| after.is_none_or(|a| k.as_str() > a))
            .take(limit)
            .map(|(_, j)| j.clone())
            .collect())
    }

    async fn set_purge(
        &self,
        job: &PurgeJob,
        left: &[String],
        _now: i64,
    ) -> Result<bool, ApiError> {
        let mut m = self
            .2
            .lock()
            .map_err(|_| ApiError::internal("recording store lock"))?;
        let Some(stored) = m.get_mut(&job.account_id) else {
            return Ok(false);
        };
        if stored.version != job.version {
            return Ok(false);
        }
        if left.is_empty() {
            m.remove(&job.account_id);
        } else {
            stored.prefixes = left.to_vec();
            stored.version += 1;
        }
        Ok(true)
    }
}

// ---- DynamoDB ----------------------------------------------------------

/// A save that didn't happen.
enum Failed {
    /// Someone saved first.
    Conditional,
    Other(String),
}

impl Failed {
    fn from_sdk<E, R>(e: aws_sdk_dynamodb::error::SdkError<E, R>) -> Self
    where
        E: aws_sdk_dynamodb::error::ProvideErrorMetadata + std::fmt::Debug,
        R: std::fmt::Debug,
    {
        if ddb::is_conditional_failure(&e) {
            Failed::Conditional
        } else {
            Failed::Other(format!("{e:?}"))
        }
    }
}

#[derive(Clone)]
pub struct DdbRecordingStore {
    client: Client,
    table: String,
}

pub const PLANS_SK: &str = "PLANS";
pub const INDEX_PK: &str = "REC#INDEX";
pub const FTPS_SK: &str = "FTPS";
pub const PURGE_PK: &str = "REC#PURGE";

pub fn ftps_pk(user: &str) -> String {
    format!("REC#FTPS#{user}")
}

pub fn account_pk(account_id: &str) -> String {
    format!("REC#{account_id}")
}

impl DdbRecordingStore {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }

    async fn index(&self, account_id: &str, keep: bool, now: i64) -> Result<(), ApiError> {
        if keep {
            let mut item = ddb::key(INDEX_PK, account_id);
            item.insert("updatedAt".into(), ddb::n(now));
            self.client
                .put_item()
                .table_name(&self.table)
                .set_item(Some(item))
                .send()
                .await
                .map_err(ddb::sdk_err("recording index"))?;
        } else {
            self.client
                .delete_item()
                .table_name(&self.table)
                .set_key(Some(ddb::key(INDEX_PK, account_id)))
                .send()
                .await
                .map_err(ddb::sdk_err("recording unindex"))?;
        }
        Ok(())
    }
}

#[async_trait]
impl RecordingStore for DdbRecordingStore {
    async fn load(&self, account_id: &str) -> Result<Option<Versioned>, ApiError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(account_pk(account_id), PLANS_SK)))
            .consistent_read(true)
            .send()
            .await
            .map_err(ddb::sdk_err("recording load"))?;
        let Some(item) = out.item else {
            return Ok(None);
        };
        let raw = ddb::req_s(&item, "doc")?;
        let doc: AccountRecording = serde_json::from_str(&raw).map_err(ApiError::internal)?;
        Ok(Some(Versioned {
            doc,
            version: ddb::get_n(&item, "version").unwrap_or(0),
        }))
    }

    async fn save(
        &self,
        account_id: &str,
        doc: &AccountRecording,
        expected: Option<u64>,
        now: i64,
    ) -> Result<bool, ApiError> {
        let key = ddb::key(account_pk(account_id), PLANS_SK);
        let result = if doc.is_empty() {
            let mut req = self
                .client
                .delete_item()
                .table_name(&self.table)
                .set_key(Some(key));
            req = match expected {
                Some(v) => req
                    .condition_expression("version = :v")
                    .expression_attribute_values(":v", ddb::n(v)),
                None => req.condition_expression("attribute_not_exists(pk)"),
            };
            req.send().await.map(|_| ()).map_err(Failed::from_sdk)
        } else {
            let mut item = key;
            item.insert(
                "doc".into(),
                ddb::s(serde_json::to_string(doc).map_err(ApiError::internal)?),
            );
            item.insert("version".into(), ddb::n(expected.unwrap_or(0) + 1));
            item.insert("updatedAt".into(), ddb::n(now));
            let mut req = self
                .client
                .put_item()
                .table_name(&self.table)
                .set_item(Some(item));
            req = match expected {
                Some(v) => req
                    .condition_expression("version = :v")
                    .expression_attribute_values(":v", ddb::n(v)),
                None => req.condition_expression("attribute_not_exists(pk)"),
            };
            req.send().await.map(|_| ()).map_err(Failed::from_sdk)
        };
        match result {
            Ok(()) => {}
            Err(Failed::Conditional) => return Ok(false),
            Err(Failed::Other(e)) => {
                return Err(ApiError::internal(format!("recording save: {e}")));
            }
        }
        self.index(account_id, !doc.is_empty(), now).await?;
        Ok(true)
    }

    async fn accounts(&self, after: Option<&str>, limit: usize) -> Result<Vec<String>, ApiError> {
        let mut out = Vec::new();
        let mut start: Option<ddb::Item> = after.map(|a| ddb::key(INDEX_PK, a));
        while out.len() < limit {
            let page = self
                .client
                .query()
                .table_name(&self.table)
                .key_condition_expression("#pk = :pk")
                .expression_attribute_names("#pk", ddb::PK)
                .expression_attribute_values(":pk", ddb::s(INDEX_PK))
                .set_exclusive_start_key(start.take())
                .limit(i32::try_from(limit - out.len()).unwrap_or(i32::MAX))
                .send()
                .await
                .map_err(ddb::sdk_err("recording accounts"))?;
            out.extend(
                page.items()
                    .iter()
                    .filter_map(|i| ddb::get_s(i, ddb::SK).map(str::to_string)),
            );
            match page.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => break,
            }
        }
        Ok(out)
    }

    async fn ftps_account(&self, user: &str) -> Result<Option<String>, ApiError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(ftps_pk(user), FTPS_SK)))
            .consistent_read(true)
            .send()
            .await
            .map_err(ddb::sdk_err("recording ftps get"))?;
        Ok(out
            .item
            .and_then(|item| ddb::req_s(&item, "accountId").ok()))
    }

    async fn set_ftps(
        &self,
        user: &str,
        account_id: Option<&str>,
        now: i64,
    ) -> Result<(), ApiError> {
        let key = ddb::key(ftps_pk(user), FTPS_SK);
        match account_id {
            Some(account) => {
                let mut item = key;
                item.insert("accountId".into(), ddb::s(account));
                item.insert("updatedAt".into(), ddb::n(now));
                self.client
                    .put_item()
                    .table_name(&self.table)
                    .set_item(Some(item))
                    .send()
                    .await
                    .map_err(ddb::sdk_err("recording ftps put"))?;
            }
            None => {
                self.client
                    .delete_item()
                    .table_name(&self.table)
                    .set_key(Some(key))
                    .send()
                    .await
                    .map_err(ddb::sdk_err("recording ftps delete"))?;
            }
        }
        Ok(())
    }

    async fn queue_purge(
        &self,
        account_id: &str,
        prefixes: &[String],
        now: i64,
    ) -> Result<(), ApiError> {
        for _ in 0..4 {
            let out = self
                .client
                .get_item()
                .table_name(&self.table)
                .set_key(Some(ddb::key(PURGE_PK, account_id)))
                .consistent_read(true)
                .send()
                .await
                .map_err(ddb::sdk_err("recording purge get"))?;
            let current = out.item.as_ref().map(|i| read_job(account_id, i));
            let (had, version, queued_at) = match &current {
                Some(j) => (j.prefixes.clone(), Some(j.version), j.queued_at),
                None => (Vec::new(), None, now),
            };
            let job = PurgeJob {
                account_id: account_id.to_string(),
                prefixes: union(&had, prefixes),
                version: version.unwrap_or(0) + 1,
                queued_at,
            };
            if self.put_job(&job, version, now).await? {
                return Ok(());
            }
        }
        Err(ApiError::conflict())
    }

    async fn purges(&self, after: Option<&str>, limit: usize) -> Result<Vec<PurgeJob>, ApiError> {
        let mut out = Vec::new();
        let mut start: Option<ddb::Item> = after.map(|a| ddb::key(PURGE_PK, a));
        while out.len() < limit {
            let page = self
                .client
                .query()
                .table_name(&self.table)
                .key_condition_expression("#pk = :pk")
                .expression_attribute_names("#pk", ddb::PK)
                .expression_attribute_values(":pk", ddb::s(PURGE_PK))
                .set_exclusive_start_key(start.take())
                .limit(i32::try_from(limit - out.len()).unwrap_or(i32::MAX))
                .consistent_read(true)
                .send()
                .await
                .map_err(ddb::sdk_err("recording purges"))?;
            out.extend(
                page.items()
                    .iter()
                    .filter_map(|i| ddb::get_s(i, ddb::SK).map(|account| read_job(account, i))),
            );
            match page.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => break,
            }
        }
        Ok(out)
    }

    async fn set_purge(&self, job: &PurgeJob, left: &[String], now: i64) -> Result<bool, ApiError> {
        if !left.is_empty() {
            let next = PurgeJob {
                prefixes: left.to_vec(),
                version: job.version + 1,
                ..job.clone()
            };
            return self.put_job(&next, Some(job.version), now).await;
        }
        let done = self
            .client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(PURGE_PK, &job.account_id)))
            .condition_expression("version = :v")
            .expression_attribute_values(":v", ddb::n(job.version))
            .send()
            .await;
        match done.map_err(Failed::from_sdk) {
            Ok(_) => Ok(true),
            Err(Failed::Conditional) => Ok(false),
            Err(Failed::Other(e)) => Err(ApiError::internal(format!("recording purge done: {e}"))),
        }
    }
}

fn read_job(account_id: &str, item: &ddb::Item) -> PurgeJob {
    PurgeJob {
        account_id: account_id.to_string(),
        prefixes: ddb::get_list_s(item, "prefixes"),
        version: ddb::get_n(item, "version").unwrap_or(0),
        queued_at: ddb::get_n(item, "queuedAt").unwrap_or(0),
    }
}

impl DdbRecordingStore {
    /// Writes `job` if the stored one is still at `expected` (`None`: none).
    async fn put_job(
        &self,
        job: &PurgeJob,
        expected: Option<u64>,
        now: i64,
    ) -> Result<bool, ApiError> {
        let mut item = ddb::key(PURGE_PK, &job.account_id);
        item.insert("prefixes".into(), ddb::ss(&job.prefixes));
        item.insert("version".into(), ddb::n(job.version));
        item.insert("queuedAt".into(), ddb::n(job.queued_at));
        item.insert("updatedAt".into(), ddb::n(now));
        let mut req = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item));
        req = match expected {
            Some(v) => req
                .condition_expression("version = :v")
                .expression_attribute_values(":v", ddb::n(v)),
            None => req.condition_expression("attribute_not_exists(pk)"),
        };
        match req.send().await.map_err(Failed::from_sdk) {
            Ok(_) => Ok(true),
            Err(Failed::Conditional) => Ok(false),
            Err(Failed::Other(e)) => Err(ApiError::internal(format!("recording purge put: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plans::StoredCamera;

    pub(crate) async fn store_scenarios(store: &dyn RecordingStore) {
        let a = uuid::Uuid::now_v7().to_string();
        let b = uuid::Uuid::now_v7().to_string();
        assert_eq!(store.load(&a).await.unwrap(), None);
        let mut doc = AccountRecording::default();
        doc.cameras.push(StoredCamera::new("hub", "cam", "Porch"));
        assert!(store.save(&a, &doc, None, 1).await.unwrap());
        assert!(
            !store.save(&a, &doc, None, 1).await.unwrap(),
            "already stored"
        );
        let v = store.load(&a).await.unwrap().unwrap();
        assert_eq!((v.version, &v.doc), (1, &doc));
        doc.cameras[0].name = "Front".into();
        assert!(store.save(&a, &doc, Some(1), 2).await.unwrap());
        assert!(!store.save(&a, &doc, Some(1), 2).await.unwrap(), "stale");
        assert_eq!(store.load(&a).await.unwrap().unwrap().version, 2);
        assert!(store.save(&b, &doc, None, 3).await.unwrap());
        let mut all = store.accounts(None, 100).await.unwrap();
        all.retain(|x| x == &a || x == &b);
        assert_eq!(all.len(), 2);
        let first = all[0].clone();
        assert!(
            !store
                .accounts(Some(&first), 100)
                .await
                .unwrap()
                .contains(&first)
        );
        // An empty document is deleted, and leaves the index.
        assert!(
            store
                .save(&a, &AccountRecording::default(), Some(2), 4)
                .await
                .unwrap()
        );
        assert_eq!(store.load(&a).await.unwrap(), None);
        assert!(!store.accounts(None, 1000).await.unwrap().contains(&a));
        purge_scenarios(store, &a, &b).await;
    }

    async fn purge_scenarios(store: &dyn RecordingStore, a: &str, b: &str) {
        let p = |s: &str| s.to_string();
        let mine = |jobs: Vec<PurgeJob>| -> Vec<PurgeJob> {
            jobs.into_iter()
                .filter(|j| j.account_id == a || j.account_id == b)
                .collect()
        };
        store
            .queue_purge(a, &[p("r7/h1/c1/"), p("r30/h1/c1/")], 10)
            .await
            .unwrap();
        // Queued twice (a purge run again): each prefix once, first time kept.
        store
            .queue_purge(a, &[p("r30/h1/c1/"), p("r1/h1/c2/")], 11)
            .await
            .unwrap();
        store.queue_purge(b, &[p("r7/h2/c9/")], 12).await.unwrap();
        let jobs = mine(store.purges(None, 1000).await.unwrap());
        assert_eq!(jobs.len(), 2);
        let ja = jobs.iter().find(|j| j.account_id == a).unwrap().clone();
        assert_eq!(
            ja.prefixes,
            vec![p("r7/h1/c1/"), p("r30/h1/c1/"), p("r1/h1/c2/")]
        );
        assert_eq!(ja.queued_at, 10);
        // A pass that left one prefix.
        assert!(store.set_purge(&ja, &[p("r1/h1/c2/")], 13).await.unwrap());
        assert!(
            !store.set_purge(&ja, &[], 13).await.unwrap(),
            "stale: read again"
        );
        let ja = mine(store.purges(None, 1000).await.unwrap())
            .into_iter()
            .find(|j| j.account_id == a)
            .unwrap();
        assert_eq!(ja.prefixes, vec![p("r1/h1/c2/")]);
        // Queued again between a pass's read and its write: kept.
        store.queue_purge(a, &[p("r3/h1/c3/")], 14).await.unwrap();
        assert!(!store.set_purge(&ja, &[], 15).await.unwrap());
        let ja = mine(store.purges(None, 1000).await.unwrap())
            .into_iter()
            .find(|j| j.account_id == a)
            .unwrap();
        assert_eq!(ja.prefixes, vec![p("r1/h1/c2/"), p("r3/h1/c3/")]);
        // Done: forgotten.
        assert!(store.set_purge(&ja, &[], 16).await.unwrap());
        let jobs = mine(store.purges(None, 1000).await.unwrap());
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].account_id, b);
        let jb = jobs[0].clone();
        assert!(store.set_purge(&jb, &[], 17).await.unwrap());
        assert!(mine(store.purges(None, 1000).await.unwrap()).is_empty());
    }

    #[tokio::test]
    async fn memory_store() {
        store_scenarios(&MemoryRecordingStore::default()).await;
    }

    #[tokio::test]
    #[ignore = "needs DynamoDB Local (make test-integration)"]
    async fn ddb_store() {
        let (client, tables) = camstead_aws::ddb::testing::isolated_tables().await;
        store_scenarios(&DdbRecordingStore::new(client.clone(), tables.hubs.clone())).await;
        ddb::drop_tables(&client, &tables).await;
    }
}
