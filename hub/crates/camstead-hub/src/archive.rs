//! Clip storage targets (research §8, phase 2; `contracts/hub-api.md` →
//! Storage target). The hub always records to its own disk. A background
//! task copies each finished clip and its thumbnail to the owner's NAS folder
//! or S3-compatible bucket, then drops the hub's video `hub_days` later
//! (thumbnails stay: they're small and keep History fast). Playback, trims
//! and deletes find a clip wherever it is. Each copy remembers its target, so
//! switching targets never strands a clip.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use camstead_core::api::{ClipTarget, StorageTarget, TargetStatus, WhenFull};
use camstead_core::clock::Clock;
use camstead_store::{ClipRecord, Store};
use chrono::{DateTime, Datelike, Utc};
use futures::StreamExt;
use object_store::aws::AmazonS3Builder;
use object_store::local::LocalFileSystem;
use object_store::path::Path as Key;
use object_store::prefix::PrefixStore;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::recorder::Recorder;

pub(crate) const SETTINGS_KEY: &str = "storage_target";
/// How often the copier looks for finished clips.
const TICK: Duration = Duration::from_secs(30);
/// Clips copied per tick.
const BATCH: u32 = 20;

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("{0}")]
    Invalid(String),
    /// The target didn't accept a test file (wrong path, key or bucket).
    #[error("{0}")]
    Unreachable(String),
    #[error("clip not found")]
    NotFound,
    #[error("{0}")]
    Store(#[from] camstead_store::StoreError),
}

/// What is saved besides the target itself (which lives in `clip_targets`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    target_id: Option<String>,
    retention_days: u32,
    hub_days: u32,
    #[serde(default)]
    when_full: WhenFull,
    #[serde(default = "default_keep_free")]
    keep_free_percent: u8,
}

fn default_keep_free() -> u8 {
    StorageTarget::default().keep_free_percent
}

impl Default for Settings {
    fn default() -> Self {
        let d = StorageTarget::default();
        Self {
            target_id: None,
            retention_days: d.retention_days,
            hub_days: d.hub_days,
            when_full: d.when_full,
            keep_free_percent: d.keep_free_percent,
        }
    }
}

#[derive(Default)]
struct Progress {
    last_copy_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
}

pub struct Archive {
    store: Arc<Store>,
    clock: Arc<dyn Clock>,
    recorder: Arc<Recorder>,
    opened: Mutex<HashMap<String, Arc<dyn ObjectStore>>>,
    progress: Mutex<Progress>,
    /// One copy pass at a time.
    pass: tokio::sync::Mutex<()>,
}

/// Where a target is, without credentials (one id per place).
fn place(target: &ClipTarget) -> String {
    match target {
        ClipTarget::Hub => "hub".into(),
        ClipTarget::Folder { path } => format!("folder:{path}"),
        ClipTarget::S3 {
            endpoint, bucket, prefix, ..
        } => format!("s3:{endpoint}/{bucket}/{prefix}"),
    }
}

/// `camstead/<camera>/<yyyy>/<mm>/<dd>/<clip>.mp4` (and `.jpg`).
fn key(clip: &ClipRecord, ext: &str) -> Key {
    key_of(&clip.camera_id, clip.started_at, &clip.id, ext)
}

fn key_of(camera_id: &str, started_at: DateTime<Utc>, clip_id: &str, ext: &str) -> Key {
    Key::from(format!(
        "camstead/{camera_id}/{:04}/{:02}/{:02}/{clip_id}.{ext}",
        started_at.year(),
        started_at.month(),
        started_at.day(),
    ))
}

/// Opens a target (no network yet).
pub fn open(target: &ClipTarget) -> Result<Arc<dyn ObjectStore>, ArchiveError> {
    match target {
        ClipTarget::Hub => Err(ArchiveError::Invalid("the hub is not a copy target".into())),
        ClipTarget::Folder { path } => {
            let dir = std::path::Path::new(path);
            if !dir.is_absolute() {
                return Err(ArchiveError::Invalid("use a full folder path".into()));
            }
            if !dir.is_dir() {
                return Err(ArchiveError::Unreachable(format!("{path} is not a folder on the hub")));
            }
            let fs = LocalFileSystem::new_with_prefix(dir).map_err(|e| ArchiveError::Unreachable(e.to_string()))?;
            Ok(Arc::new(fs))
        }
        ClipTarget::S3 {
            endpoint,
            region,
            bucket,
            prefix,
            access_key_id,
            secret_access_key,
            ..
        } => {
            let mut b = AmazonS3Builder::new()
                .with_client_options(crate::http::s3_client_options())
                .with_region(region)
                .with_bucket_name(bucket)
                .with_access_key_id(access_key_id)
                .with_secret_access_key(secret_access_key.as_deref().unwrap_or_default())
                .with_virtual_hosted_style_request(false);
            if !endpoint.is_empty() {
                b = b.with_endpoint(endpoint).with_allow_http(endpoint.starts_with("http://"));
            }
            let s3 = b.build().map_err(|e| ArchiveError::Invalid(e.to_string()))?;
            let prefix = prefix.trim_matches('/');
            Ok(if prefix.is_empty() {
                Arc::new(s3)
            } else {
                Arc::new(PrefixStore::new(s3, prefix))
            })
        }
    }
}

/// Write, read back and delete a small file: the target works with these
/// settings (path or bucket, credentials, permissions).
pub async fn probe(target: &dyn ObjectStore) -> Result<(), ArchiveError> {
    let k = Key::from(format!("camstead/.probe-{}", camstead_core::ids::new_id()));
    let body = Bytes::from_static(b"camstead");
    let unreachable = |e: object_store::Error| ArchiveError::Unreachable(short(&e));
    target.put(&k, PutPayload::from(body.clone())).await.map_err(unreachable)?;
    let back = target.get(&k).await.map_err(unreachable)?.bytes().await.map_err(unreachable)?;
    target.delete(&k).await.map_err(unreachable)?;
    if back != body {
        return Err(ArchiveError::Unreachable("the test file came back different".into()));
    }
    Ok(())
}

/// One line, never a credential (object_store errors name paths and codes).
fn short(e: &object_store::Error) -> String {
    let s = e.to_string();
    let line = s.lines().next().unwrap_or_default();
    line.chars().take(200).collect()
}

/// Whether the hub still has a clip's video.
fn on_hub(recorder: &Recorder, id: &str) -> bool {
    recorder.clip_path(id).exists()
}

impl Archive {
    pub fn new(store: Arc<Store>, clock: Arc<dyn Clock>, recorder: Arc<Recorder>) -> Arc<Self> {
        let archive = Arc::new(Self {
            store,
            clock,
            recorder,
            opened: Mutex::default(),
            progress: Mutex::default(),
            pass: tokio::sync::Mutex::new(()),
        });
        archive.recorder.set_retention_days(i64::from(archive.settings().retention_days));
        archive
    }

    fn settings(&self) -> Settings {
        self.store
            .meta(SETTINGS_KEY)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    /// A saved target with its credentials.
    fn saved(&self, id: &str) -> Option<ClipTarget> {
        let config = self.store.clip_target(id).ok().flatten()?;
        serde_json::from_str::<SavedTarget>(&config).ok().map(|s| s.0)
    }

    fn target_store(&self, id: &str) -> Result<Arc<dyn ObjectStore>, ArchiveError> {
        if let Some(s) = self.opened.lock().expect("poisoned").get(id) {
            return Ok(Arc::clone(s));
        }
        let target = self
            .saved(id)
            .ok_or_else(|| ArchiveError::Invalid("unknown storage target".into()))?;
        let s = open(&target)?;
        self.opened.lock().expect("poisoned").insert(id.to_string(), Arc::clone(&s));
        Ok(s)
    }

    /// `GET /v1/storage/target`: credentials left out, status filled in.
    pub fn get(&self) -> StorageTarget {
        let s = self.settings();
        let target = s
            .target_id
            .as_deref()
            .and_then(|id| self.saved(id))
            .map(redact)
            .unwrap_or(ClipTarget::Hub);
        let status = s.target_id.as_deref().map(|id| {
            let (pending, copied) = self.store.copy_counts(id).unwrap_or_default();
            let p = self.progress.lock().expect("poisoned");
            TargetStatus {
                pending,
                copied,
                last_copy_at: p.last_copy_at,
                last_error: p.last_error.clone(),
            }
        });
        StorageTarget {
            target,
            retention_days: s.retention_days,
            hub_days: s.hub_days,
            when_full: s.when_full,
            keep_free_percent: s.keep_free_percent,
            status,
        }
    }

    /// What to do when the hub's disk is nearly full (`crate::disk`).
    pub fn disk_policy(&self) -> crate::disk::Policy {
        let s = self.settings();
        crate::disk::Policy {
            when_full: s.when_full,
            keep_free_percent: s.keep_free_percent,
        }
    }

    /// `PUT /v1/storage/target`: check it, then save it. A target that
    /// doesn't take a test file isn't saved.
    pub async fn set(&self, req: StorageTarget) -> Result<StorageTarget, ArchiveError> {
        if !(1..=3650).contains(&req.retention_days) {
            return Err(ArchiveError::Invalid("keep clips 1 to 3650 days".into()));
        }
        if req.hub_days > 365 {
            return Err(ArchiveError::Invalid("keep hub copies at most 365 days".into()));
        }
        if !(1..=50).contains(&req.keep_free_percent) {
            return Err(ArchiveError::Invalid("keep 1 to 50 % of the disk free".into()));
        }
        let mut settings = self.settings();
        settings.retention_days = req.retention_days;
        settings.hub_days = req.hub_days;
        settings.when_full = req.when_full;
        settings.keep_free_percent = req.keep_free_percent;
        settings.target_id = match req.target {
            ClipTarget::Hub => None,
            target => {
                let target = self.with_saved_secret(target)?;
                let place = place(&target);
                let s = open(&target)?;
                probe(s.as_ref()).await?;
                let config = serde_json::to_string(&SavedTarget(target)).map_err(|e| ArchiveError::Invalid(e.to_string()))?;
                let id = self
                    .store
                    .save_clip_target(&place, &config, &camstead_core::ids::new_id(), &self.clock.now())?;
                self.opened.lock().expect("poisoned").insert(id.clone(), s);
                Some(id)
            }
        };
        let json = serde_json::to_string(&settings).map_err(|e| ArchiveError::Invalid(e.to_string()))?;
        self.store.set_meta(SETTINGS_KEY, &json)?;
        let _ = self.store.prune_clip_targets(settings.target_id.as_deref().unwrap_or(""));
        self.recorder.set_retention_days(i64::from(settings.retention_days));
        *self.progress.lock().expect("poisoned") = Progress::default();
        info!(target = %place_of(&settings, self), retention = settings.retention_days, hub_days = settings.hub_days, "storage target saved");
        Ok(self.get())
    }

    /// Validates fields and fills a left-out S3 secret from the saved one at
    /// the same place.
    fn with_saved_secret(&self, target: ClipTarget) -> Result<ClipTarget, ArchiveError> {
        match target {
            ClipTarget::Hub => Ok(ClipTarget::Hub),
            ClipTarget::Folder { path } => {
                let path = path.trim().trim_end_matches('/').to_string();
                if path.is_empty() {
                    return Err(ArchiveError::Invalid("choose a folder".into()));
                }
                Ok(ClipTarget::Folder { path })
            }
            ClipTarget::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                secret_access_key,
                ..
            } => {
                let endpoint = endpoint.trim().trim_end_matches('/').to_string();
                if !endpoint.is_empty() && !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
                    return Err(ArchiveError::Invalid("the endpoint is an http(s) URL".into()));
                }
                let (region, bucket, access_key_id) = (region.trim(), bucket.trim(), access_key_id.trim());
                if bucket.is_empty() || access_key_id.is_empty() {
                    return Err(ArchiveError::Invalid("bucket and access key are required".into()));
                }
                let mut t = ClipTarget::S3 {
                    endpoint,
                    region: if region.is_empty() { "us-east-1".into() } else { region.into() },
                    bucket: bucket.into(),
                    prefix: prefix.trim().trim_matches('/').into(),
                    access_key_id: access_key_id.into(),
                    secret_access_key: secret_access_key.filter(|s| !s.is_empty()),
                    has_secret: false,
                };
                if let ClipTarget::S3 {
                    secret_access_key: secret @ None,
                    access_key_id: key,
                    ..
                } = &mut t
                {
                    *secret = self.saved_secret_for(key);
                }
                match &t {
                    ClipTarget::S3 {
                        secret_access_key: None, ..
                    } => Err(ArchiveError::Invalid("the secret key is required".into())),
                    _ => Ok(t),
                }
            }
        }
    }

    /// The secret saved with the current target, if it uses `access_key_id`.
    fn saved_secret_for(&self, access_key_id: &str) -> Option<String> {
        let id = self.settings().target_id?;
        match self.saved(&id)? {
            ClipTarget::S3 {
                access_key_id: key,
                secret_access_key,
                ..
            } if key == access_key_id => secret_access_key,
            _ => None,
        }
    }

    /// Copy finished clips, then drop hub videos that have been on the
    /// target for `hub_days`.
    pub async fn run_once(&self) {
        let _pass = self.pass.lock().await;
        self.remove_deleted().await;
        let settings = self.settings();
        let Some(target_id) = settings.target_id else { return };
        let target = match self.target_store(&target_id) {
            Ok(t) => t,
            Err(e) => {
                self.progress.lock().expect("poisoned").last_error = Some(e.to_string());
                return;
            }
        };
        for clip in self.store.clips_to_copy(BATCH).unwrap_or_default() {
            match self.copy(target.as_ref(), &clip).await {
                Ok(()) => {
                    let now = self.clock.now();
                    let _ = self.store.set_clip_copied(&clip.id, &target_id, &now);
                    *self.progress.lock().expect("poisoned") = Progress {
                        last_copy_at: Some(now),
                        last_error: None,
                    };
                }
                Err(e) => {
                    warn!(clip = clip.id, "copying clip: {e}");
                    self.progress.lock().expect("poisoned").last_error = Some(e);
                    break;
                }
            }
        }
        let cutoff = self.clock.now() - chrono::Duration::days(i64::from(settings.hub_days));
        for id in self.store.hub_files_to_drop(&cutoff).unwrap_or_default() {
            let _ = tokio::fs::remove_file(self.recorder.clip_path(&id)).await;
            let _ = self.store.set_clip_on_hub(&id, false);
        }
    }

    async fn copy(&self, target: &dyn ObjectStore, clip: &ClipRecord) -> Result<(), String> {
        let video = tokio::fs::read(self.recorder.clip_path(&clip.id))
            .await
            .map_err(|e| format!("reading the clip: {e}"))?;
        target
            .put(&key(clip, "mp4"), PutPayload::from(video))
            .await
            .map_err(|e| short(&e))?;
        if let Ok(thumb) = tokio::fs::read(self.recorder.thumb_path(&clip.id)).await {
            target
                .put(&key(clip, "jpg"), PutPayload::from(thumb))
                .await
                .map_err(|e| short(&e))?;
        }
        Ok(())
    }

    /// Where to read a clip's video from when the hub no longer has it:
    /// (target, key, size).
    pub async fn locate(&self, clip_id: &str) -> Result<(Arc<dyn ObjectStore>, Key, u64), ArchiveError> {
        let clip = self.store.clip(clip_id)?.ok_or(ArchiveError::NotFound)?;
        let copy = self.store.clip_copy(clip_id)?.ok_or(ArchiveError::NotFound)?;
        let target = self.target_store(&copy.target_id)?;
        let k = key(&clip, "mp4");
        let meta = target.head(&k).await.map_err(|e| match e {
            object_store::Error::NotFound { .. } => ArchiveError::NotFound,
            e => ArchiveError::Unreachable(short(&e)),
        })?;
        Ok((target, k, meta.size))
    }

    /// A byte range of a clip on its target, as a stream.
    /// `size` is the object's length: a range covering all of it is a plain
    /// read (some servers answer a full range with 200, which object_store
    /// refuses as "non-partial").
    pub async fn read(
        target: &dyn ObjectStore,
        k: &Key,
        range: Range<u64>,
        size: u64,
    ) -> Result<futures::stream::BoxStream<'static, Result<Bytes, std::io::Error>>, ArchiveError> {
        let unreachable = |e: object_store::Error| ArchiveError::Unreachable(short(&e));
        let whole = range.start == 0 && range.end >= size;
        if whole {
            let got = target.get(k).await.map_err(unreachable)?;
            return Ok(got.into_stream().map(|r| r.map_err(std::io::Error::other)).boxed());
        }
        let opts = object_store::GetOptions {
            range: Some(object_store::GetRange::Bounded(range.clone())),
            ..Default::default()
        };
        match target.get_opts(k, opts).await {
            Ok(got) => Ok(got.into_stream().map(|r| r.map_err(std::io::Error::other)).boxed()),
            // Some servers ignore Range (rclone's S3 server): read it all and
            // cut (clips are at most a few tens of MB).
            Err(_) => {
                let all = target.get(k).await.map_err(unreachable)?.bytes().await.map_err(unreachable)?;
                // Not `as usize`: on 32-bit phones that truncates a range past 4 GiB.
                let at = |v: u64| usize::try_from(v).unwrap_or(usize::MAX).min(all.len());
                let b = at(range.end);
                let part = all.slice(at(range.start).min(b)..b);
                Ok(futures::stream::once(async move { Ok(part) }).boxed())
            }
        }
    }

    /// Bring a clip's video back to the hub (before a trim).
    pub async fn restore(&self, clip_id: &str) -> Result<(), ArchiveError> {
        if on_hub(&self.recorder, clip_id) {
            return Ok(());
        }
        let (target, k, _) = self.locate(clip_id).await?;
        let bytes = target
            .get(&k)
            .await
            .map_err(|e| ArchiveError::Unreachable(short(&e)))?
            .bytes()
            .await
            .map_err(|e| ArchiveError::Unreachable(short(&e)))?;
        let path = self.recorder.clip_path(clip_id);
        let tmp = path.with_extension("restore");
        tokio::fs::write(&tmp, &bytes)
            .await
            .map_err(|e| ArchiveError::Unreachable(e.to_string()))?;
        tokio::fs::rename(&tmp, &path)
            .await
            .map_err(|e| ArchiveError::Unreachable(e.to_string()))?;
        self.store.set_clip_on_hub(clip_id, true)?;
        Ok(())
    }

    /// The clip changed on the hub (trimmed in place): copy it again.
    pub fn changed(&self, clip_id: &str) {
        let _ = self.store.forget_clip_copy(clip_id);
    }

    /// Remove the copies of deleted clips from their targets (any target,
    /// not only the current one). Unreachable targets are retried later.
    async fn remove_deleted(&self) {
        for d in self.store.copy_deletions(BATCH).unwrap_or_default() {
            let (clip_id, target_id) = (d.clip_id, d.target_id);
            let (camera_id, started_at) = (d.camera_id, d.started_at);
            if self.saved(&target_id).is_none() {
                // No such target any more: nothing to reach.
                let _ = self.store.copy_deleted(&clip_id);
                continue;
            }
            // Not mounted or not reachable now: retried next pass.
            let Ok(target) = self.target_store(&target_id) else { continue };
            let mut done = true;
            for ext in ["mp4", "jpg"] {
                match target.delete(&key_of(&camera_id, started_at, &clip_id, ext)).await {
                    Ok(()) | Err(object_store::Error::NotFound { .. }) => {}
                    Err(e) => {
                        warn!(clip = clip_id, "removing a deleted clip's copy: {}", short(&e));
                        done = false;
                    }
                }
            }
            if done {
                let _ = self.store.copy_deleted(&clip_id);
            }
        }
    }
}

/// A target as saved: with its credentials.
#[derive(Serialize, Deserialize)]
struct SavedTarget(#[serde(with = "saved_target")] ClipTarget);

/// `ClipTarget` skips the secret when serializing (it never goes to the
/// app); the saved copy must keep it.
mod saved_target {
    use camstead_core::api::ClipTarget;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase")]
    enum Saved {
        Folder {
            path: String,
        },
        #[serde(rename_all = "camelCase")]
        S3 {
            endpoint: String,
            region: String,
            bucket: String,
            prefix: String,
            access_key_id: String,
            secret_access_key: Option<String>,
        },
    }

    pub fn serialize<S: Serializer>(t: &ClipTarget, s: S) -> Result<S::Ok, S::Error> {
        match t.clone() {
            ClipTarget::Hub => Err(serde::ser::Error::custom("the hub is not saved")),
            ClipTarget::Folder { path } => Saved::Folder { path }.serialize(s),
            ClipTarget::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                secret_access_key,
                ..
            } => Saved::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                secret_access_key,
            }
            .serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ClipTarget, D::Error> {
        Ok(match Saved::deserialize(d)? {
            Saved::Folder { path } => ClipTarget::Folder { path },
            Saved::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                secret_access_key,
            } => ClipTarget::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                has_secret: secret_access_key.is_some(),
                secret_access_key,
            },
        })
    }
}

/// The target as the app sees it: no secret, `hasSecret` instead.
fn redact(t: ClipTarget) -> ClipTarget {
    match t {
        ClipTarget::S3 {
            endpoint,
            region,
            bucket,
            prefix,
            access_key_id,
            secret_access_key,
            ..
        } => ClipTarget::S3 {
            endpoint,
            region,
            bucket,
            prefix,
            access_key_id,
            has_secret: secret_access_key.is_some(),
            secret_access_key: None,
        },
        other => other,
    }
}

fn place_of(settings: &Settings, archive: &Archive) -> String {
    settings
        .target_id
        .as_deref()
        .and_then(|id| archive.saved(id))
        .map(|t| place(&t))
        .unwrap_or_else(|| "hub".into())
}

/// Copy every [`TICK`].
pub fn spawn(archive: Arc<Archive>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tick.tick().await;
            archive.run_once().await;
        }
    });
}
