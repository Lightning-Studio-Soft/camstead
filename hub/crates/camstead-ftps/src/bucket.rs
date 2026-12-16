//! The cloud recording bucket as a [`Sink`]: a camera's clips land under
//! its plan's prefix in the storage layout every hub uses
//! (`contracts/recording.md`), unsealed (a hubless camera has no hub to
//! hold a key), so its phone plays them like any cloud clip. Pictures are
//! for alerts (ADR 0019) and aren't kept here.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_core::clock::Clock;
use camstead_core::recording::{CloudClipKind, ObjectName};
use object_store::path::Path as Key;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};

use crate::{IngestCamera, Sink, Upload, UploadKind, names};

pub struct BucketSink {
    store: Arc<dyn ObjectStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for BucketSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BucketSink").field("store", &self.store.to_string()).finish()
    }
}

impl BucketSink {
    pub fn new(store: Arc<dyn ObjectStore>, clock: Arc<dyn Clock>) -> Self {
        Self { store, clock }
    }

    /// Where an event clip goes ([`clip_key`]).
    pub fn key(&self, prefix: &str, duration_ms: u64) -> String {
        clip_key(self.clock.now(), prefix, duration_ms, CloudClipKind::Event, false)
    }
}

/// Where a clip that arrived at `now` goes: the camera's clock has no zone,
/// so it's placed by when it arrived (it's sent as soon as it ends).
pub fn clip_key(now: chrono::DateTime<chrono::Utc>, prefix: &str, duration_ms: u64, kind: CloudClipKind, sealed: bool) -> String {
    let duration_ms = duration_ms.min(names::MAX_DURATION_MS);
    let start = now - chrono::Duration::milliseconds(duration_ms as i64);
    let name = ObjectName {
        start_ms: start.timestamp_millis(),
        duration_ms,
        kind,
        id: camstead_core::ids::new_id(),
        sealed,
    };
    format!("{prefix}{}/{name}", start.format("%Y-%m-%d"))
}

#[async_trait]
impl Sink for BucketSink {
    async fn store(&self, camera: &IngestCamera, upload: Upload) -> Result<(), String> {
        if upload.name.kind != UploadKind::Clip {
            return Ok(());
        }
        let Some(prefix) = camera.prefix.as_deref() else {
            return Err("no cloud recording plan for this camera".into());
        };
        let key = self.key(prefix, names::mp4_duration_ms(&upload.bytes));
        self.store
            .put(&Key::from(key.as_str()), PutPayload::from(upload.bytes))
            .await
            .map(|_| ())
            .map_err(|e| e.to_string().lines().next().unwrap_or_default().to_string())
    }
}
