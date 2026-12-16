//! The hub's disk when it's nearly full: the owner's choice in Clip storage
//! (`WhenFull`, `keep_free_percent`).
//!
//! First, clips already copied to a folder or bucket give up the hub's own
//! file (nothing is lost; they play from the target). Then either the
//! oldest unsaved clips are deleted (continuous video first, then event
//! clips), or new clips wait. Saved clips are never deleted. Below a hard floor recording always waits, since events,
//! snapshots and the database still need room.

use std::path::Path;

use camstead_core::api::WhenFull;
use camstead_store::Store;
use tracing::{info, warn};

use crate::recorder::Recorder;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub when_full: WhenFull,
    /// Keep at least this much of the disk free (1–50 %).
    pub keep_free_percent: u8,
}

/// Below this, recording waits whatever the policy.
pub const FLOOR_PERCENT: u64 = 2;
pub const FLOOR_BYTES: u64 = 512 * 1024 * 1024;
/// Clips freed per step, and at most this many steps per check.
const BATCH: u32 = 20;
const MAX_BATCHES: usize = 50;

/// `free` is under `percent` of `total` (an unknown disk never is).
pub fn below(free: u64, total: u64, percent: u64) -> bool {
    total > 0 && free.saturating_mul(100) < total.saturating_mul(percent)
}

/// Under the hard floor: 2 % or 512 MB free.
pub fn below_floor(free: u64, total: u64) -> bool {
    total > 0 && (free < FLOOR_BYTES || below(free, total, FLOOR_PERCENT))
}

/// What one check did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tended {
    /// Copied clips whose hub file was removed.
    pub dropped: usize,
    /// Unsaved clips deleted ("delete oldest").
    pub deleted: usize,
    /// New clips wait.
    pub paused: bool,
}

/// Frees room as the policy says, then pauses or resumes recording.
/// `space` answers (free, total) bytes now.
pub async fn tend(store: &Store, recorder: &Recorder, policy: Policy, space: &(dyn Fn() -> (u64, u64) + Send + Sync)) -> Tended {
    let mut out = Tended::default();
    let keep = u64::from(policy.keep_free_percent);
    for _ in 0..MAX_BATCHES {
        let (free, total) = space();
        if !below(free, total, keep) {
            break;
        }
        let copied = store.copied_on_hub(BATCH).unwrap_or_default();
        if !copied.is_empty() {
            for id in &copied {
                let _ = tokio::fs::remove_file(recorder.clip_path(id)).await;
                let _ = store.set_clip_on_hub(id, false);
            }
            out.dropped += copied.len();
            continue;
        }
        if policy.when_full != WhenFull::DeleteOldest {
            break;
        }
        // Continuous video goes before any event clip (ADR 0036): it is
        // most of the disk, and events are what people look back for.
        let segments = store.oldest_segments_on_hub(BATCH * 5).unwrap_or_default();
        if !segments.is_empty() {
            for id in &segments {
                let _ = recorder.delete_quietly(id);
            }
            out.deleted += segments.len();
            continue;
        }
        let oldest = store.oldest_unkept_on_hub(BATCH).unwrap_or_default();
        if oldest.is_empty() {
            break;
        }
        for id in &oldest {
            let _ = recorder.delete(id);
        }
        out.deleted += oldest.len();
    }
    let (free, total) = space();
    out.paused = below_floor(free, total) || (policy.when_full == WhenFull::StopRecording && below(free, total, keep));
    if out.paused != recorder.paused() {
        if out.paused {
            warn!(free, total, "the disk is full: new clips wait");
        } else {
            info!(free, total, "room on the disk again: recording");
        }
    }
    recorder.set_paused(out.paused);
    if out.dropped + out.deleted > 0 {
        info!(dropped = out.dropped, deleted = out.deleted, "freed room on the disk");
    }
    out
}

/// (free, total) bytes of the file system holding `path`; zeros if unknown.
pub fn space(path: &Path) -> (u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return (0, 0);
        };
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a valid NUL-terminated path and `st` is a properly sized out-parameter.
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0 {
            let frsize = st.f_frsize as u64;
            return (st.f_bavail as u64 * frsize, st.f_blocks as u64 * frsize);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let (mut free, mut total, mut all_free) = (0u64, 0u64, 0u64);
        // SAFETY: `wide` is a NUL-terminated folder path; the three out-parameters are valid u64s.
        if unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut all_free) } != 0
        {
            // What this user may still write, like statvfs's f_bavail.
            return (free, total);
        }
    }
    let _ = path;
    (0, 0)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use camstead_core::clock::FakeClock;
    use camstead_store::{CameraRecord, ClipRecord};
    use chrono::{DateTime, Duration, Utc};

    use super::*;

    const GB: u64 = 1_000_000_000;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    struct Fixture {
        store: Arc<Store>,
        recorder: Recorder,
        dir: std::path::PathBuf,
        /// Free bytes on a 100 GB disk; each clip file "weighs" 1 GB.
        free: Arc<AtomicU64>,
        files: Mutex<Vec<String>>,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("camstead-disk-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let store = Arc::new(Store::open_in_memory().unwrap());
            store
                .insert_camera(&CameraRecord {
                    id: "c1".into(),
                    name: "Garden".into(),
                    brand: "rtsp".into(),
                    host: String::new(),
                    username: String::new(),
                    password: String::new(),
                    https_port: 0,
                    rtsp_port: 554,
                    info_json: "{}".into(),
                    created_at: at("2026-10-01T00:00:00Z"),
                    password_lost: false,
                    cloud_password: None,
                })
                .unwrap();
            let clock = Arc::new(FakeClock::new(at("2026-10-11T12:00:00Z")));
            let (ws, _) = tokio::sync::broadcast::channel(16);
            let recorder = Recorder::new(Arc::clone(&store), clock, ws, &dir, 30);
            Self {
                store,
                recorder,
                dir,
                free: Arc::new(AtomicU64::new(5 * GB)),
                files: Mutex::new(Vec::new()),
            }
        }

        fn clip(&self, id: &str, minute: u32, kept: bool) {
            self.video(id, minute, kept, None);
        }

        /// A minute of continuous video (ADR 0036).
        fn minute(&self, id: &str, minute: u32) {
            self.video(id, minute, false, Some(camstead_core::api::StreamId::Sub));
        }

        fn video(&self, id: &str, minute: u32, kept: bool, segment: Option<camstead_core::api::StreamId>) {
            self.store
                .insert_clip(&ClipRecord {
                    id: id.into(),
                    camera_id: "c1".into(),
                    started_at: at("2026-10-11T00:00:00Z") + Duration::minutes(i64::from(minute)),
                    duration_ms: 1000,
                    size_bytes: GB,
                    kinds: vec![],
                    kept,
                    title: None,
                    recording: false,
                    thumbnail_event_id: None,
                    manual: false,
                    segment,
                    timelapse: false,
                })
                .unwrap();
            std::fs::write(self.recorder.clip_path(id), b"mp4").unwrap();
            self.files.lock().unwrap().push(id.into());
        }

        /// Free space follows the clip files still on the "disk".
        fn space(&self) -> impl Fn() -> (u64, u64) + Send + Sync + '_ {
            move || {
                let gone = self
                    .files
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|id| !self.recorder.clip_path(id).exists())
                    .count() as u64;
                (self.free.load(Ordering::Relaxed) + gone * GB, 100 * GB)
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn policy(when_full: WhenFull) -> Policy {
        Policy {
            when_full,
            keep_free_percent: 10,
        }
    }

    /// The real file system, read on every platform the hub runs on
    /// (statvfs on Linux and macOS, GetDiskFreeSpaceExW on Windows).
    #[test]
    fn the_disk_is_measured() {
        let (free, total) = space(&std::env::temp_dir());
        assert!(total > 0, "no size for {}", std::env::temp_dir().display());
        assert!(free <= total, "{free} free of {total}");
        assert_eq!(space(Path::new("/no/such/folder/at/all")), (0, 0));
    }

    #[test]
    fn thresholds() {
        assert!(below(9 * GB, 100 * GB, 10));
        assert!(!below(10 * GB, 100 * GB, 10));
        assert!(!below(0, 0, 10), "an unknown disk is never full");
        assert!(below_floor(GB, 100 * GB), "under 2 %");
        assert!(below_floor(400_000_000, 10 * GB), "under 512 MB");
        assert!(!below_floor(30 * GB, 100 * GB));
    }

    #[tokio::test]
    async fn copied_clips_give_up_their_hub_file_first() {
        let f = Fixture::new("copied");
        let target = f
            .store
            .save_clip_target("folder:/nas", "{}", "t1", &at("2026-10-11T00:00:00Z"))
            .unwrap();
        for (i, id) in ["a", "b", "c", "d", "e", "f"].into_iter().enumerate() {
            f.clip(id, i as u32, false);
            f.store.set_clip_copied(id, &target, &at("2026-10-11T01:00:00Z")).unwrap();
        }
        // 5 GB free of 100: 5 more needed for 10 %.
        let out = tend(&f.store, &f.recorder, policy(WhenFull::DeleteOldest), &f.space()).await;
        assert_eq!((out.dropped, out.deleted, out.paused), (6, 0, false));
        // Every clip is still there, playing from the folder.
        assert!(f.store.clip("a").unwrap().is_some());
        assert!(!f.recorder.clip_path("a").exists());
    }

    #[tokio::test]
    async fn delete_oldest_never_touches_saved_clips() {
        let f = Fixture::new("oldest");
        f.clip("saved", 0, true);
        for (i, id) in ["old1", "old2", "old3", "old4", "old5", "new"].into_iter().enumerate() {
            f.clip(id, 1 + i as u32, false);
        }
        let out = tend(&f.store, &f.recorder, policy(WhenFull::DeleteOldest), &f.space()).await;
        assert!(out.deleted >= 5, "{out:?}");
        assert!(f.store.clip("saved").unwrap().is_some(), "saved clips stay");
        assert!(f.recorder.clip_path("saved").exists());
        assert!(f.store.clip("old1").unwrap().is_none(), "the oldest went first");
        assert!(!out.paused);
        assert!(!f.recorder.paused());
    }

    #[tokio::test]
    async fn continuous_video_goes_before_any_event_clip() {
        let f = Fixture::new("continuous");
        // The event clip is the oldest; then three minutes of 24/7.
        f.clip("event", 0, false);
        for (i, id) in ["m1", "m2", "m3"].into_iter().enumerate() {
            f.minute(id, 10 + i as u32);
        }
        // 5 GB free of 100 needs 5 more: the three minutes aren't enough,
        // and only then does the event clip go.
        f.free.store(7 * GB, Ordering::Relaxed);
        let out = tend(&f.store, &f.recorder, policy(WhenFull::DeleteOldest), &f.space()).await;
        assert_eq!(out.deleted, 3, "{out:?}");
        assert!(f.store.clip("event").unwrap().is_some(), "events are kept while minutes can go");
        assert!(f.store.clip("m1").unwrap().is_none());
        f.free.store(5 * GB, Ordering::Relaxed);
        let out = tend(&f.store, &f.recorder, policy(WhenFull::DeleteOldest), &f.space()).await;
        assert_eq!(out.deleted, 1);
        assert!(f.store.clip("event").unwrap().is_none());
    }

    #[tokio::test]
    async fn stop_recording_keeps_every_clip_and_pauses() {
        let f = Fixture::new("stop");
        f.clip("old", 0, false);
        let out = tend(&f.store, &f.recorder, policy(WhenFull::StopRecording), &f.space()).await;
        assert_eq!((out.dropped, out.deleted, out.paused), (0, 0, true));
        assert!(f.recorder.paused());
        assert!(f.store.clip("old").unwrap().is_some());
        // Room again (the owner freed some): recording resumes.
        f.free.store(40 * GB, Ordering::Relaxed);
        let out = tend(&f.store, &f.recorder, policy(WhenFull::StopRecording), &f.space()).await;
        assert!(!out.paused);
        assert!(!f.recorder.paused());
    }

    #[tokio::test]
    async fn the_floor_pauses_even_when_nothing_is_left_to_delete() {
        let f = Fixture::new("floor");
        f.clip("saved", 0, true);
        f.free.store(GB, Ordering::Relaxed); // 1 % free
        let out = tend(&f.store, &f.recorder, policy(WhenFull::DeleteOldest), &f.space()).await;
        assert_eq!(out.deleted, 0);
        assert!(out.paused, "below the floor with only saved clips");
    }
}
