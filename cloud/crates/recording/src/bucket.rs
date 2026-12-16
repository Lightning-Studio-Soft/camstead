//! The recordings bucket as the sweep sees it: delete everything under a
//! prefix. R2 (and any S3 API, e.g. the local QA server) through the AWS
//! SDK; in memory for tests.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use async_trait::async_trait;
use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region, RequestChecksumCalculation};
use aws_sdk_s3::types::{Delete, ObjectIdentifier};
use camstead_platform::error::ApiError;

#[async_trait]
pub trait RecordingBucket: Send + Sync {
    /// Deletes every object whose key starts with `prefix`; how many.
    async fn delete_prefix(&self, prefix: &str) -> Result<usize, ApiError>;

    /// The bytes stored under `prefix`, by the folder right after it (a
    /// stream prefix's `<date>`): the bundle's storage (ADR 0118).
    async fn usage(&self, prefix: &str) -> Result<BTreeMap<String, u64>, ApiError>;
}

/// The folder right after `prefix` in `key` (`""` for a key right in it).
fn folder<'a>(prefix: &str, key: &'a str) -> &'a str {
    let rest = key.strip_prefix(prefix).unwrap_or(key);
    rest.split_once('/').map(|(f, _)| f).unwrap_or("")
}

/// The most keys one S3 `DeleteObjects` takes (and one listing returns).
pub const BATCH: usize = 1000;

/// What [`delete_all`] needs from a bucket: S3's list, `DeleteObjects` and
/// `DeleteObject`.
#[async_trait]
pub trait ObjectApi: Send + Sync {
    /// The first keys (at most `max`) starting with `prefix`, in order.
    async fn list(&self, prefix: &str, max: usize) -> Result<Vec<String>, ApiError>;

    /// Deletes `keys` (at most [`BATCH`]) in one request; the keys it
    /// couldn't delete. `Err`: the request failed as a whole.
    async fn delete_batch(&self, keys: &[String]) -> Result<Vec<String>, ApiError>;

    async fn delete_one(&self, key: &str) -> Result<(), ApiError>;
}

/// Deletes every object whose key starts with `prefix`, [`BATCH`] keys at
/// a time; how many. Lists from the start each time (what's deleted is
/// gone, so no continuation token goes stale). A key the batch couldn't
/// delete is tried once on its own (some S3 servers don't take batches);
/// if that fails too the call fails, the rest of the prefix stays, and the
/// caller tries again later (deleting is idempotent).
pub async fn delete_all(api: &dyn ObjectApi, prefix: &str) -> Result<usize, ApiError> {
    let mut deleted = 0;
    loop {
        let keys = api.list(prefix, BATCH).await?;
        if keys.is_empty() {
            return Ok(deleted);
        }
        // A listing never leaves the prefix; checked anyway, so a server
        // that ignored `prefix` can't make us delete anything else.
        if keys.iter().any(|k| !k.starts_with(prefix)) {
            return Err(ApiError::provider("bucket list: a key outside the prefix"));
        }
        let left = match api.delete_batch(&keys).await {
            Ok(failed) => failed,
            Err(e) => {
                tracing::info!(error = %e.message, "bucket batch delete failed; one key at a time");
                keys.clone()
            }
        };
        for k in &left {
            api.delete_one(k).await?;
        }
        deleted += keys.len();
    }
}

/// An S3 API bucket (R2: endpoint `https://<account>.r2.cloudflarestorage.com`,
/// region `auto`).
pub struct S3Bucket {
    client: aws_sdk_s3::Client,
    bucket: String,
    /// This cloud's folder in a shared bucket (`R2Config::root`).
    root: String,
}

impl S3Bucket {
    pub fn new(endpoint: &str, region: &str, bucket: &str, key: &str, secret: &str) -> Self {
        let conf = aws_sdk_s3::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new(region.to_string()))
            .endpoint_url(endpoint)
            .force_path_style(true)
            .credentials_provider(Credentials::new(key, secret, None, None, "recording"))
            // Checksums only where S3 requires them (R2 and small S3
            // servers don't take every new default).
            .request_checksum_calculation(RequestChecksumCalculation::WhenRequired)
            .build();
        Self {
            client: aws_sdk_s3::Client::from_conf(conf),
            bucket: bucket.to_string(),
            root: String::new(),
        }
    }

    /// Keys under `root` (`"dev/"`): what the sweep deletes is `root + prefix`.
    pub fn with_root(mut self, root: &str) -> Self {
        self.root = root.to_string();
        self
    }
}

#[async_trait]
impl ObjectApi for S3Bucket {
    async fn list(&self, prefix: &str, max: usize) -> Result<Vec<String>, ApiError> {
        let page = self
            .client
            .list_objects_v2()
            .bucket(&self.bucket)
            .prefix(prefix)
            .max_keys(i32::try_from(max.min(BATCH)).unwrap_or(1000))
            .send()
            .await
            .map_err(|e| ApiError::provider(format!("bucket list: {e:?}")))?;
        Ok(page
            .contents()
            .iter()
            .filter_map(|o| o.key().map(str::to_string))
            .collect())
    }

    async fn delete_batch(&self, keys: &[String]) -> Result<Vec<String>, ApiError> {
        let ids: Vec<ObjectIdentifier> = keys
            .iter()
            .filter_map(|k| ObjectIdentifier::builder().key(k).build().ok())
            .collect();
        let batch = Delete::builder()
            .set_objects(Some(ids))
            .quiet(true)
            .build()
            .map_err(ApiError::internal)?;
        let out = self
            .client
            .delete_objects()
            .bucket(&self.bucket)
            .delete(batch)
            .send()
            .await
            .map_err(|e| ApiError::provider(format!("bucket delete batch: {e:?}")))?;
        Ok(out
            .errors()
            .iter()
            .filter_map(|e| e.key().map(str::to_string))
            .collect())
    }

    async fn delete_one(&self, key: &str) -> Result<(), ApiError> {
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(|e| ApiError::provider(format!("bucket delete: {e:?}")))?;
        Ok(())
    }
}

#[async_trait]
impl RecordingBucket for S3Bucket {
    async fn delete_prefix(&self, prefix: &str) -> Result<usize, ApiError> {
        delete_all(self, &format!("{}{prefix}", self.root)).await
    }

    async fn usage(&self, prefix: &str) -> Result<BTreeMap<String, u64>, ApiError> {
        let full = format!("{}{prefix}", self.root);
        let mut out = BTreeMap::new();
        let mut token: Option<String> = None;
        loop {
            let page = self
                .client
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(&full)
                .max_keys(1000)
                .set_continuation_token(token.take())
                .send()
                .await
                .map_err(|e| ApiError::provider(format!("bucket list: {e:?}")))?;
            for o in page.contents() {
                if let Some(k) = o.key() {
                    let bytes = u64::try_from(o.size().unwrap_or(0)).unwrap_or(0);
                    *out.entry(folder(&full, k).to_string()).or_insert(0) += bytes;
                }
            }
            match page.next_continuation_token() {
                Some(t) if page.is_truncated() == Some(true) => token = Some(t.to_string()),
                _ => return Ok(out),
            }
        }
    }
}

/// In memory (tests, the local server): the keys there are, and their
/// sizes. Deletes through [`delete_all`] like the S3 bucket, listing at
/// most `page` keys at a time (default [`BATCH`]), with failures tests can
/// ask for.
pub struct MemoryBucket {
    keys: Mutex<BTreeSet<String>>,
    sizes: Mutex<BTreeMap<String, u64>>,
    page: usize,
    /// Keys whose deletion fails, how many more tries (batch and single).
    failing: Mutex<BTreeMap<String, u32>>,
    /// `DeleteObjects` fails as a whole (servers without it).
    no_batch: bool,
    /// How many keys each `DeleteObjects` carried.
    batches: Mutex<Vec<usize>>,
}

impl Default for MemoryBucket {
    fn default() -> Self {
        Self::with_page(BATCH)
    }
}

impl MemoryBucket {
    /// Listings return at most `page` keys.
    pub fn with_page(page: usize) -> Self {
        Self {
            keys: Mutex::default(),
            sizes: Mutex::default(),
            page: page.clamp(1, BATCH),
            failing: Mutex::default(),
            no_batch: false,
            batches: Mutex::default(),
        }
    }

    /// `DeleteObjects` fails as a whole: every key goes one at a time.
    pub fn without_batches(mut self) -> Self {
        self.no_batch = true;
        self
    }

    pub fn put(&self, key: &str) {
        self.keys.lock().expect("poisoned").insert(key.to_string());
    }

    pub fn put_sized(&self, key: &str, bytes: u64) {
        self.put(key);
        self.sizes
            .lock()
            .expect("poisoned")
            .insert(key.to_string(), bytes);
    }

    pub fn keys(&self) -> Vec<String> {
        self.keys
            .lock()
            .expect("poisoned")
            .iter()
            .cloned()
            .collect()
    }

    /// Deleting `key` fails the next `times` tries.
    pub fn fail(&self, key: &str, times: u32) {
        self.failing
            .lock()
            .expect("poisoned")
            .insert(key.to_string(), times);
    }

    /// How many keys each batch delete carried, in order.
    pub fn batches(&self) -> Vec<usize> {
        self.batches.lock().expect("poisoned").clone()
    }

    /// Whether deleting `key` fails this time (counting the try).
    fn fails(&self, key: &str) -> Result<bool, ApiError> {
        let mut failing = self
            .failing
            .lock()
            .map_err(|_| ApiError::internal("bucket lock"))?;
        match failing.get_mut(key) {
            Some(n) if *n > 0 => {
                *n -= 1;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn remove(&self, key: &str) -> Result<(), ApiError> {
        self.keys
            .lock()
            .map_err(|_| ApiError::internal("bucket lock"))?
            .remove(key);
        self.sizes
            .lock()
            .map_err(|_| ApiError::internal("bucket lock"))?
            .remove(key);
        Ok(())
    }
}

#[async_trait]
impl ObjectApi for MemoryBucket {
    async fn list(&self, prefix: &str, max: usize) -> Result<Vec<String>, ApiError> {
        let keys = self
            .keys
            .lock()
            .map_err(|_| ApiError::internal("bucket lock"))?;
        Ok(keys
            .range(prefix.to_string()..)
            .take_while(|k| k.starts_with(prefix))
            .take(max.min(self.page))
            .cloned()
            .collect())
    }

    async fn delete_batch(&self, keys: &[String]) -> Result<Vec<String>, ApiError> {
        if keys.len() > BATCH {
            return Err(ApiError::provider("bucket delete batch: over 1000 keys"));
        }
        self.batches
            .lock()
            .map_err(|_| ApiError::internal("bucket lock"))?
            .push(keys.len());
        if self.no_batch {
            return Err(ApiError::provider("bucket delete batch: not supported"));
        }
        let mut failed = Vec::new();
        for k in keys {
            if self.fails(k)? {
                failed.push(k.clone());
            } else {
                self.remove(k)?;
            }
        }
        Ok(failed)
    }

    async fn delete_one(&self, key: &str) -> Result<(), ApiError> {
        if self.fails(key)? {
            return Err(ApiError::provider("bucket delete: failed"));
        }
        self.remove(key)
    }
}

#[async_trait]
impl RecordingBucket for MemoryBucket {
    async fn delete_prefix(&self, prefix: &str) -> Result<usize, ApiError> {
        delete_all(self, prefix).await
    }

    async fn usage(&self, prefix: &str) -> Result<BTreeMap<String, u64>, ApiError> {
        let keys = self
            .keys
            .lock()
            .map_err(|_| ApiError::internal("bucket lock"))?;
        let sizes = self
            .sizes
            .lock()
            .map_err(|_| ApiError::internal("bucket lock"))?;
        let mut out = BTreeMap::new();
        for k in keys.iter().filter(|k| k.starts_with(prefix)) {
            *out.entry(folder(prefix, k).to_string()).or_insert(0) +=
                sizes.get(k).copied().unwrap_or(0);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(bucket: &MemoryBucket, prefix: &str, n: usize) {
        for i in 0..n {
            bucket.put(&format!("{prefix}2026-12-05/{i:05}_1000_e_x.mp4"));
        }
    }

    #[tokio::test]
    async fn many_objects_go_in_batches_of_at_most_1000() {
        let bucket = MemoryBucket::default();
        fill(&bucket, "r30/h1/c1/main/", 2500);
        fill(&bucket, "r30/h1/c10/main/", 3);
        let n = bucket.delete_prefix("r30/h1/c1/").await.unwrap();
        assert_eq!(n, 2500);
        assert_eq!(bucket.batches(), vec![1000, 1000, 500]);
        assert_eq!(bucket.keys().len(), 3, "c10 isn't under c1/");
        assert!(bucket.keys().iter().all(|k| k.starts_with("r30/h1/c10/")));
    }

    #[tokio::test]
    async fn short_pages_still_reach_every_object() {
        let bucket = MemoryBucket::with_page(7);
        fill(&bucket, "r7/h/c/sub/", 50);
        assert_eq!(bucket.delete_prefix("r7/h/c/").await.unwrap(), 50);
        assert!(bucket.keys().is_empty());
        assert!(bucket.batches().iter().all(|&b| b <= 7));
    }

    #[tokio::test]
    async fn a_key_the_batch_missed_is_tried_alone_and_a_stuck_one_fails_the_call() {
        let bucket = MemoryBucket::default();
        fill(&bucket, "r1/h/c/main/", 10);
        let keys = bucket.keys();
        // Missed by the batch, deleted alone.
        bucket.fail(&keys[2], 1);
        // Missed by the batch and alone: the call fails, the rest is gone.
        bucket.fail(&keys[5], 2);
        assert!(bucket.delete_prefix("r1/h/c/").await.is_err());
        assert_eq!(bucket.keys(), vec![keys[5].clone()]);
        // Tried again later: done.
        assert_eq!(bucket.delete_prefix("r1/h/c/").await.unwrap(), 1);
        assert!(bucket.keys().is_empty());
    }

    #[tokio::test]
    async fn servers_without_batches_delete_one_at_a_time() {
        let bucket = MemoryBucket::default().without_batches();
        fill(&bucket, "r1/h/c/main/", 1200);
        assert_eq!(bucket.delete_prefix("r1/h/c/").await.unwrap(), 1200);
        assert!(bucket.keys().is_empty());
    }
}
