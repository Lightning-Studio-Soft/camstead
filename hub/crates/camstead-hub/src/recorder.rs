//! Clips (history videos): per camera, a rolling pre-roll of the sub stream;
//! when an event starts, a fragmented MP4 that runs until a few seconds after
//! the last detection ends. No transcoding: the camera's own frames are
//! remuxed. Clips can be kept (exempt from retention), renamed, trimmed at
//! keyframes and deleted.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use camstead_core::api::{Clip, Detection, ManualRecording, RecordingStopReason, WsMessage};
use camstead_core::clock::Clock;
use camstead_core::timeline::DEFAULT_LOCAL_RETENTION_DAYS;
use camstead_media::audio::AacFrame;
use camstead_media::mp4::{AudioTrack, ClipAudio, Fmp4Writer, Sample, VideoConfig};
use camstead_media::{Source, VideoFrame};
use camstead_store::{ClipRecord, Store};
use tokio::sync::{broadcast, mpsc, watch};
use tracing::{info, warn};

/// Video kept before an event starts.
const PREROLL: Duration = Duration::from_secs(3);
/// Recording continues this long after the last detection ends.
const POSTROLL: Duration = Duration::from_secs(5);
/// No event clip runs longer than this.
const MAX_CLIP: Duration = Duration::from_secs(120);
/// A manual recording stops by itself after this (2026-10-17: was 2 min).
pub(crate) const MAX_MANUAL: Duration = Duration::from_secs(30 * 60);
/// … or before a fragment would take it past this. Downloads of anything
/// over the remote tunnel's 64 MiB come in parts (`Range`).
pub(crate) const MAX_MANUAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Sound kept with the pre-roll (a little more than the video's).
const AUDIO_PREROLL: Duration = Duration::from_secs(5);
/// Frame duration when timestamps can't be trusted (10 fps).
const DEFAULT_TICKS: u64 = 9000;
/// A recording whose camera sent no frame for this long isn't capturing
/// (the E1 Pro stops its video for 5–25 s now and then while it pans).
const CAPTURE_STALL: Duration = Duration::from_secs(2);

enum Cmd {
    EventStarted(Vec<(String, Detection)>),
    AllClear,
    /// An automation's clip (ADR 0038): record at least `seconds` from now,
    /// joining the camera's own clip if one runs. Answers with the clip,
    /// or None when nothing could be recorded.
    Linked {
        seconds: u64,
        title: String,
        answer: tokio::sync::oneshot::Sender<Linked>,
    },
}

/// What an automation's clip request got (`Recorder::record_for`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Linked {
    /// A new clip (its id) or the camera's own clip it joined.
    Recording {
        clip_id: String,
        new: bool,
    },
    /// Privacy mode: nothing recorded.
    Private,
    /// The disk is full: no new clips.
    DiskFull,
    Failed,
}

type CamTask = (mpsc::Sender<Cmd>, tokio::task::JoinHandle<()>);

#[derive(Debug, thiserror::Error)]
pub enum ClipError {
    #[error("clip not found")]
    NotFound,
    #[error("the clip is still recording")]
    Recording,
    #[error("nothing selected")]
    EmptySelection,
    #[error("camera is already recording")]
    Busy,
    #[error("recording belongs to another device")]
    Forbidden,
    #[error("no video was recorded")]
    NoVideo,
    #[error("recording did not finish in time")]
    Unavailable,
    #[error("the hub's disk is full")]
    DiskFull,
    #[error("continuous video can only be cut into a new clip")]
    Continuous,
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Store(#[from] camstead_store::StoreError),
}

#[derive(Clone)]
struct Shared {
    store: Arc<Store>,
    clock: Arc<dyn Clock>,
    ws: broadcast::Sender<WsMessage>,
    dir: PathBuf,
    snapshots: PathBuf,
    /// Changes with the storage settings (crate::archive).
    retention_days: Arc<std::sync::atomic::AtomicI64>,
    /// No new clips: the disk is full (crate::disk).
    paused: Arc<std::sync::atomic::AtomicBool>,
    /// Recording clips whose video is being written right now
    /// (`Clip::capturing`).
    capturing: Arc<Mutex<HashSet<String>>>,
    /// Cameras whose events get no clip (recording to the hub is off).
    no_event_clips: Arc<Mutex<HashSet<String>>>,
    /// Days each camera keeps its continuous video (`local_recording`).
    segment_days: Arc<Mutex<HashMap<String, i64>>>,
    /// Cameras whose clips leave the sound out (`LocalRecordingPlan.audio`).
    no_audio: Arc<Mutex<HashSet<String>>>,
}

pub struct Recorder {
    shared: Shared,
    cams: Mutex<HashMap<String, CamTask>>,
    manual: Arc<Mutex<HashMap<String, ManualSlot>>>,
    /// (camera, an event started / all clear), for cloud recording.
    activity: broadcast::Sender<(String, bool)>,
}

struct ManualSlot {
    device: String,
    clip_id: String,
    stop: watch::Sender<bool>,
    done: watch::Receiver<bool>,
}

impl Shared {
    fn clip_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.mp4"))
    }

    fn thumb_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.jpg"))
    }

    /// The picture of a clip's first event that has one (`first`: the one
    /// the clip names, tried before asking the store).
    fn event_picture(&self, clip_id: &str, first: Option<&str>) -> Option<PathBuf> {
        let path = |ev: &str| self.snapshots.join(format!("{ev}.jpg"));
        if let Some(p) = first.map(path).filter(|p| p.exists()) {
            return Some(p);
        }
        let events = self.store.clip_picture_events(clip_id).unwrap_or_default();
        events.iter().map(|ev| path(ev)).find(|p| p.exists())
    }

    /// A clip's picture: its thumbnail, or while it's still recording (the
    /// thumbnail is written when it ends) its events' picture.
    fn picture_path(&self, c: &ClipRecord) -> Option<PathBuf> {
        let thumb = self.thumb_path(&c.id);
        if thumb.exists() {
            return Some(thumb);
        }
        if !c.recording {
            return None;
        }
        self.event_picture(&c.id, c.thumbnail_event_id.as_deref())
    }

    fn to_api(&self, c: &ClipRecord) -> Clip {
        Clip {
            id: c.id.clone(),
            camera_id: c.camera_id.clone(),
            started_at: c.started_at,
            duration_ms: c.duration_ms,
            size_bytes: c.size_bytes,
            kinds: c.kinds.clone(),
            kept: c.kept,
            title: c.title.clone(),
            recording: c.recording,
            capturing: c.recording && self.capturing.lock().expect("poisoned").contains(&c.id),
            manual: c.manual,
            has_thumbnail: self.picture_path(c).is_some(),
            expires_at: match (c.kept, c.segment) {
                (true, _) => None,
                // Continuous video: the camera's own days (`local_recording`).
                (false, Some(_)) => {
                    let days = self.segment_days.lock().expect("poisoned").get(&c.camera_id).copied();
                    Some(c.started_at + chrono::Duration::days(days.unwrap_or(i64::from(DEFAULT_LOCAL_RETENTION_DAYS))))
                }
                (false, None) => {
                    Some(c.started_at + chrono::Duration::days(self.retention_days.load(std::sync::atomic::Ordering::Relaxed)))
                }
            },
            continuous: c.segment.is_some(),
            timelapse: c.timelapse,
        }
    }

    fn announce(&self, id: &str) {
        if let Ok(Some(c)) = self.store.clip(id) {
            let _ = self.ws.send(WsMessage::Clip { clip: self.to_api(&c) });
        }
    }

    /// Where a clip of `camera_id` takes its sound from: `source`, unless
    /// the camera's plan (or its own Record audio) leaves sound out. The
    /// track itself is known once the stream is up (`Source::audio_config`),
    /// which for HD can be after the press: the clip asks at its first
    /// keyframe (2026-10-17: a 30-minute HD recording started with main
    /// still connecting got no sound).
    fn sound_from(&self, camera_id: &str, source: &Source) -> Option<Source> {
        (!self.no_audio.lock().expect("poisoned").contains(camera_id)).then(|| source.clone())
    }

    fn set_capturing(&self, id: &str, on: bool) {
        let mut set = self.capturing.lock().expect("poisoned");
        if on {
            set.insert(id.to_string());
        } else {
            set.remove(id);
        }
    }
}

impl Recorder {
    pub fn new(
        store: Arc<Store>,
        clock: Arc<dyn Clock>,
        ws: broadcast::Sender<WsMessage>,
        data_dir: &std::path::Path,
        retention_days: i64,
    ) -> Self {
        let dir = data_dir.join("clips");
        let _ = std::fs::create_dir_all(&dir);
        let _ = store.close_recording_clips();
        Self {
            shared: Shared {
                store,
                clock,
                ws,
                dir,
                snapshots: data_dir.join("snapshots"),
                retention_days: Arc::new(std::sync::atomic::AtomicI64::new(retention_days)),
                paused: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                capturing: Arc::default(),
                no_event_clips: Arc::default(),
                segment_days: Arc::default(),
                no_audio: Arc::default(),
            },
            cams: Mutex::new(HashMap::new()),
            manual: Arc::new(Mutex::new(HashMap::new())),
            activity: broadcast::channel(64).0,
        }
    }

    pub fn clip_path(&self, id: &str) -> PathBuf {
        self.shared.clip_path(id)
    }

    pub fn thumb_path(&self, id: &str) -> PathBuf {
        self.shared.thumb_path(id)
    }

    /// What `GET /v1/clips/{id}/thumbnail` sends: the thumbnail, or a
    /// recording clip's event picture until it has one.
    pub fn picture_path(&self, c: &ClipRecord) -> Option<PathBuf> {
        self.shared.picture_path(c)
    }

    pub fn to_api(&self, c: &ClipRecord) -> Clip {
        self.shared.to_api(c)
    }

    pub fn retention_days(&self) -> i64 {
        self.shared.retention_days.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// New clips wait while the disk is full (crate::disk).
    pub fn paused(&self) -> bool {
        self.shared.paused.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn set_retention_days(&self, days: i64) {
        self.shared.retention_days.store(days, std::sync::atomic::Ordering::Relaxed);
    }

    /// A camera's events get clips (recording to the hub isn't off), how
    /// long its continuous video is kept (ADR 0036), and whether its clips
    /// keep the sound.
    pub fn set_camera_plan(&self, camera_id: &str, event_clips: bool, segment_days: u32, audio: bool) {
        let mut off = self.shared.no_event_clips.lock().expect("poisoned");
        if event_clips {
            off.remove(camera_id);
        } else {
            off.insert(camera_id.to_string());
        }
        let mut mute = self.shared.no_audio.lock().expect("poisoned");
        if audio {
            mute.remove(camera_id);
        } else {
            mute.insert(camera_id.to_string());
        }
        self.shared
            .segment_days
            .lock()
            .expect("poisoned")
            .insert(camera_id.to_string(), i64::from(segment_days));
    }

    /// Whether a camera's clips keep its sound (the plan's and the camera's
    /// own Record audio; the stream must carry AAC-LC too).
    pub fn keeps_audio(&self, camera_id: &str) -> bool {
        !self.shared.no_audio.lock().expect("poisoned").contains(camera_id)
    }

    /// Whether a camera's events get clips.
    pub fn event_clips(&self, camera_id: &str) -> bool {
        !self.shared.no_event_clips.lock().expect("poisoned").contains(camera_id)
    }

    /// Delete a continuous segment and its file without telling the apps
    /// (they don't list segments; a day's expiry is hundreds of them).
    pub fn delete_quietly(&self, id: &str) -> Result<bool, ClipError> {
        let existed = self.shared.store.delete_clip(id)?;
        let _ = std::fs::remove_file(self.clip_path(id));
        let _ = std::fs::remove_file(self.thumb_path(id));
        Ok(existed)
    }

    /// Keep a pre-roll and record a camera's events from `primary` (the
    /// always-on sub stream), or from `fallback` (main) while the primary is
    /// paused: HD on a camera that serves one stream at a time.
    pub fn watch(&self, camera_id: &str, primary: Feed, fallback: Option<Feed>) {
        let (tx, rx) = mpsc::channel(32);
        let task = tokio::spawn(run(self.shared.clone(), camera_id.to_string(), primary, fallback, rx));
        if let Some((_, old)) = self.cams.lock().expect("poisoned").insert(camera_id.to_string(), (tx, task)) {
            old.abort();
        }
    }

    pub fn unwatch(&self, camera_id: &str) {
        if let Some(slot) = self.manual.lock().expect("poisoned").get(camera_id) {
            let _ = slot.stop.send(true);
        }
        if let Some((_, task)) = self.cams.lock().expect("poisoned").remove(camera_id) {
            task.abort();
        }
    }

    pub fn manual_status(&self, camera_id: &str, device: &str, owner: bool) -> Result<ManualRecording, ClipError> {
        let slots = self.manual.lock().expect("poisoned");
        let slot = slots.get(camera_id);
        let clip = match slot {
            Some(s) => self.shared.store.clip(&s.clip_id)?,
            None => None,
        };
        Ok(ManualRecording {
            clip: clip.as_ref().map(|c| self.to_api(c)),
            can_stop: slot.is_some_and(|s| owner || s.device == device),
            limit_seconds: MAX_MANUAL.as_secs() as u32,
            limit_bytes: Some(MAX_MANUAL_BYTES),
        })
    }

    pub fn start_manual(&self, camera_id: &str, device: &str, source: Source, size: (u16, u16)) -> Result<ManualRecording, ClipError> {
        let mut slots = self.manual.lock().expect("poisoned");
        if let Some(slot) = slots.get(camera_id) {
            if slot.device != device || *slot.stop.borrow() {
                return Err(ClipError::Busy);
            }
            let clip = self.shared.store.clip(&slot.clip_id)?.ok_or(ClipError::Unavailable)?;
            return Ok(ManualRecording {
                clip: Some(self.to_api(&clip)),
                can_stop: true,
                limit_seconds: MAX_MANUAL.as_secs() as u32,
                limit_bytes: Some(MAX_MANUAL_BYTES),
            });
        }
        // Begin at the next new keyframe: manual capture never starts with
        // video recorded before the user pressed Record. The clip says
        // `capturing` once that keyframe is written (its `startedAt` moves
        // there), so the app shows "Starting…" until then.
        if self.paused() {
            return Err(ClipError::DiskFull);
        }
        // Subscribed now, before anything else: every frame from the press
        // on reaches the recording (the cached GOP is older, so it's left out).
        let (_, frames) = source.subscribe();
        let sound = source.subscribe_aac();
        let from = self.shared.sound_from(camera_id, &source);
        // No sound from before the press either.
        let none = VecDeque::new();
        let mut active =
            start_clip(&self.shared, camera_id, &VecDeque::new(), size, true, from.map(|s| (s, &none))).ok_or(ClipError::Unavailable)?;
        active.limit_bytes = Some(MAX_MANUAL_BYTES);
        let clip = self.shared.store.clip(&active.clip_id)?.ok_or(ClipError::Unavailable)?;
        let (stop, stopping) = watch::channel(false);
        let (done, finished) = watch::channel(false);
        slots.insert(
            camera_id.into(),
            ManualSlot {
                device: device.into(),
                clip_id: active.clip_id.clone(),
                stop,
                done: finished,
            },
        );
        let sh = self.shared.clone();
        let all = Arc::clone(&self.manual);
        let camera_id = camera_id.to_string();
        source.acquire();
        source.start();
        tokio::spawn(async move {
            struct Release(Source);
            impl Drop for Release {
                fn drop(&mut self) {
                    self.0.release();
                }
            }
            let release = Release(source);
            let clip_id = active.clip_id.clone();
            run_manual(&sh, active, &release.0, frames, sound, stopping).await;
            let mut slots = all.lock().expect("poisoned");
            if slots.get(&camera_id).is_some_and(|s| s.clip_id == clip_id) {
                slots.remove(&camera_id);
            }
            let _ = done.send(true);
        });
        self.shared.announce(&clip.id);
        Ok(ManualRecording {
            clip: Some(self.to_api(&clip)),
            can_stop: true,
            limit_seconds: MAX_MANUAL.as_secs() as u32,
            limit_bytes: Some(MAX_MANUAL_BYTES),
        })
    }

    pub async fn stop_manual(&self, camera_id: &str, clip_id: &str, device: &str, owner: bool) -> Result<ManualRecording, ClipError> {
        let (id, mut done) = {
            let slots = self.manual.lock().expect("poisoned");
            let Some(slot) = slots.get(camera_id) else {
                return Ok(ManualRecording {
                    clip: None,
                    can_stop: false,
                    limit_seconds: MAX_MANUAL.as_secs() as u32,
                    limit_bytes: Some(MAX_MANUAL_BYTES),
                });
            };
            if slot.clip_id != clip_id {
                return Err(ClipError::NotFound);
            }
            if !owner && slot.device != device {
                return Err(ClipError::Forbidden);
            }
            let _ = slot.stop.send(true);
            (slot.clip_id.clone(), slot.done.clone())
        };
        if !*done.borrow() {
            tokio::time::timeout(Duration::from_secs(5), done.changed())
                .await
                .map_err(|_| ClipError::Unavailable)?
                .map_err(|_| ClipError::Unavailable)?;
        }
        let clip = self.shared.store.clip(&id)?.ok_or(ClipError::NoVideo)?;
        if clip.recording {
            return Err(ClipError::Unavailable);
        }
        Ok(ManualRecording {
            clip: Some(self.to_api(&clip)),
            can_stop: false,
            limit_seconds: MAX_MANUAL.as_secs() as u32,
            limit_bytes: Some(MAX_MANUAL_BYTES),
        })
    }

    pub fn event_started(&self, camera_id: &str, events: Vec<(String, Detection)>) {
        let _ = self.activity.send((camera_id.to_string(), true));
        self.send(camera_id, Cmd::EventStarted(events));
    }

    pub fn all_clear(&self, camera_id: &str) {
        let _ = self.activity.send((camera_id.to_string(), false));
        self.send(camera_id, Cmd::AllClear);
    }

    /// Events starting (`true`) and every detection over (`false`), per
    /// camera, as the recorder hears them (cloud recording's event clips).
    pub fn activity(&self) -> broadcast::Receiver<(String, bool)> {
        self.activity.subscribe()
    }

    fn send(&self, camera_id: &str, cmd: Cmd) {
        if let Some((tx, _)) = self.cams.lock().expect("poisoned").get(camera_id) {
            let _ = tx.try_send(cmd);
        }
    }

    /// An automation's clip on `camera_id` (ADR 0038): from the pre-roll,
    /// for at least `seconds` (at most two minutes), titled `title`. It
    /// records even when the camera's events get no clips. None: the
    /// camera has no recorder (no stream to record).
    pub async fn record_for(&self, camera_id: &str, seconds: u64, title: &str) -> Option<Linked> {
        let (answer, got) = tokio::sync::oneshot::channel();
        let tx = self.cams.lock().expect("poisoned").get(camera_id).map(|(tx, _)| tx.clone())?;
        tx.send(Cmd::Linked {
            seconds,
            title: title.to_string(),
            answer,
        })
        .await
        .ok()?;
        got.await.ok()
    }

    /// Delete a clip, its files, and tell the apps.
    pub fn delete(&self, id: &str) -> Result<bool, ClipError> {
        let camera_id = self.shared.store.clip(id)?.map(|c| c.camera_id);
        let existed = self.shared.store.delete_clip(id)?;
        let _ = std::fs::remove_file(self.clip_path(id));
        let _ = std::fs::remove_file(self.thumb_path(id));
        if existed {
            let _ = self.shared.ws.send(WsMessage::ClipDeleted {
                clip_id: id.to_string(),
                camera_id,
            });
        }
        Ok(existed)
    }

    /// After an event is deleted: drop its clip unless it's kept or still used.
    pub fn release_for_event(&self, clip_id: &str) {
        let used = self.shared.store.clip_users(clip_id).unwrap_or(1);
        let keep = self.shared.store.clip(clip_id).ok().flatten().is_none_or(|c| c.kept || c.recording);
        if used == 0 && !keep {
            let _ = self.delete(clip_id);
        }
    }

    pub fn delete_camera_clips(&self, camera_id: &str) {
        for id in self.shared.store.clip_ids_for_camera(camera_id).unwrap_or_default() {
            // Thousands of minutes of continuous video go without a
            // message each (the apps don't list them).
            let continuous = self.shared.store.clip(&id).ok().flatten().is_some_and(|c| c.segment.is_some());
            if continuous {
                let _ = self.delete_quietly(&id);
            } else {
                let _ = self.delete(&id);
            }
        }
    }

    /// Delete unkept clips past retention; returns how many.
    pub fn prune(&self) -> usize {
        let cutoff = self.shared.clock.now() - chrono::Duration::days(self.retention_days());
        let ids = self.shared.store.expired_clips(&cutoff).unwrap_or_default();
        for id in &ids {
            let _ = self.delete(id);
        }
        ids.len()
    }

    pub fn set_kept(&self, id: &str, kept: bool) -> Result<(), ClipError> {
        self.shared.store.set_clip_kept(id, kept)?;
        self.shared.announce(id);
        Ok(())
    }

    pub fn set_title(&self, id: &str, title: Option<&str>) -> Result<(), ClipError> {
        self.shared.store.set_clip_title(id, title)?;
        self.shared.announce(id);
        Ok(())
    }

    /// Keep `[start_ms, end_ms]` (rounded out to keyframes), as a new kept
    /// clip or in place.
    pub fn trim(&self, id: &str, start_ms: u64, end_ms: u64, save_as_new: bool) -> Result<ClipRecord, ClipError> {
        let clip = self.shared.store.clip(id)?.ok_or(ClipError::NotFound)?;
        if clip.recording {
            return Err(ClipError::Recording);
        }
        if end_ms <= start_ms {
            return Err(ClipError::EmptySelection);
        }
        // Continuous video stays whole (the timeline's minutes join up);
        // a cut of it is a new clip.
        if clip.segment.is_some() && !save_as_new {
            return Err(ClipError::Continuous);
        }
        let data = std::fs::read(self.clip_path(id)).map_err(|_| ClipError::NotFound)?;
        let (bytes, offset_ticks) =
            camstead_media::mp4::trim_with_offset(&data, start_ms * 90, end_ms * 90).ok_or(ClipError::EmptySelection)?;
        let duration_ms = camstead_media::mp4::duration_ticks(&bytes) / 90;
        let started_at = clip.started_at + chrono::Duration::milliseconds((offset_ticks / 90) as i64);
        let target = if save_as_new {
            camstead_core::ids::new_id()
        } else {
            clip.id.clone()
        };

        // Write next to the destination, then rename: never a half-written clip.
        let tmp = self.shared.dir.join(format!("{target}.mp4.tmp"));
        std::fs::write(&tmp, &bytes)?;
        std::fs::rename(&tmp, self.clip_path(&target))?;

        if save_as_new {
            let copy = ClipRecord {
                id: target.clone(),
                started_at,
                duration_ms,
                size_bytes: bytes.len() as u64,
                kept: true, // an edit the user made is worth keeping
                recording: false,
                // A cut of continuous video is a clip of its own.
                segment: None,
                ..clip.clone()
            };
            self.shared.store.insert_clip(&copy)?;
            if self.thumb_path(id).exists() {
                let _ = std::fs::copy(self.thumb_path(id), self.thumb_path(&target));
            }
        } else {
            self.shared
                .store
                .update_clip_progress(&target, duration_ms, bytes.len() as u64, false)?;
            self.shared.store.set_clip_started_at(&target, &started_at)?;
        }
        info!(clip = %target, from = %id, duration_ms, "clip trimmed");
        self.shared.announce(&target);
        self.shared.store.clip(&target)?.ok_or(ClipError::NotFound)
    }
}

struct Active {
    clip_id: String,
    camera_id: String,
    file: std::fs::File,
    writer: Fmp4Writer,
    size: (u16, u16),
    /// The init segment is written from the first keyframe.
    init_written: bool,
    /// Frames of the GOP being collected (written at the next keyframe).
    pending: Vec<Arc<VideoFrame>>,
    started: Instant,
    end_after: Option<Instant>,
    /// An automation wants video until then (ADR 0038).
    hold_until: Option<Instant>,
    frames: u64,
    bytes: u64,
    ticks: u64,
    thumbnail_event: Option<String>,
    failed: bool,
    limit_bytes: Option<u64>,
    full: bool,
    /// `startedAt` came from a fresh pre-roll; otherwise it moves to the
    /// first frame written.
    from_preroll: bool,
    /// Video is being written (`Clip::capturing`).
    capturing: bool,
    /// When the newest frame written arrived.
    last_frame: Option<Instant>,
    /// Frames were lost (a lagging receiver): the rest of that GOP can't be
    /// decoded, so frames wait for the next keyframe.
    resync: bool,
    /// The parameter sets its init segment was made from.
    avcc: Option<VideoConfig>,
    /// A keyframe of another picture came (a new resolution, 2026-10-17):
    /// the clip ends before it.
    picture_changed: bool,
    /// The camera's sound, waiting for the video it goes with.
    audio: Option<ClipAudio>,
    /// Where the sound comes from while its track isn't known yet (the
    /// stream still connecting): asked again at the first keyframe.
    sound_from: Option<Source>,
    /// Sound heard meanwhile.
    early_sound: VecDeque<Arc<AacFrame>>,
}

/// A stream the recorder can take frames from, and its picture size.
pub struct Feed {
    pub source: Source,
    pub size: (u16, u16),
}

async fn run(sh: Shared, camera_id: String, primary: Feed, fallback: Option<Feed>, mut cmds: mpsc::Receiver<Cmd>) {
    let source = primary.source.clone();
    let (_, mut frames) = source.subscribe();
    let mut fallback_frames = fallback.as_ref().map(|f| f.source.subscribe().1);
    // Each stream's own sound (its own clock).
    let mut sound = Some(source.subscribe_aac());
    let mut fallback_sound = fallback.as_ref().map(|f| f.source.subscribe_aac());
    let mut preroll: VecDeque<Arc<VideoFrame>> = VecDeque::new();
    let mut audio_pre: VecDeque<Arc<AacFrame>> = VecDeque::new();
    let mut active: Option<Active> = None;
    // Whether the pre-roll and the clip come from the fallback.
    let mut on_fallback = false;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            f = frames.recv() => match f {
                Ok(frame) => {
                    if on_fallback {
                        audio_pre.clear();
                    }
                    take_frame(&sh, &mut preroll, &mut active, &mut on_fallback, false, &source, frame);
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    // A GOP with frames missing doesn't decode: start again
                    // at the next keyframe.
                    warn!(camera = %camera_id, lost = n, "recorder fell behind; frames lost");
                    preroll.clear();
                    if let Some(a) = active.as_mut() {
                        a.lost_frames();
                    }
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            f = next_frame(fallback_frames.as_mut()) => match (f, &fallback) {
                // Only while the primary is paused (its task stopped).
                (Ok(frame), Some(fb)) if !source.is_running() => {
                    if !on_fallback {
                        audio_pre.clear();
                    }
                    take_frame(&sh, &mut preroll, &mut active, &mut on_fallback, true, &fb.source, frame);
                }
                (Err(broadcast::error::RecvError::Closed), _) => fallback_frames = None,
                _ => {}
            },
            a = next_aac(sound.as_mut()) => match a {
                Ok(a) if !on_fallback && !source.is_private() => take_audio(&mut audio_pre, &mut active, a),
                Err(broadcast::error::RecvError::Closed) => sound = None,
                _ => {}
            },
            a = next_aac(fallback_sound.as_mut()) => match a {
                Ok(a) if on_fallback && !source.is_private() => take_audio(&mut audio_pre, &mut active, a),
                Err(broadcast::error::RecvError::Closed) => fallback_sound = None,
                _ => {}
            },
            cmd = cmds.recv() => match cmd {
                Some(Cmd::EventStarted(_)) if source.is_private() => {}
                // Recording to the hub is off for this camera: the event
                // stays, with its picture, and no clip.
                Some(Cmd::EventStarted(_)) if sh.no_event_clips.lock().expect("poisoned").contains(&camera_id) => {}
                Some(Cmd::EventStarted(events)) => {
                    if active.is_none() {
                        let (size, from) = match (&fallback, on_fallback) {
                            (Some(fb), true) => (fb.size, &fb.source),
                            _ => (primary.size, &source),
                        };
                        let sound = sh.sound_from(&camera_id, from);
                        active = start_clip(&sh, &camera_id, &preroll, size, false, sound.map(|s| (s, &audio_pre)));
                    }
                    if let Some(a) = active.as_mut() {
                        a.end_after = None;
                        for (event_id, kind) in events {
                            if let Err(e) = sh.store.set_event_clip(&event_id, &a.clip_id) {
                                warn!("linking event to clip: {e}");
                            }
                            let _ = sh.store.add_clip_kind(&a.clip_id, kind, &event_id);
                            a.thumbnail_event.get_or_insert(event_id);
                        }
                        sh.announce(&a.clip_id);
                    }
                }
                Some(Cmd::AllClear) => {
                    if let Some(a) = active.as_mut() {
                        a.end_after.get_or_insert(Instant::now() + POSTROLL);
                    }
                }
                Some(Cmd::Linked { seconds, title, answer }) => {
                    let outcome = if source.is_private() {
                        Linked::Private
                    } else if active.is_none() && sh.paused.load(std::sync::atomic::Ordering::Relaxed) {
                        Linked::DiskFull
                    } else {
                        let new = active.is_none();
                        if new {
                            // As an event's clip, with the camera's sound (ADR 0040).
                            let (size, from) = match (&fallback, on_fallback) {
                                (Some(fb), true) => (fb.size, &fb.source),
                                _ => (primary.size, &source),
                            };
                            let sound = sh.sound_from(&camera_id, from);
                            active = start_clip(&sh, &camera_id, &preroll, size, false, sound.map(|s| (s, &audio_pre)));
                        }
                        match active.as_mut() {
                            Some(a) => {
                                let until = Instant::now() + Duration::from_secs(seconds);
                                a.hold_until = Some(a.hold_until.map_or(until, |h| h.max(until)));
                                if new {
                                    // Nothing else holds it: it ends with the hold.
                                    a.end_after = Some(Instant::now());
                                    let _ = sh.store.set_clip_title(&a.clip_id, Some(&title));
                                }
                                sh.announce(&a.clip_id);
                                Linked::Recording { clip_id: a.clip_id.clone(), new }
                            }
                            None => Linked::Failed,
                        }
                    };
                    let _ = answer.send(outcome);
                }
                None => break,
            },
            _ = tick.tick() => {}
        }
        if source.is_private() {
            // Privacy mode: keep nothing from before it, end the clip now.
            preroll.clear();
            audio_pre.clear();
        }
        if let Some(a) = active.as_mut()
            && a.check_stall(&sh)
        {
            sh.announce(&a.clip_id);
        }
        let done = active.as_ref().is_some_and(|a| {
            let now = Instant::now();
            // Its events are over and an automation's hold too.
            let over = a.end_after.is_some_and(|t| now >= t) && a.hold_until.is_none_or(|h| now >= h);
            // A new picture ends it; the next detection starts another.
            over || a.started.elapsed() >= MAX_CLIP || source.is_private() || a.picture_changed
        });
        if done && let Some(a) = active.take() {
            finish_clip(&sh, a);
        }
    }
    if let Some(a) = active {
        finish_clip(&sh, a);
    }
}

/// The fallback's next frame, or never when there's no fallback.
async fn next_frame(rx: Option<&mut broadcast::Receiver<Arc<VideoFrame>>>) -> Result<Arc<VideoFrame>, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// The next sound frame, or never without a receiver.
async fn next_aac(rx: Option<&mut broadcast::Receiver<Arc<AacFrame>>>) -> Result<Arc<AacFrame>, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// A sound frame: kept a few seconds for the next clip's pre-roll, and
/// given to the clip being written.
fn take_audio(pre: &mut VecDeque<Arc<AacFrame>>, active: &mut Option<Active>, f: Arc<AacFrame>) {
    pre.push_back(Arc::clone(&f));
    while pre
        .front()
        .is_some_and(|a| f.received.saturating_duration_since(a.received) > AUDIO_PREROLL)
    {
        pre.pop_front();
    }
    if let Some(a) = active.as_mut() {
        a.push_audio(f);
    }
}

fn take_frame(
    sh: &Shared,
    preroll: &mut VecDeque<Arc<VideoFrame>>,
    active: &mut Option<Active>,
    on_fallback: &mut bool,
    from_fallback: bool,
    source: &Source,
    frame: Arc<VideoFrame>,
) {
    // Frames still queued from before privacy mode are dropped too.
    if source.is_private() {
        return;
    }
    if *on_fallback != from_fallback {
        // The other stream (another picture size): the pre-roll starts over
        // and a clip being written ends here.
        *on_fallback = from_fallback;
        preroll.clear();
        if let Some(a) = active.take() {
            finish_clip(sh, a);
        }
    }
    // Another picture (a new resolution): what came before can't start a
    // clip of it.
    if frame.keyframe
        && let Some(first) = preroll.iter().find(|f| f.keyframe)
        && VideoConfig::of(first) != VideoConfig::of(&frame)
    {
        preroll.clear();
    }
    push_preroll(preroll, &frame);
    if let Some(a) = active.as_mut()
        && accept_frame(sh, a, frame)
    {
        sh.announce(&a.clip_id);
    }
}

fn finish_clip(sh: &Shared, mut a: Active) {
    sh.set_capturing(&a.clip_id, false);
    flush(&mut a, None);
    // The sound that came after the last frame, then silence up to the
    // video's end (a clip that stopped at its size limit ends as it is).
    if !a.failed
        && !a.full
        && a.frames > 0
        && let Some(sound) = a.audio.as_mut()
    {
        let mut tail = sound.take_tail(a.ticks);
        tail.extend(sound.pad(a.ticks));
        let at = sound.run_start();
        let fragment = a.writer.fragment_av_at(&[], &tail, at);
        if !fragment.is_empty() {
            if let Err(e) = a.file.write_all(&fragment) {
                a.failed = true;
                warn!(clip = %a.clip_id, "writing clip: {e}");
            }
            a.bytes += fragment.len() as u64;
        }
    }
    if a.file.flush().is_err() {
        a.failed = true;
    }
    if a.frames == 0 || a.failed || sh.store.clip(&a.clip_id).ok().flatten().is_none() {
        drop(a.file);
        let _ = sh.store.delete_clip(&a.clip_id);
        let _ = std::fs::remove_file(sh.clip_path(&a.clip_id));
        let _ = std::fs::remove_file(sh.thumb_path(&a.clip_id));
        let _ = sh.ws.send(WsMessage::ClipDeleted {
            clip_id: a.clip_id,
            camera_id: Some(a.camera_id),
        });
        return;
    }
    let duration_ms = a.ticks / 90;
    let _ = sh.store.update_clip_progress(&a.clip_id, duration_ms, a.bytes, false);
    // The first event's picture, or the next event's when it has none.
    if let Some(picture) = sh.event_picture(&a.clip_id, a.thumbnail_event.as_deref()) {
        let _ = std::fs::copy(picture, sh.thumb_path(&a.clip_id));
    }
    info!(clip = %a.clip_id, frames = a.frames, duration_ms, "clip done");
    sh.announce(&a.clip_id);
}

/// Why a manual recording that wasn't stopped by someone ended, if it
/// ended on its own.
fn stopped_by_itself(sh: &Shared, a: &Active, source: &Source, elapsed: Duration) -> Option<RecordingStopReason> {
    if a.full {
        Some(RecordingStopReason::SizeLimit)
    } else if a.picture_changed {
        Some(RecordingStopReason::StreamChanged)
    } else if source.is_private() {
        Some(RecordingStopReason::Privacy)
    } else if sh.paused.load(std::sync::atomic::Ordering::Relaxed) {
        Some(RecordingStopReason::DiskFull)
    } else if elapsed >= MAX_MANUAL {
        Some(RecordingStopReason::TimeLimit)
    } else {
        None
    }
}

async fn run_manual(
    sh: &Shared,
    mut active: Active,
    source: &Source,
    mut frames: broadcast::Receiver<Arc<VideoFrame>>,
    sound: broadcast::Receiver<Arc<AacFrame>>,
    mut stop: watch::Receiver<bool>,
) {
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut sound = (active.audio.is_some() || active.sound_from.is_some()).then_some(sound);
    // Privacy mode, the time and size limits and a full disk end a manual
    // recording; what was recorded before is kept.
    while !*stop.borrow_and_update() && stopped_by_itself(sh, &active, source, active.started.elapsed()).is_none() && !active.failed {
        tokio::select! {
            biased;
            result = stop.changed() => if result.is_err() { break; },
            a = next_aac(sound.as_mut()) => match a {
                Ok(a) => active.push_audio(a),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => sound = None,
            },
            _ = tick.tick() => {
                if active.check_stall(sh) {
                    info!(clip = %active.clip_id, "no video from the camera; waiting");
                    sh.announce(&active.clip_id);
                }
            },
            frame = frames.recv() => match frame {
                Ok(_) if source.is_private() => break,
                Ok(frame) => {
                    let began = !active.capturing;
                    if accept_frame(sh, &mut active, frame) {
                        if began && active.capturing {
                            info!(clip = %active.clip_id, "capturing");
                        }
                        sh.announce(&active.clip_id);
                    }
                }
                // Frames were lost: the GOP they belonged to is dropped and
                // the recording goes on from the next keyframe. Everything
                // written so far stays.
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    warn!(clip = %active.clip_id, lost = n, "recording fell behind; frames lost");
                    active.lost_frames();
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
    if !*stop.borrow()
        && let Some(reason) = stopped_by_itself(sh, &active, source, active.started.elapsed())
    {
        info!(clip = %active.clip_id, ?reason, "manual recording stopped by itself");
        let _ = sh.ws.send(WsMessage::RecordingStopped {
            camera_id: active.camera_id.clone(),
            clip_id: active.clip_id.clone(),
            reason,
        });
    }
    finish_clip(sh, active);
}

impl Active {
    /// No frame for [`CAPTURE_STALL`]: not capturing until frames come
    /// back. True when that changed (announce the clip).
    fn check_stall(&mut self, sh: &Shared) -> bool {
        if !self.capturing || self.last_frame.is_none_or(|t| t.elapsed() < CAPTURE_STALL) {
            return false;
        }
        self.capturing = false;
        sh.set_capturing(&self.clip_id, false);
        true
    }

    /// A sound frame of the clip's stream: placed with its video, or kept
    /// until the first keyframe says what the track is.
    fn push_audio(&mut self, f: Arc<AacFrame>) {
        if let Some(sound) = self.audio.as_mut() {
            sound.push(f);
        } else if self.sound_from.is_some() {
            self.early_sound.push_back(f);
            while self.early_sound.len() > 512 {
                self.early_sound.pop_front();
            }
        }
    }

    /// Frames were lost: drop the GOP they belonged to and wait for the
    /// next keyframe.
    fn lost_frames(&mut self) {
        self.pending.clear();
        self.resync = true;
    }
}

/// Keep frames from the latest keyframe that is at least PREROLL old.
fn push_preroll(buf: &mut VecDeque<Arc<VideoFrame>>, frame: &Arc<VideoFrame>) {
    if buf.is_empty() && !frame.keyframe {
        return;
    }
    buf.push_back(Arc::clone(frame));
    let cutoff = frame.received.checked_sub(PREROLL);
    while let Some(cut) = cutoff {
        // If the second keyframe is already older than the cutoff, the first GOP can go.
        let Some(second) = buf.iter().skip(1).position(|f| f.keyframe).map(|p| p + 1) else {
            break;
        };
        if buf[second].received <= cut {
            buf.drain(..second);
        } else {
            break;
        }
    }
    // Hard cap if a camera stops sending keyframes.
    while buf.len() > 600 {
        buf.pop_front();
        while buf.front().is_some_and(|f| !f.keyframe) {
            buf.pop_front();
        }
    }
}

/// Pre-roll frames older than this are stale (the camera's video stopped
/// while events kept coming): a clip never starts from them.
const STALE_PREROLL: Duration = Duration::from_secs(5);

/// Pre-roll frames that are recent enough to use, from a keyframe on.
fn fresh_frames(preroll: &VecDeque<Arc<VideoFrame>>, now: Instant) -> Vec<Arc<VideoFrame>> {
    let fresh_from = now.checked_sub(STALE_PREROLL);
    preroll
        .iter()
        .filter(|f| fresh_from.is_none_or(|t| f.received >= t))
        .skip_while(|f| !f.keyframe)
        .cloned()
        .collect()
}

/// A new clip, from the fresh part of `preroll`. A `manual` one (Record) is
/// kept and has no pre-roll. With `audio`, the clip keeps the sound of that
/// source, starting with what's been heard (the sound's pre-roll).
fn start_clip(
    sh: &Shared,
    camera_id: &str,
    preroll: &VecDeque<Arc<VideoFrame>>,
    size: (u16, u16),
    manual: bool,
    audio: Option<(Source, &VecDeque<Arc<AacFrame>>)>,
) -> Option<Active> {
    // A full disk: the event is still saved, without a clip.
    if sh.paused.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let fresh = if manual {
        Vec::new()
    } else {
        fresh_frames(preroll, Instant::now())
    };
    let clip_id = camstead_core::ids::new_id();
    let file = std::fs::File::create(sh.clip_path(&clip_id)).ok()?;
    let preroll_ms = match (fresh.first(), fresh.last()) {
        (Some(first), Some(last)) => last.received.duration_since(first.received).as_millis() as i64,
        _ => 0,
    };
    let record = ClipRecord {
        id: clip_id.clone(),
        camera_id: camera_id.to_string(),
        started_at: sh.clock.now() - chrono::Duration::milliseconds(preroll_ms),
        duration_ms: 0,
        size_bytes: 0,
        kinds: Vec::new(),
        kept: manual,
        title: None,
        recording: true,
        thumbnail_event_id: None,
        manual,
        segment: None,
        timelapse: false,
    };
    if let Err(e) = sh.store.insert_clip(&record) {
        warn!("storing clip: {e}");
        drop(file);
        let _ = std::fs::remove_file(sh.clip_path(&clip_id));
        return None;
    }
    info!(camera = %camera_id, clip = %clip_id, preroll_frames = fresh.len(), manual, sound = audio.is_some(), "recording clip");
    let (sound_from, early_sound) = match audio {
        Some((source, heard)) => (Some(source), heard.iter().cloned().collect()),
        None => (None, VecDeque::new()),
    };
    let mut a = Active {
        clip_id,
        camera_id: camera_id.to_string(),
        file,
        writer: Fmp4Writer::new(),
        audio: None,
        sound_from,
        early_sound,
        size,
        init_written: false,
        pending: Vec::new(),
        started: Instant::now(),
        end_after: None,
        hold_until: None,
        frames: 0,
        bytes: 0,
        ticks: 0,
        thumbnail_event: None,
        failed: false,
        limit_bytes: None,
        full: false,
        from_preroll: !fresh.is_empty(),
        capturing: false,
        last_frame: None,
        resync: false,
        avcc: None,
        picture_changed: false,
    };
    for f in fresh {
        // The caller announces the new clip.
        accept_frame(sh, &mut a, f);
    }
    Some(a)
}

/// Add a live frame to an active clip. Until the first keyframe arrives
/// (no fresh pre-roll) frames are dropped; the init segment comes from it.
/// True when the clip changed in a way the apps should hear (capture began
/// or came back, a fragment was written).
fn accept_frame(sh: &Shared, a: &mut Active, frame: Arc<VideoFrame>) -> bool {
    if a.failed || a.full || a.picture_changed {
        return false;
    }
    // A file holds one picture: a keyframe with other parameter sets (a new
    // resolution) ends the clip before it (2026-10-17).
    if frame.keyframe
        && let Some(mine) = &a.avcc
        && VideoConfig::of(&frame).is_some_and(|theirs| &theirs != mine)
    {
        info!(clip = %a.clip_id, "the camera's picture changed; the clip ends here");
        a.picture_changed = true;
        return false;
    }
    if a.resync {
        if !frame.keyframe {
            return false;
        }
        a.resync = false;
    }
    if !a.init_written {
        if !frame.keyframe {
            return false;
        }
        let Some(avcc) = VideoConfig::of(&frame) else {
            return false;
        };
        // The sound track, now that the stream is up.
        if let Some(source) = a.sound_from.take() {
            if let Some(c) = source.audio_config() {
                let track = AudioTrack::from_config(&c);
                a.writer = Fmp4Writer::with_audio(Some(track.clone()));
                let mut sound = ClipAudio::new(track);
                for f in a.early_sound.drain(..) {
                    sound.push(f);
                }
                a.audio = Some(sound);
            }
            a.early_sound.clear();
        }
        // The picture's own size: after a resolution change it's the new
        // one before the hub has read the camera's encoder again.
        let (w, h) = crate::segment::picture_size(&avcc, a.size);
        let init = a.writer.init_segment(&avcc, w, h);
        if let Err(e) = a.file.write_all(&init) {
            a.failed = true;
            warn!(clip = %a.clip_id, "writing clip: {e}");
            return false;
        }
        a.bytes += init.len() as u64;
        a.init_written = true;
        a.avcc = Some(avcc);
        if !a.from_preroll {
            // No usable pre-roll (never for a manual recording): the clip
            // really starts with this frame.
            let _ = sh.store.set_clip_started_at(&a.clip_id, &sh.clock.now());
        }
    }
    let mut changed = false;
    a.last_frame = Some(frame.received);
    if !a.capturing {
        a.capturing = true;
        sh.set_capturing(&a.clip_id, true);
        changed = true;
    }
    if frame.keyframe && !a.pending.is_empty() {
        let next = (!frame.discontinuity).then_some(frame.ts90k);
        flush(a, next);
        if a.failed || a.full {
            return changed;
        }
        // Persist completed fragments as they arrive, so a hub restart can
        // recover useful recording metadata instead of a zero-byte clip.
        if sh.store.update_clip_progress(&a.clip_id, a.ticks / 90, a.bytes, true).is_err() {
            a.failed = true;
            return changed;
        }
        changed = true;
    }
    a.pending.push(frame);
    changed
}

/// Even frame durations for a GOP: the camera's capture timestamps jitter
/// (9000 nominal, but 123 then 14812 happen), which makes playback stutter.
/// The GOP keeps its real total length, so clips stay in step with time.
pub(crate) fn smooth_durations(frames: &[Arc<VideoFrame>], next_ts: Option<u64>) -> Vec<u32> {
    let n = frames.len() as u64;
    if n == 0 {
        return Vec::new();
    }
    let first = frames[0].ts90k;
    let clean = frames.iter().skip(1).all(|f| !f.discontinuity && f.ts90k >= first);
    let span = match (next_ts, frames.last()) {
        (Some(next), _) if clean && next > first => Some(next - first),
        (None, Some(last)) if clean && n > 1 && last.ts90k > first => Some((last.ts90k - first) * n / (n - 1)),
        _ => None,
    };
    // Sane range: between 2 fps and 60 fps on average.
    let total = span.filter(|s| *s >= n * 1500 && *s <= n * 45_000).unwrap_or(n * DEFAULT_TICKS);
    let (per, extra) = (total / n, total % n);
    (0..n).map(|i| (per + u64::from(i < extra)) as u32).collect()
}

fn flush(a: &mut Active, next_ts: Option<u64>) {
    if a.pending.is_empty() {
        return;
    }
    let durations = smooth_durations(&a.pending, next_ts);
    let samples: Vec<Sample> = a
        .pending
        .iter()
        .zip(durations)
        .map(|(f, duration)| Sample {
            annexb: f.data.to_vec(),
            keyframe: f.keyframe,
            duration,
        })
        .collect();
    // The sound that goes with this GOP, by its timestamps.
    let start = a.writer.decode_time();
    let ticks: u64 = samples.iter().map(|s| u64::from(s.duration)).sum();
    let first = &a.pending[0];
    let audio = match a.audio.as_mut() {
        Some(s) => s.take(first.session, first.ts90k, start, start + ticks),
        None => Vec::new(),
    };
    let at = a.audio.as_mut().and_then(ClipAudio::run_start);
    let fragment = a.writer.fragment_av_at(&samples, &audio, at);
    if a.limit_bytes.is_some_and(|max| a.bytes + fragment.len() as u64 > max) {
        a.full = true;
        a.pending.clear();
        return;
    }
    if let Err(e) = a.file.write_all(&fragment) {
        a.failed = true;
        warn!(clip = %a.clip_id, "writing clip: {e}");
        a.pending.clear();
        return;
    }
    a.bytes += fragment.len() as u64;
    a.ticks += samples.iter().map(|s| u64::from(s.duration)).sum::<u64>();
    a.frames += samples.len() as u64;
    a.pending.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(seq: u64, keyframe: bool, at: Instant) -> Arc<VideoFrame> {
        Arc::new(VideoFrame {
            seq,
            data: Arc::from(&[0u8][..]),
            keyframe,
            ts90k: seq * 9000,
            received: at,
            discontinuity: false,
            session: 0,
            codec: camstead_media::VideoCodec::H264,
        })
    }

    #[test]
    fn preroll_keeps_a_whole_gop_at_least_3_s_old() {
        let t0 = Instant::now();
        let mut buf = VecDeque::new();
        // 10 fps, keyframe every second, 6 seconds.
        for i in 0..60u64 {
            push_preroll(&mut buf, &frame(i, i % 10 == 0, t0 + Duration::from_millis(i * 100)));
        }
        assert!(buf.front().unwrap().keyframe, "starts on a keyframe");
        let span = buf.back().unwrap().received - buf.front().unwrap().received;
        assert!(span >= PREROLL && span < PREROLL + Duration::from_secs(1), "{span:?}");
    }

    #[test]
    fn durations_are_even_and_keep_the_gop_length() {
        let t0 = Instant::now();
        // Jittery camera timestamps inside one second.
        let ts = [0u64, 8091, 15320, 26040, 36859, 37268, 44040, 51346, 62462, 72211];
        let frames: Vec<_> = ts
            .iter()
            .enumerate()
            .map(|(i, t)| {
                Arc::new(VideoFrame {
                    seq: i as u64,
                    data: Arc::from(&[0u8][..]),
                    keyframe: i == 0,
                    ts90k: *t,
                    received: t0,
                    discontinuity: false,
                    session: 0,
                    codec: camstead_media::VideoCodec::H264,
                })
            })
            .collect();
        let d = smooth_durations(&frames, Some(90_000));
        assert_eq!(d.iter().map(|x| u64::from(*x)).sum::<u64>(), 90_000);
        assert!(d.iter().all(|x| *x == 9000));
        // Without the next keyframe: estimated from the frames we have.
        let d = smooth_durations(&frames, None);
        assert!(d.iter().all(|x| (8000..=8100).contains(x)), "{d:?}");
        // Nonsense spans fall back to 10 fps.
        assert!(smooth_durations(&frames, Some(10)).iter().all(|x| *x == 9000));
    }

    #[test]
    fn stale_preroll_is_never_used() {
        let t0 = Instant::now();
        let mut buf = VecDeque::new();
        for i in 0..40u64 {
            buf.push_back(frame(i, i % 10 == 0, t0 + Duration::from_millis(i * 100)));
        }
        // Right after the last frame: all of it is fresh.
        assert_eq!(fresh_frames(&buf, t0 + Duration::from_millis(4000)).len(), 40);
        // The camera went quiet a minute ago: nothing is usable.
        assert!(fresh_frames(&buf, t0 + Duration::from_secs(60)).is_empty());
        // Partly stale: what remains starts at a keyframe.
        let part = fresh_frames(&buf, t0 + Duration::from_millis(7500));
        assert!(part.first().unwrap().keyframe && part.len() == 10, "{}", part.len());
    }

    #[test]
    fn preroll_ignores_frames_before_the_first_keyframe() {
        let t0 = Instant::now();
        let mut buf = VecDeque::new();
        push_preroll(&mut buf, &frame(1, false, t0));
        assert!(buf.is_empty());
    }

    // ------------------------------------------------ manual recording

    use camstead_core::clock::FakeClock;

    /// A frame the muxer accepts: a keyframe carries SPS, PPS and an IDR
    /// slice, other frames a non-IDR slice. 10 fps.
    fn video(seq: u64, keyframe: bool, at: Instant) -> Arc<VideoFrame> {
        let data: &[u8] = if keyframe {
            &[
                0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e, 0xab, 0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80, 0, 0, 0, 1, 0x65, 0x88, 0x84,
            ]
        } else {
            &[0, 0, 0, 1, 0x41, 0x9a, 0x02]
        };
        Arc::new(VideoFrame {
            seq,
            data: Arc::from(data),
            keyframe,
            ts90k: seq * 9000,
            received: at,
            discontinuity: false,
            session: 0,
            codec: camstead_media::VideoCodec::H264,
        })
    }

    fn at(s: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc)
    }

    fn recorder(clock: Arc<FakeClock>) -> Recorder {
        let dir = std::env::temp_dir().join(format!("camstead-recorder-{}", camstead_core::ids::new_id()));
        let store = Arc::new(Store::open_in_memory().unwrap());
        Recorder::new(store, clock, broadcast::channel(64).0, &dir, 30)
    }

    fn api(sh: &Shared, id: &str) -> Clip {
        sh.to_api(&sh.store.clip(id).unwrap().unwrap())
    }

    #[test]
    fn manual_capture_begins_at_the_first_keyframe_after_the_press() {
        let press = at("2026-10-13T18:00:00Z");
        let clock = Arc::new(FakeClock::new(press));
        let rec = recorder(Arc::clone(&clock));
        let sh = &rec.shared;
        let mut ws = sh.ws.subscribe();
        let mut a = start_clip(sh, "cam", &VecDeque::new(), (896, 512), true, None).unwrap();
        let id = a.clip_id.clone();
        let clip = api(sh, &id);
        assert!(clip.manual && clip.kept && clip.recording, "{clip:?}");
        assert!(!clip.capturing, "nothing is captured yet: the app shows Starting");
        assert_eq!(clip.started_at, press);

        // The rest of a GOP that began before the press is never written.
        let now = Instant::now();
        for seq in 1..5 {
            assert!(!accept_frame(sh, &mut a, video(seq, false, now)));
        }
        assert!(!api(sh, &id).capturing);
        assert!(ws.try_recv().is_err(), "nothing to announce");

        // The camera's next keyframe, 0.8 s after the press: capture
        // begins, and the clip starts there.
        clock.advance(chrono::Duration::milliseconds(800));
        assert!(accept_frame(sh, &mut a, video(10, true, now)), "announced");
        let clip = api(sh, &id);
        assert!(clip.capturing);
        assert_eq!(clip.started_at, press + chrono::Duration::milliseconds(800));
        assert_eq!(clip.duration_ms, 0, "no fragment is complete yet");

        // Two seconds of video, then Stop.
        for seq in 11..30 {
            accept_frame(sh, &mut a, video(seq, seq % 10 == 0, now));
        }
        assert_eq!(api(sh, &id).duration_ms, 1000, "the first GOP is stored as it completes");
        finish_clip(sh, a);
        let done = api(sh, &id);
        assert!(!done.recording && !done.capturing && done.manual && done.kept);
        assert_eq!(done.duration_ms, 2000);
        let data = std::fs::read(sh.clip_path(&id)).unwrap();
        assert_eq!(camstead_media::mp4::duration_ticks(&data), 180_000, "the file holds both GOPs");
    }

    #[test]
    fn a_camera_that_stops_sending_is_not_capturing_until_it_comes_back() {
        let clock = Arc::new(FakeClock::new(at("2026-10-13T18:00:00Z")));
        let rec = recorder(clock);
        let sh = &rec.shared;
        let mut a = start_clip(sh, "cam", &VecDeque::new(), (896, 512), true, None).unwrap();
        let id = a.clip_id.clone();
        let long_ago = Instant::now().checked_sub(CAPTURE_STALL + Duration::from_millis(500)).unwrap();
        assert!(accept_frame(sh, &mut a, video(0, true, long_ago)));
        assert!(api(sh, &id).capturing);
        assert!(a.check_stall(sh), "no frame for over 2 s: announced");
        assert!(!api(sh, &id).capturing);
        assert!(!a.check_stall(sh), "said once");
        assert!(accept_frame(sh, &mut a, video(1, false, Instant::now())), "frames are back");
        assert!(api(sh, &id).capturing);
        assert!(!a.check_stall(sh));
    }

    #[test]
    fn lost_frames_cost_their_gop_not_the_recording() {
        let clock = Arc::new(FakeClock::new(at("2026-10-13T18:00:00Z")));
        let rec = recorder(clock);
        let sh = &rec.shared;
        let mut a = start_clip(sh, "cam", &VecDeque::new(), (896, 512), true, None).unwrap();
        let id = a.clip_id.clone();
        let now = Instant::now();
        for seq in 0..15 {
            accept_frame(sh, &mut a, video(seq, seq % 10 == 0, now));
        }
        // The receiver lagged: frames 15–16 never arrived.
        a.lost_frames();
        for seq in 17..20 {
            assert!(
                !accept_frame(sh, &mut a, video(seq, false, now)),
                "{seq} can't decode without 15–16"
            );
        }
        for seq in 20..30 {
            accept_frame(sh, &mut a, video(seq, seq % 10 == 0, now));
        }
        finish_clip(sh, a);
        let done = api(sh, &id);
        assert_eq!(done.duration_ms, 2000, "the first GOP and the one after the loss");
        assert!(!done.recording);
    }

    #[test]
    fn event_clips_from_a_preroll_capture_at_once_and_keep_their_start() {
        let now_utc = at("2026-10-13T18:00:00Z");
        let clock = Arc::new(FakeClock::new(now_utc));
        let rec = recorder(clock);
        let sh = &rec.shared;
        let t0 = Instant::now().checked_sub(Duration::from_millis(1900)).unwrap();
        let preroll: VecDeque<_> = (0..20u64)
            .map(|i| video(i, i % 10 == 0, t0 + Duration::from_millis(i * 100)))
            .collect();
        let a = start_clip(sh, "cam", &preroll, (896, 512), false, None).unwrap();
        let clip = api(sh, &a.clip_id);
        assert!(clip.capturing && !clip.manual && !clip.kept);
        assert_eq!(
            clip.started_at,
            now_utc - chrono::Duration::milliseconds(1900),
            "the pre-roll's first frame"
        );
        finish_clip(sh, a);
    }

    // ------------------------------------------------ sound and limits (2026-10-17)

    /// A stream (nothing connected) whose SDP has 16 kHz mono AAC-LC, the
    /// E1 Pro's; `None`: still connecting.
    fn sound_source(sound: bool) -> Source {
        let s = Source::new(camstead_media::SourceConfig {
            label: "cam/sub".into(),
            url: "rtsp://127.0.0.1:9/sub".into(),
            username: String::new(),
            password: String::new(),
        });
        if sound {
            s.set_audio_config(camstead_media::audio::AudioConfig::parse(&[0x14, 0x08]));
        }
        s
    }

    fn sound_of(data: &[u8]) -> Vec<u32> {
        let silent = camstead_media::audio::silent_aac(1).unwrap();
        camstead_media::mp4::sound_samples(data)
            .into_iter()
            .filter(|(_, b)| b.as_slice() != silent)
            .map(|(_, b)| u32::from(b[1]) << 8 | u32::from(b[2]))
            .collect()
    }

    /// AAC frame `n` (64 ms, from camera time 0), arriving 100 ms after it began.
    fn aac(n: u32, t0: Instant) -> Arc<AacFrame> {
        let ts90k = u64::from(n) * 5760;
        Arc::new(AacFrame {
            data: Arc::from(&[0xa0, (n >> 8) as u8, n as u8][..]),
            ts90k,
            ts: ts90k * 16 / 90,
            sample_rate: 16_000,
            channels: 1,
            codec: camstead_media::audio::AudioCodec::Aac,
            received: t0 + Duration::from_millis(u64::from(n) * 64 + 100),
            session: 0,
        })
    }

    #[test]
    fn an_event_clip_keeps_the_sound_heard_with_its_preroll_in_step() {
        let clock = Arc::new(FakeClock::new(at("2026-10-17T18:00:00Z")));
        let rec = recorder(clock);
        let sh = &rec.shared;
        let t0 = Instant::now().checked_sub(Duration::from_millis(1900)).unwrap();
        // 2 s of pre-roll (frames 0–19) and the sound heard meanwhile.
        let preroll: VecDeque<_> = (0..20u64)
            .map(|i| video(i, i % 10 == 0, t0 + Duration::from_millis(i * 100)))
            .collect();
        let heard: VecDeque<_> = (0..28).map(|n| aac(n, t0)).collect();
        let mut a = start_clip(sh, "cam", &preroll, (896, 512), false, Some((sound_source(true), &heard))).unwrap();
        // A second more of both, live.
        for n in 28..44 {
            a.push_audio(aac(n, t0));
        }
        for i in 20..30u64 {
            accept_frame(sh, &mut a, video(i, i % 10 == 0, t0 + Duration::from_millis(i * 100)));
        }
        let id = a.clip_id.clone();
        finish_clip(sh, a);
        let done = api(sh, &id);
        let data = std::fs::read(sh.clip_path(&id)).unwrap();
        assert_eq!(data.len() as u64, done.size_bytes);
        assert_eq!(camstead_media::mp4::duration_ticks(&data), 3 * 90_000);
        // Every frame heard plays within half a frame of its picture; the
        // tail after the last frame heard is silence up to the video's end.
        let silent = camstead_media::audio::silent_aac(1).unwrap();
        let mut real = vec![];
        for (at, bytes) in camstead_media::mp4::sound_samples(&data) {
            if bytes == silent {
                continue;
            }
            let n = u32::from(bytes[1]) << 8 | u32::from(bytes[2]);
            let plays = (at / 16) as i64;
            assert!((plays - i64::from(n) * 64).abs() <= 1, "frame {n} plays at {plays} ms");
            real.push(n);
        }
        assert_eq!(real, (0..44).collect::<Vec<_>>(), "each frame once, in order");
        let sound_ms = (camstead_media::mp4::audio_samples(&data) / 16) as i64;
        assert!((3000 - sound_ms) < 64 && sound_ms - 3000 <= 32, "{sound_ms}");
    }

    #[test]
    fn a_recording_whose_stream_is_still_connecting_gets_its_sound_at_the_first_keyframe() {
        // HD: main connects only when the recording asks for it, so at the
        // press nobody knows its sound yet (2026-10-17: a 30-minute HD
        // recording came out silent).
        let clock = Arc::new(FakeClock::new(at("2026-10-17T18:00:00Z")));
        let rec = recorder(clock);
        let sh = &rec.shared;
        let main = sound_source(false);
        let none = VecDeque::new();
        let mut a = start_clip(sh, "cam", &VecDeque::new(), (1280, 720), true, Some((main.clone(), &none))).unwrap();
        let t0 = Instant::now();
        // The stream is up: its SDP had sound, and sound arrives before the
        // first keyframe.
        main.set_audio_config(camstead_media::audio::AudioConfig::parse(&[0x14, 0x08]));
        for n in 0..3 {
            a.push_audio(aac(n, t0));
        }
        for i in 0..20u64 {
            if i == 10 {
                for n in 3..32 {
                    a.push_audio(aac(n, t0));
                }
            }
            accept_frame(sh, &mut a, video(i, i % 10 == 0, t0 + Duration::from_millis(i * 100)));
        }
        let id = a.clip_id.clone();
        finish_clip(sh, a);
        let data = std::fs::read(sh.clip_path(&id)).unwrap();
        let (_, init) = camstead_media::mp4::parse_init(&data).unwrap();
        assert_eq!(init.audio.map(|t| t.sample_rate), Some(16_000), "a sound track");
        // Frame 31 (1.984–2.048 s) would end past the video's 2 s by more than
        // half a frame.
        assert_eq!(sound_of(&data), (0..31).collect::<Vec<_>>(), "with what was heard");
        // A stream with no sound at all: video only.
        let silent = sound_source(false);
        let mut b = start_clip(sh, "cam", &VecDeque::new(), (896, 512), true, Some((silent, &none))).unwrap();
        for i in 0..20u64 {
            accept_frame(sh, &mut b, video(i, i % 10 == 0, t0));
        }
        let id = b.clip_id.clone();
        finish_clip(sh, b);
        let data = std::fs::read(sh.clip_path(&id)).unwrap();
        assert!(camstead_media::mp4::parse_init(&data).unwrap().1.audio.is_none());
    }

    #[test]
    fn a_clip_without_sound_has_one_track() {
        let clock = Arc::new(FakeClock::new(at("2026-10-17T18:00:00Z")));
        let rec = recorder(clock);
        let sh = &rec.shared;
        // The camera's plan leaves sound out.
        rec.set_camera_plan("cam", true, 7, false);
        let source = Source::new(camstead_media::SourceConfig {
            label: "cam/sub".into(),
            url: "rtsp://127.0.0.1:9/sub".into(),
            username: String::new(),
            password: String::new(),
        });
        assert!(sh.sound_from("cam", &source).is_none());
        let mut a = start_clip(sh, "cam", &VecDeque::new(), (896, 512), true, None).unwrap();
        let now = Instant::now();
        for i in 0..20u64 {
            accept_frame(sh, &mut a, video(i, i % 10 == 0, now));
        }
        let id = a.clip_id.clone();
        finish_clip(sh, a);
        let data = std::fs::read(sh.clip_path(&id)).unwrap();
        let (_, init) = camstead_media::mp4::parse_init(&data).unwrap();
        assert!(init.audio.is_none());
        assert_eq!(camstead_media::mp4::audio_samples(&data), 0);
    }

    /// A keyframe of a real picture size (`sps` hex), or a P frame.
    fn picture(sps: &str, seq: u64, keyframe: bool, at: Instant) -> Arc<VideoFrame> {
        let mut data = vec![0, 0, 0, 1];
        if keyframe {
            data.extend((0..sps.len()).step_by(2).map(|i| u8::from_str_radix(&sps[i..i + 2], 16).unwrap()));
            data.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80, 0, 0, 0, 1, 0x65, 0x88, 0x84]);
        } else {
            data.extend_from_slice(&[0x41, 0x9a, 0x02]);
        }
        Arc::new(VideoFrame {
            seq,
            data: Arc::from(data),
            keyframe,
            ts90k: seq * 9000,
            received: at,
            discontinuity: false,
            session: 0,
            codec: camstead_media::VideoCodec::H264,
        })
    }

    const SPS_896: &str = "67640033ac1514a0e010684000013d800018ce";
    const SPS_640: &str = "67640016acd940a02ff97011000003000100000300140f162d96";

    #[tokio::test]
    async fn a_new_picture_stops_a_manual_recording_and_says_so() {
        // 2026-10-17: the camera's resolution changed while recording.
        let clock = Arc::new(FakeClock::new(at("2026-10-17T18:00:00Z")));
        let rec = recorder(clock);
        let sh = rec.shared.clone();
        let mut ws = sh.ws.subscribe();
        let source = sound_source(false);
        let a = start_clip(&sh, "cam", &VecDeque::new(), (640, 360), true, None).unwrap();
        let id = a.clip_id.clone();
        let (frames, rx) = broadcast::channel(64);
        let (_sound, sound_rx) = broadcast::channel(8);
        let (_stop, stop) = watch::channel(false);
        let task = tokio::spawn({
            let (sh, source) = (sh.clone(), source.clone());
            async move { run_manual(&sh, a, &source, rx, sound_rx, stop).await }
        });
        let now = Instant::now();
        for i in 0..25u64 {
            frames.send(picture(SPS_896, i, i % 10 == 0, now)).unwrap();
        }
        frames.send(picture(SPS_640, 25, true, now)).unwrap();
        tokio::time::timeout(Duration::from_secs(2), task).await.unwrap().unwrap();
        let mut said = None;
        while let Ok(m) = ws.try_recv() {
            if let WsMessage::RecordingStopped { clip_id, reason, .. } = m {
                said = Some((clip_id, reason));
            }
        }
        assert_eq!(said, Some((id.clone(), RecordingStopReason::StreamChanged)));
        let done = api(&sh, &id);
        assert!(!done.recording && done.duration_ms >= 2000, "{done:?}");
        // The file is the old picture's, its size from its own SPS.
        let data = std::fs::read(rec.clip_path(&id)).unwrap();
        let (_, init) = camstead_media::mp4::parse_init(&data).unwrap();
        assert_eq!((init.width, init.height), (896, 512));
    }

    #[test]
    fn an_event_clip_ends_where_the_picture_changes_and_the_preroll_starts_over() {
        let clock = Arc::new(FakeClock::new(at("2026-10-17T18:00:00Z")));
        let rec = recorder(clock);
        let sh = &rec.shared;
        let now = Instant::now();
        let mut a = start_clip(sh, "cam", &VecDeque::new(), (896, 512), false, None).unwrap();
        for i in 0..15u64 {
            accept_frame(sh, &mut a, picture(SPS_896, i, i % 10 == 0, now));
        }
        assert!(!a.picture_changed);
        assert!(!accept_frame(sh, &mut a, picture(SPS_640, 15, true, now)), "not written");
        assert!(a.picture_changed);
        // Nothing more goes in.
        assert!(!accept_frame(sh, &mut a, picture(SPS_640, 16, false, now)));
        // The pre-roll keeps only the new picture.
        let mut preroll = VecDeque::new();
        let (mut active, mut on_fallback) = (None, false);
        let source = sound_source(false);
        for i in 0..15u64 {
            take_frame(
                sh,
                &mut preroll,
                &mut active,
                &mut on_fallback,
                false,
                &source,
                picture(SPS_896, i, i % 10 == 0, now),
            );
        }
        take_frame(
            sh,
            &mut preroll,
            &mut active,
            &mut on_fallback,
            false,
            &source,
            picture(SPS_640, 15, true, now),
        );
        assert_eq!(preroll.len(), 1);
        assert_eq!(camstead_media::sps::keyframe_dimensions(&preroll[0].data), Some((640, 360)));
        finish_clip(sh, a);
    }

    #[tokio::test]
    async fn a_manual_recording_that_stops_by_itself_says_why_on_the_websocket() {
        let clock = Arc::new(FakeClock::new(at("2026-10-17T18:00:00Z")));
        let rec = recorder(clock);
        let sh = rec.shared.clone();
        let mut ws = sh.ws.subscribe();
        let source = sound_source(false);
        let a = start_clip(&sh, "cam", &VecDeque::new(), (896, 512), true, None).unwrap();
        let id = a.clip_id.clone();
        let (frames, rx) = broadcast::channel(64);
        let (_sound, sound_rx) = broadcast::channel(8);
        let (_stop, stop) = watch::channel(false);
        let task = tokio::spawn({
            let (sh, source) = (sh.clone(), source.clone());
            async move { run_manual(&sh, a, &source, rx, sound_rx, stop).await }
        });
        let now = Instant::now();
        for i in 0..15u64 {
            frames.send(video(i, i % 10 == 0, now)).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        // The disk fills: it stops within a tick, keeps what it has, says why.
        rec.set_paused(true);
        tokio::time::timeout(Duration::from_secs(2), task).await.unwrap().unwrap();
        let mut said = None;
        while let Ok(m) = ws.try_recv() {
            if let WsMessage::RecordingStopped { clip_id, reason, .. } = m {
                said = Some((clip_id, reason));
            }
        }
        assert_eq!(said, Some((id.clone(), RecordingStopReason::DiskFull)));
        let done = api(&sh, &id);
        assert!(!done.recording && done.manual && done.duration_ms >= 1000, "{done:?}");
    }

    #[test]
    fn a_manual_recording_says_why_it_stopped_by_itself() {
        let clock = Arc::new(FakeClock::new(at("2026-10-17T18:00:00Z")));
        let rec = recorder(clock);
        let sh = &rec.shared;
        let source = Source::new(camstead_media::SourceConfig {
            label: "cam/sub".into(),
            url: "rtsp://127.0.0.1:9/sub".into(),
            username: String::new(),
            password: String::new(),
        });
        let mut a = start_clip(sh, "cam", &VecDeque::new(), (896, 512), true, None).unwrap();
        assert_eq!(stopped_by_itself(sh, &a, &source, Duration::from_secs(60)), None, "still going");
        assert_eq!(
            stopped_by_itself(sh, &a, &source, MAX_MANUAL),
            Some(RecordingStopReason::TimeLimit),
            "30 minutes"
        );
        rec.set_paused(true);
        assert_eq!(
            stopped_by_itself(sh, &a, &source, Duration::ZERO),
            Some(RecordingStopReason::DiskFull)
        );
        rec.set_paused(false);
        source.set_private(true);
        assert_eq!(
            stopped_by_itself(sh, &a, &source, Duration::ZERO),
            Some(RecordingStopReason::Privacy)
        );
        source.set_private(false);
        // The next fragment would pass the size limit: it isn't written.
        a.limit_bytes = Some(a.bytes + 10);
        let now = Instant::now();
        for i in 0..11u64 {
            accept_frame(sh, &mut a, video(i, i % 10 == 0, now));
        }
        assert!(a.full);
        assert_eq!(
            stopped_by_itself(sh, &a, &source, Duration::ZERO),
            Some(RecordingStopReason::SizeLimit)
        );
        finish_clip(sh, a);
        assert_eq!(rec.manual_status("cam", "phone", true).unwrap().limit_seconds, 1800);
    }
}
