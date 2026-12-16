//! Time lapse, built by the hub for any camera with no re-encoding (ADR
//! 0039, `contracts/hub-api.md` → "Time lapse"; the settings and the
//! sampling are `camstead_core::timelapse`).
//!
//! - **How:** a writer per camera takes the stream's first keyframe at or
//!   after each interval (`Sampler`; a keyframe decodes on its own) and
//!   writes it as one frame of a fragmented MP4 (`camstead_media::mp4`,
//!   one fragment a frame), every frame `90000 / fps` ticks long. A
//!   keyframe whose parameter sets differ from the file's (a camera that
//!   changed its encoder: a new resolution) wouldn't decode with the
//!   file's: the clip ends there and the run goes on in a new clip
//!   (2026-10-17).
//! - **Where:** the file is a clip (`clips/<id>.mp4`, `timelapse`, kept),
//!   `recording` until it ends, so History lists it, `GET /v1/clips/{id}`
//!   plays it while it grows, and the storage target copies it once done.
//! - **Streams:** on a camera that serves one stream at a time (the E1
//!   family) a Standard time lapse holds nothing: it takes sub's keyframes
//!   while sub flows. Anything else holds its stream while it runs.
//! - **When:** by hand (start, stop), or every day at a local time
//!   (`daily_due`, checked every few seconds; the last day started is kept
//!   in `meta`). A run is kept in `meta` too, so a restarted hub goes on
//!   with the same file.

use std::collections::{BTreeMap, HashMap};
use std::io::{Seek, Write as _};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use camstead_core::api::{AuditAction, StreamId, WsMessage};
use camstead_core::clock::Clock;
use camstead_core::timelapse::{MAX_BYTES, Sampler, Timelapse, TimelapseRun, TimelapseSettings, daily_due};
use camstead_media::mp4::{Fmp4Writer, Sample, VideoConfig};
use camstead_media::{MediaEngine, Source, SourceKey, VideoCodec, VideoFrame};
use camstead_store::{ClipRecord, Store};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::cameras::CameraManager;
use crate::error::{ApiError, ApiResult};
use crate::recorder::Recorder;
use crate::state::AppState;

const META_SETTINGS: &str = "timelapse";
const META_RUNS: &str = "timelapse_running";
const META_DAILY: &str = "timelapse_daily";
const TICK: Duration = Duration::from_secs(1);
const SCHEDULE_EVERY: Duration = Duration::from_secs(5);
/// A frame came within this many intervals: capturing.
const CAPTURING_INTERVALS: i64 = 2;
/// The camera's picture for the clip's thumbnail.
const THUMB_WAIT: Duration = Duration::from_secs(8);

/// A run as kept in `meta` (a restart goes on with it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    clip_id: String,
    #[serde(with = "camstead_core::time")]
    started_at: DateTime<Utc>,
    #[serde(with = "camstead_core::time")]
    ends_at: DateTime<Utc>,
    stream: StreamId,
    scheduled: bool,
    interval_seconds: u32,
    fps: u32,
    /// The file's parameter sets (hex), once it has a frame: its avcC
    /// record for H.264, or its hvcC record for H.265 (ADR 0049).
    #[serde(default)]
    avcc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hvcc: Option<String>,
    /// When the next frame is due (ms since the epoch).
    #[serde(default)]
    next_ms: Option<i64>,
}

impl Saved {
    /// The file's video configuration, once it has a frame.
    fn video(&self) -> Option<VideoConfig> {
        let unhex = |h: &str| {
            (0..h.len())
                .step_by(2)
                .map(|i| h.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok()))
                .collect::<Option<Vec<u8>>>()
        };
        match (&self.hvcc, &self.avcc) {
            (Some(h), _) => unhex(h).map(VideoConfig::Hevc),
            (None, Some(a)) => unhex(a).map(VideoConfig::Avc),
            (None, None) => None,
        }
    }

    fn has_video(&self) -> bool {
        self.avcc.is_some() || self.hvcc.is_some()
    }

    fn set_video(&mut self, video: &VideoConfig) {
        match video {
            VideoConfig::Avc(r) => self.avcc = Some(hex_of(r)),
            VideoConfig::Hevc(r) => self.hvcc = Some(hex_of(r)),
        }
    }
}

/// What a running writer tells the API.
#[derive(Debug, Clone, Default)]
struct Live {
    frames: u64,
    last_frame_ms: Option<i64>,
}

struct Run {
    saved: Saved,
    live: Arc<Mutex<Live>>,
    stop: watch::Sender<Stop>,
    task: JoinHandle<()>,
}

/// What a writer is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Run,
    /// Stopped (by hand, or its camera removed): the clip ends.
    End,
    /// The hub is stopping: the file is closed and a restart goes on.
    Pause,
}

pub struct Timelapses {
    store: Arc<Store>,
    cameras: Arc<CameraManager>,
    engine: Arc<MediaEngine>,
    recorder: Arc<Recorder>,
    clock: Arc<dyn Clock>,
    ws: broadcast::Sender<WsMessage>,
    /// Each camera's running writer; a writer that ends by itself takes
    /// itself out.
    runs: Arc<Mutex<HashMap<String, Run>>>,
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Timelapses {
    pub fn new(
        store: Arc<Store>,
        cameras: Arc<CameraManager>,
        engine: Arc<MediaEngine>,
        recorder: Arc<Recorder>,
        clock: Arc<dyn Clock>,
        ws: broadcast::Sender<WsMessage>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            cameras,
            engine,
            recorder,
            clock,
            ws,
            runs: Arc::default(),
        })
    }

    fn map<T: serde::de::DeserializeOwned + Default>(&self, key: &str) -> T {
        self.store
            .meta(key)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    fn put_map<T: Serialize>(&self, key: &str, value: &T) {
        match serde_json::to_string(value) {
            Ok(json) => {
                if let Err(e) = self.store.set_meta(key, &json) {
                    warn!("time lapse: saving {key}: {e}");
                }
            }
            Err(e) => warn!("time lapse: {key}: {e}"),
        }
    }

    pub fn settings(&self, camera_id: &str) -> TimelapseSettings {
        self.map::<BTreeMap<String, TimelapseSettings>>(META_SETTINGS)
            .remove(camera_id)
            .unwrap_or_default()
    }

    fn set_settings(&self, camera_id: &str, settings: TimelapseSettings) {
        let mut all: BTreeMap<String, TimelapseSettings> = self.map(META_SETTINGS);
        all.insert(camera_id.to_string(), settings);
        let known: Vec<String> = self.cameras.list().into_iter().map(|c| c.id).collect();
        all.retain(|id, _| known.contains(id));
        self.put_map(META_SETTINGS, &all);
    }

    fn save_run(&self, camera_id: &str, saved: Option<&Saved>) {
        let mut all: BTreeMap<String, Saved> = self.map(META_RUNS);
        match saved {
            Some(s) => all.insert(camera_id.to_string(), s.clone()),
            None => all.remove(camera_id),
        };
        self.put_map(META_RUNS, &all);
    }

    /// Goes on with the runs a restart interrupted, and starts the daily
    /// ones on time.
    pub fn spawn(self: &Arc<Self>) {
        let saved: BTreeMap<String, Saved> = self.map(META_RUNS);
        let now = self.clock.now();
        for (camera_id, s) in saved {
            let clip = self.store.clip(&s.clip_id).ok().flatten();
            let file = self.recorder.clip_path(&s.clip_id);
            if now < s.ends_at && clip.is_some() && file.exists() && self.cameras.get(&camera_id).is_ok() {
                info!(camera = %camera_id, clip = %s.clip_id, "time lapse: going on after a restart");
                let _ = self
                    .store
                    .update_clip_progress(&s.clip_id, clip.map_or(0, |c| c.duration_ms), file_len(&file), true);
                self.launch(&camera_id, s);
            } else {
                // It ended while the hub was off: what it holds is kept.
                self.save_run(&camera_id, None);
                if clip.is_some_and(|c| c.size_bytes == 0 || c.duration_ms == 0) {
                    let _ = self.recorder.delete(&s.clip_id);
                }
            }
        }
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                me.schedule();
                tokio::time::sleep(SCHEDULE_EVERY).await;
            }
        });
    }

    /// Starts each camera's daily time lapse when it's due.
    fn schedule(&self) {
        let now = self.clock.now();
        let all: BTreeMap<String, TimelapseSettings> = self.map(META_SETTINGS);
        let mut last: BTreeMap<String, NaiveDate> = self.map(META_DAILY);
        let mut changed = false;
        for (camera_id, settings) in all {
            let Some((day, ends_at)) = daily_due(&settings, last.get(&camera_id).copied(), now) else {
                continue;
            };
            last.insert(camera_id.clone(), day);
            changed = true;
            if self.runs.lock().expect("poisoned").contains_key(&camera_id) {
                info!(camera = %camera_id, "time lapse: the daily one waits for the one running");
                continue;
            }
            match self.start(&camera_id, &settings, ends_at, true) {
                Ok(_) => info!(camera = %camera_id, %day, "time lapse: the daily one started"),
                Err(e) => warn!(camera = %camera_id, "time lapse: the daily one didn't start: {}", e.message),
            }
        }
        if changed {
            self.put_map(META_DAILY, &last);
        }
    }

    /// A new time lapse on `camera_id` until `ends_at`.
    fn start(&self, camera_id: &str, settings: &TimelapseSettings, ends_at: DateTime<Utc>, scheduled: bool) -> ApiResult<()> {
        let camera = self.cameras.get(camera_id)?;
        if camera.capabilities.battery {
            return Err(ApiError::conflict("unsupported", "a battery camera would stay awake"));
        }
        if !camera.streams.iter().any(|s| s.id == settings.stream) {
            return Err(ApiError::conflict("unsupported", "the camera has no such stream"));
        }
        self.cameras.ensure_not_private(camera_id)?;
        // A cloud camera's video only with the owner's yes (ADR 0061).
        self.cameras.ensure_cloud_video(camera_id)?;
        if self.recorder.paused() {
            return Err(ApiError::new(
                axum::http::StatusCode::INSUFFICIENT_STORAGE,
                "disk_full",
                "the hub's disk is full",
            ));
        }
        if self.runs.lock().expect("poisoned").contains_key(camera_id) {
            return Ok(());
        }
        let now = self.clock.now();
        let clip_id = camstead_core::ids::new_id();
        let record = ClipRecord {
            id: clip_id.clone(),
            camera_id: camera_id.to_string(),
            started_at: now,
            duration_ms: 0,
            size_bytes: 0,
            kinds: Vec::new(),
            kept: true,
            title: None,
            recording: true,
            thumbnail_event_id: None,
            manual: false,
            segment: None,
            timelapse: true,
        };
        self.store.insert_clip(&record)?;
        let saved = Saved {
            clip_id: clip_id.clone(),
            started_at: now,
            ends_at,
            stream: settings.stream,
            scheduled,
            interval_seconds: settings.interval_seconds,
            fps: settings.fps,
            avcc: None,
            hvcc: None,
            next_ms: None,
        };
        self.save_run(camera_id, Some(&saved));
        self.announce(&clip_id);
        info!(
            camera = %camera.name,
            clip = %clip_id,
            interval = settings.interval_seconds,
            minutes = settings.span_minutes,
            fps = settings.fps,
            stream = settings.stream.as_str(),
            scheduled,
            "time lapse started"
        );
        if camera.capabilities.snapshot {
            let (cameras, path, id) = (Arc::clone(&self.cameras), self.recorder.thumb_path(&clip_id), camera_id.to_string());
            tokio::spawn(async move {
                if let Ok(Ok(jpeg)) = tokio::time::timeout(THUMB_WAIT, cameras.snapshot(&id, StreamId::Sub)).await {
                    let _ = tokio::fs::write(path, &jpeg).await;
                }
            });
        }
        self.launch(camera_id, saved);
        Ok(())
    }

    fn launch(&self, camera_id: &str, saved: Saved) {
        let (stop, stopped) = watch::channel(Stop::Run);
        let live: Arc<Mutex<Live>> = Arc::default();
        // Held while the task starts: one that ends at once still finds
        // itself in the map to take out.
        let mut runs = self.runs.lock().expect("poisoned");
        let ctx = Ctx {
            camera_id: camera_id.to_string(),
            store: Arc::clone(&self.store),
            cameras: Arc::clone(&self.cameras),
            engine: Arc::clone(&self.engine),
            recorder: Arc::clone(&self.recorder),
            clock: Arc::clone(&self.clock),
            ws: self.ws.clone(),
            live: Arc::clone(&live),
            path: self.recorder.clip_path(&saved.clip_id),
            runs: Arc::clone(&self.runs),
        };
        let task = tokio::spawn(write(ctx, saved.clone(), stopped));
        runs.insert(camera_id.to_string(), Run { saved, live, stop, task });
    }

    /// Ends `camera_id`'s time lapse now and waits for its file.
    pub async fn stop(&self, camera_id: &str) {
        let run = self.runs.lock().expect("poisoned").remove(camera_id);
        if let Some(run) = run {
            let _ = run.stop.send(Stop::End);
            let _ = tokio::time::timeout(Duration::from_secs(5), run.task).await;
        }
    }

    /// The hub is stopping: every file is closed (a restart goes on).
    pub async fn shutdown(&self) {
        let runs: Vec<Run> = self.runs.lock().expect("poisoned").drain().map(|(_, r)| r).collect();
        for r in runs {
            let _ = r.stop.send(Stop::Pause);
            let _ = tokio::time::timeout(Duration::from_secs(5), r.task).await;
        }
    }

    /// A camera was removed: its time lapse stops, its settings go.
    pub async fn forget_camera(&self, camera_id: &str) {
        self.stop(camera_id).await;
        let mut all: BTreeMap<String, TimelapseSettings> = self.map(META_SETTINGS);
        if all.remove(camera_id).is_some() {
            self.put_map(META_SETTINGS, &all);
        }
    }

    fn announce(&self, clip_id: &str) {
        if let Ok(Some(c)) = self.store.clip(clip_id) {
            let _ = self.ws.send(WsMessage::Clip {
                clip: self.recorder.to_api(&c),
            });
        }
    }

    /// `GET /v1/cameras/{id}/timelapse`.
    pub fn status(&self, camera_id: &str) -> ApiResult<Timelapse> {
        let camera = self.cameras.get(camera_id)?;
        let now_ms = self.clock.now().timestamp_millis();
        let running = self.runs.lock().expect("poisoned").get(camera_id).map(|r| {
            let live = r.live.lock().expect("poisoned").clone();
            let window = i64::from(r.saved.interval_seconds) * 1000 * CAPTURING_INTERVALS;
            TimelapseRun {
                clip_id: r.saved.clip_id.clone(),
                started_at: r.saved.started_at,
                ends_at: r.saved.ends_at,
                frames: live.frames,
                stream: r.saved.stream,
                scheduled: r.saved.scheduled,
                capturing: live.last_frame_ms.is_some_and(|t| now_ms - t <= window.max(3000)),
            }
        });
        Ok(Timelapse {
            settings: self.settings(camera_id),
            running,
            single_stream: self.engine.is_single_stream(camera_id),
            streams: camera.streams.iter().map(|s| s.id).collect(),
            available: !camera.capabilities.battery,
        })
    }
}

fn file_len(path: &std::path::Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// What a writer needs.
struct Ctx {
    camera_id: String,
    store: Arc<Store>,
    cameras: Arc<CameraManager>,
    engine: Arc<MediaEngine>,
    recorder: Arc<Recorder>,
    clock: Arc<dyn Clock>,
    ws: broadcast::Sender<WsMessage>,
    live: Arc<Mutex<Live>>,
    path: PathBuf,
    runs: Arc<Mutex<HashMap<String, Run>>>,
}

impl Ctx {
    /// The run goes on in a new clip (the camera's picture changed): a
    /// new kept time-lapse clip from now, its file, the run saved with it.
    /// `saved` changes only when that worked.
    fn new_clip(&mut self, saved: &mut Saved, frame_ticks: u32) -> Option<Lapse> {
        let clip_id = camstead_core::ids::new_id();
        let record = ClipRecord {
            id: clip_id.clone(),
            camera_id: self.camera_id.clone(),
            started_at: self.clock.now(),
            duration_ms: 0,
            size_bytes: 0,
            kinds: Vec::new(),
            kept: true,
            title: None,
            recording: true,
            thumbnail_event_id: None,
            manual: false,
            segment: None,
            timelapse: true,
        };
        if let Err(e) = self.store.insert_clip(&record) {
            warn!(camera = %self.camera_id, "time lapse: can't go on in a new clip: {e}");
            return None;
        }
        let path = self.recorder.clip_path(&clip_id);
        let next = Saved {
            clip_id: clip_id.clone(),
            avcc: None,
            hvcc: None,
            ..saved.clone()
        };
        let Ok(lapse) = Lapse::open(&path, &next, frame_ticks) else {
            let _ = self.recorder.delete(&clip_id);
            return None;
        };
        let _ = std::fs::copy(self.recorder.thumb_path(&saved.clip_id), self.recorder.thumb_path(&clip_id));
        info!(camera = %self.camera_id, from = %saved.clip_id, clip = %clip_id, "time lapse: the picture changed; going on in a new clip");
        *saved = next;
        self.path = path;
        if let Some(run) = self.runs.lock().expect("poisoned").get_mut(&self.camera_id) {
            run.saved = saved.clone();
        }
        self.save(saved);
        self.announce(&clip_id);
        Some(lapse)
    }

    /// A finished part of a run that goes on: kept with what it holds,
    /// deleted when it got nothing.
    fn close_part(&self, clip_id: &str, lapse: Lapse) {
        let (frames, ticks, bytes) = (lapse.frames, lapse.ticks, lapse.bytes);
        drop(lapse);
        if frames == 0 {
            let _ = self.recorder.delete(clip_id);
        } else {
            let _ = self.store.update_clip_progress(clip_id, ticks / 90, bytes, false);
            self.announce(clip_id);
        }
    }

    fn size(&self, stream: StreamId) -> (u16, u16) {
        self.cameras
            .get(&self.camera_id)
            .ok()
            .and_then(|c| c.streams.into_iter().find(|s| s.id == stream))
            .map(|s| (s.width.min(u32::from(u16::MAX)) as u16, s.height.min(u32::from(u16::MAX)) as u16))
            .unwrap_or((0, 0))
    }

    fn announce(&self, clip_id: &str) {
        if let Ok(Some(c)) = self.store.clip(clip_id) {
            let _ = self.ws.send(WsMessage::Clip {
                clip: self.recorder.to_api(&c),
            });
        }
    }

    fn save(&self, saved: &Saved) {
        let mut all: BTreeMap<String, Saved> = self
            .store
            .meta(META_RUNS)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        all.insert(self.camera_id.clone(), saved.clone());
        if let Ok(json) = serde_json::to_string(&all) {
            let _ = self.store.set_meta(META_RUNS, &json);
        }
    }

    fn forget(&self) {
        let mut all: BTreeMap<String, Saved> = self
            .store
            .meta(META_RUNS)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        all.remove(&self.camera_id);
        if let Ok(json) = serde_json::to_string(&all) {
            let _ = self.store.set_meta(META_RUNS, &json);
        }
    }
}

/// The file being written.
struct Lapse {
    file: std::fs::File,
    writer: Fmp4Writer,
    /// The parameter sets its init segment was made from (avcC or hvcC).
    video: Option<VideoConfig>,
    frames: u64,
    bytes: u64,
    ticks: u64,
    frame_ticks: u32,
    failed: bool,
}

impl Lapse {
    /// A new file, or the one a restart left (its last whole frame kept).
    fn open(path: &std::path::Path, saved: &Saved, frame_ticks: u32) -> std::io::Result<Self> {
        let data = std::fs::read(path).unwrap_or_default();
        let parsed = camstead_media::mp4::parse(&data).filter(|(init, _)| *init > 0 && saved.has_video());
        match parsed {
            Some((init, frags)) => {
                let end = frags.last().map_or(init, |f| f.offset + f.len);
                let decode = frags.last().map_or(0, |f| f.decode_time + f.duration);
                let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
                file.set_len(end as u64)?;
                file.seek(std::io::SeekFrom::End(0))?;
                let video = saved.video();
                let codec = video.as_ref().map_or(VideoCodec::H264, VideoConfig::codec);
                Ok(Self {
                    file,
                    writer: Fmp4Writer::resume(frags.len() as u32, decode, codec),
                    video,
                    frames: frags.len() as u64,
                    bytes: end as u64,
                    ticks: decode,
                    frame_ticks,
                    failed: false,
                })
            }
            None => Ok(Self {
                file: std::fs::File::create(path)?,
                writer: Fmp4Writer::new(),
                video: None,
                frames: 0,
                bytes: 0,
                ticks: 0,
                frame_ticks,
                failed: false,
            }),
        }
    }

    /// A keyframe of another picture than this file's (a new resolution).
    fn other_picture(&self, frame: &VideoFrame) -> bool {
        self.video
            .as_ref()
            .is_some_and(|mine| VideoConfig::of(frame).is_some_and(|theirs| &theirs != mine))
    }

    /// Writes a keyframe as one frame. False when it was left out (other
    /// parameter sets, a broken frame) or the file can't take more.
    fn add(&mut self, frame: &VideoFrame, size: (u16, u16)) -> bool {
        if self.failed || !frame.keyframe {
            return false;
        }
        let Some(video) = VideoConfig::of(frame) else {
            return false;
        };
        match &self.video {
            Some(mine) if *mine != video => return false,
            Some(_) => {}
            None => {
                let (w, h) = crate::segment::picture_size(&video, size);
                let init = self.writer.init_segment(&video, w, h);
                if self.file.write_all(&init).is_err() {
                    self.failed = true;
                    return false;
                }
                self.bytes += init.len() as u64;
                self.video = Some(video);
            }
        }
        let fragment = self.writer.fragment(&[Sample {
            annexb: frame.data.to_vec(),
            keyframe: true,
            duration: self.frame_ticks,
        }]);
        if self.file.write_all(&fragment).and_then(|()| self.file.flush()).is_err() {
            self.failed = true;
            return false;
        }
        self.bytes += fragment.len() as u64;
        self.ticks += u64::from(self.frame_ticks);
        self.frames += 1;
        true
    }

    fn full(&self) -> bool {
        self.failed || self.bytes >= MAX_BYTES
    }
}

async fn next_frame(rx: Option<&mut broadcast::Receiver<Arc<VideoFrame>>>) -> Result<Arc<VideoFrame>, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// One time lapse, until its end, `stop`, or a full file.
async fn write(mut ctx: Ctx, mut saved: Saved, mut stop: watch::Receiver<Stop>) {
    let id = ctx.camera_id.clone();
    let frame_ticks = 90_000 / saved.fps.max(1);
    let mut lapse = match Lapse::open(&ctx.path, &saved, frame_ticks) {
        Ok(l) => l,
        Err(e) => {
            warn!(camera = %id, "time lapse: can't write its file: {e}");
            finish(&ctx, &saved, None);
            return;
        }
    };
    let mut sampler = match saved.next_ms {
        Some(next) if lapse.frames > 0 => Sampler::resume(saved.interval_seconds, next),
        _ => Sampler::new(saved.interval_seconds),
    };
    ctx.live.lock().expect("poisoned").frames = lapse.frames;
    let source: Option<Source> = ctx.engine.source(&SourceKey::new(&id, saved.stream));
    let Some(source) = source else {
        warn!(camera = %id, stream = saved.stream.as_str(), "time lapse: the camera has no such stream");
        finish(&ctx, &saved, Some(lapse));
        return;
    };
    // A single-stream camera's Standard time lapse holds nothing (sub
    // pauses while HD is watched); anything else holds its stream.
    let holds = !(ctx.engine.is_single_stream(&id) && saved.stream == StreamId::Sub);
    if holds {
        source.acquire();
        source.start();
    }
    let mut frames = Some(source.subscribe().1);
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let size = ctx.size(saved.stream);
    let mut left_out = 0u64;
    loop {
        tokio::select! {
            biased;
            r = stop.changed() => {
                if r.is_err() || *stop.borrow() != Stop::Run { break; }
            }
            _ = tick.tick() => {
                if ctx.clock.now() >= saved.ends_at || lapse.full() {
                    break;
                }
                if holds {
                    source.start();
                }
            }
            f = next_frame(frames.as_mut()) => match f {
                Ok(f) if f.keyframe && !source.is_private() && !ctx.recorder.paused() => {
                    let now_ms = ctx.clock.now().timestamp_millis();
                    let mut probe = sampler;
                    if !probe.take(now_ms) {
                        continue;
                    }
                    let size = if size == (0, 0) { ctx.size(saved.stream) } else { size };
                    if lapse.other_picture(&f) {
                        // The camera's picture changed (a new resolution,
                        // 2026-10-17): this clip ends with what it has and
                        // the run goes on in a new one from this keyframe.
                        let old_id = saved.clip_id.clone();
                        let Some(next) = ctx.new_clip(&mut saved, frame_ticks) else { break };
                        let old = std::mem::replace(&mut lapse, next);
                        ctx.close_part(&old_id, old);
                    }
                    if !lapse.add(&f, size) {
                        left_out += 1;
                        if left_out == 1 || left_out.is_multiple_of(100) {
                            info!(camera = %id, left_out, "time lapse: a keyframe left out (other parameter sets or a broken frame)");
                        }
                        continue;
                    }
                    sampler = probe;
                    saved.next_ms = sampler.next_ms();
                    if !saved.has_video()
                        && let Some(video) = &lapse.video
                    {
                        saved.set_video(video);
                    }
                    ctx.save(&saved);
                    let _ = ctx.store.update_clip_progress(&saved.clip_id, lapse.ticks / 90, lapse.bytes, true);
                    {
                        let mut live = ctx.live.lock().expect("poisoned");
                        live.frames = lapse.frames;
                        live.last_frame_ms = Some(now_ms);
                    }
                    // The first frame, then every tenth: History follows it.
                    if lapse.frames == 1 || lapse.frames.is_multiple_of(10) {
                        ctx.announce(&saved.clip_id);
                    }
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => frames = None,
            },
        }
    }
    if holds {
        source.release();
    }
    if *stop.borrow() == Stop::Pause {
        // The hub is stopping: the run stays saved, and the next start
        // goes on with this file.
        let _ = ctx.store.update_clip_progress(&saved.clip_id, lapse.ticks / 90, lapse.bytes, true);
        info!(camera = %id, frames = lapse.frames, "time lapse paused while the hub stops");
        return;
    }
    finish(&ctx, &saved, Some(lapse));
}

/// Closes the clip: kept with what it holds, deleted when it got nothing.
fn finish(ctx: &Ctx, saved: &Saved, lapse: Option<Lapse>) {
    ctx.forget();
    {
        let mut runs = ctx.runs.lock().expect("poisoned");
        if runs.get(&ctx.camera_id).is_some_and(|r| r.saved.clip_id == saved.clip_id) {
            runs.remove(&ctx.camera_id);
        }
    }
    let frames = lapse.as_ref().map_or(0, |l| l.frames);
    let (ticks, bytes) = lapse.as_ref().map_or((0, 0), |l| (l.ticks, l.bytes));
    drop(lapse);
    if frames == 0 {
        info!(camera = %ctx.camera_id, clip = %saved.clip_id, "time lapse ended with no frame; deleted");
        let _ = ctx.recorder.delete(&saved.clip_id);
    } else {
        let _ = ctx.store.update_clip_progress(&saved.clip_id, ticks / 90, bytes, false);
        info!(camera = %ctx.camera_id, clip = %saved.clip_id, frames, duration_ms = ticks / 90, bytes, "time lapse done");
        ctx.announce(&saved.clip_id);
    }
    ctx.live.lock().expect("poisoned").frames = frames;
}

// ---- the API -----------------------------------------------------------------------

/// `GET /v1/cameras/{id}/timelapse` (owner, admin).
pub async fn get(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Timelapse>> {
    auth.camera(&id)?;
    auth.manages()?;
    Ok(Json(s.timelapse.status(&id)?))
}

/// `PUT /v1/cameras/{id}/timelapse` (owner, admin).
pub async fn put(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(settings): Body<TimelapseSettings>,
) -> ApiResult<Json<Timelapse>> {
    auth.camera(&id)?;
    auth.manages()?;
    settings.validate().map_err(ApiError::bad_request)?;
    let camera = s.cameras.get(&id)?;
    if camera.capabilities.battery {
        return Err(ApiError::conflict("unsupported", "a battery camera would stay awake"));
    }
    if !camera.streams.iter().any(|st| st.id == settings.stream) {
        return Err(ApiError::conflict("unsupported", "the camera has no such stream"));
    }
    s.timelapse.set_settings(&id, settings);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&camera.id, &camera.name)),
        Some("timelapse"),
    );
    Ok(Json(s.timelapse.status(&id)?))
}

/// `POST /v1/cameras/{id}/timelapse/start` (owner, admin).
pub async fn start(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Timelapse>> {
    auth.camera(&id)?;
    auth.manages()?;
    let settings = s.timelapse.settings(&id);
    let running = s.timelapse.runs.lock().expect("poisoned").contains_key(&id);
    if !running {
        let ends_at = s.clock.now() + settings.span();
        s.timelapse.start(&id, &settings, ends_at, false)?;
        let (cid, cname) = s.camera_subject(&id);
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::RecordingStarted,
            Some((&cid, &cname)),
            Some("timelapse"),
        );
    }
    Ok(Json(s.timelapse.status(&id)?))
}

/// `POST /v1/cameras/{id}/timelapse/stop` (owner, admin).
pub async fn stop(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<Timelapse>> {
    auth.camera(&id)?;
    auth.manages()?;
    s.cameras.get(&id)?;
    let running = s.timelapse.runs.lock().expect("poisoned").contains_key(&id);
    if running {
        s.timelapse.stop(&id).await;
        let (cid, cname) = s.camera_subject(&id);
        s.audit(
            Actor::Device(&auth.0),
            AuditAction::RecordingStopped,
            Some((&cid, &cname)),
            Some("timelapse"),
        );
    }
    Ok(Json(s.timelapse.status(&id)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyframe(sps_tail: u8) -> VideoFrame {
        // SPS, PPS and an IDR slice, Annex B.
        let data: Vec<u8> = [
            &[0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e, sps_tail][..],
            &[0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80][..],
            &[0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00, 0x33][..],
        ]
        .concat();
        VideoFrame {
            seq: 0,
            data: Arc::from(data.into_boxed_slice()),
            keyframe: true,
            ts90k: 0,
            received: std::time::Instant::now(),
            discontinuity: false,
            session: 0,
            codec: camstead_media::VideoCodec::H264,
        }
    }

    fn saved() -> Saved {
        Saved {
            clip_id: "c".into(),
            started_at: Utc::now(),
            ends_at: Utc::now(),
            stream: StreamId::Sub,
            scheduled: false,
            interval_seconds: 10,
            fps: 30,
            avcc: None,
            hvcc: None,
            next_ms: None,
        }
    }

    #[test]
    fn keyframes_become_one_frame_each_and_a_restart_goes_on() {
        let dir = std::env::temp_dir().join(format!("camstead-timelapse-{}", camstead_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c.mp4");
        let mut s = saved();
        let mut l = Lapse::open(&path, &s, 3000).unwrap();
        for _ in 0..3 {
            assert!(l.add(&keyframe(0xab), (640, 360)));
        }
        // Other parameter sets (the other stream): left out.
        assert!(!l.add(&keyframe(0xcd), (640, 360)));
        assert_eq!((l.frames, l.ticks), (3, 9000));
        s.set_video(l.video.as_ref().unwrap());
        drop(l);
        // A torn last write is cut off when it goes on.
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&[0, 0, 0, 99, b'm', b'o', b'o', b'f']).unwrap();
        drop(f);
        let mut l = Lapse::open(&path, &s, 3000).unwrap();
        assert_eq!((l.frames, l.ticks), (3, 9000));
        assert!(!l.add(&keyframe(0xcd), (640, 360)), "still the file's parameter sets");
        assert!(l.add(&keyframe(0xab), (640, 360)));
        drop(l);
        let data = std::fs::read(&path).unwrap();
        let (_, frags) = camstead_media::mp4::parse(&data).unwrap();
        assert_eq!(frags.len(), 4);
        assert_eq!(camstead_media::mp4::duration_ticks(&data), 12_000, "four frames at 30 fps");
        let decode: Vec<u64> = frags.iter().map(|f| f.decode_time).collect();
        assert_eq!(decode, vec![0, 3000, 6000, 9000]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
