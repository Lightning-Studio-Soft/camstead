//! Recording to the hub's own storage (ADR 0036, `contracts/hub-api.md` →
//! "Recording to the hub"): per camera, no clips, event clips (as before),
//! 24/7 or a schedule (the cloud plans' own choices).
//!
//! - **Where:** continuous video is one-minute fragmented MP4 segments in
//!   the clip store (`clips/<id>.mp4`, a `clips` row with `segment` set),
//!   so the storage target copies them like any clip, `GET /v1/clips/{id}`
//!   plays them from the hub or the target, and every way a clip is
//!   deleted removes its copy. History doesn't list them; the timeline does.
//! - **Contiguous:** a segment ends at the first keyframe past a minute and
//!   the next starts with it (`crate::segment`, the cloud writer's). Each
//!   segment is placed by the camera's own clock (its RTP timestamps,
//!   anchored to the hub's clock), so frames that arrive late after a pause
//!   still land where they were filmed.
//! - **Gaps:** when the camera sends nothing for 3 s, its timestamps jump,
//!   the stream reconnects, privacy mode starts, the disk fills or the hub
//!   itself was paused, the segment ends; the hole up to the next segment
//!   is stored as a gap with its reason (`recording_gaps`) and logged.
//! - **One stream:** on a camera that serves one stream at a time (the E1
//!   family) a Standard plan never holds the sub stream (that keeps both up
//!   while HD is watched, which freezes it): it records what flows, sub,
//!   or main while someone watches HD. An HD plan holds main as HD does.
//! - **Retention:** the camera's own days, pruned hourly; when the disk is
//!   full, the oldest segments go before any event clip (`crate::disk`).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path, Query, State};
use camstead_core::api::{AuditAction, Recording, StreamId};
use camstead_core::clock::Clock;
use camstead_core::recording::CloudCameraState;
use camstead_core::timeline::{
    GapReason, LocalRecord, LocalRecording, LocalRecordingPlan, LocalRecordingStatus, SegmentPage, SegmentSpan, SourceStatus, Timeline,
    TimelineItem, TimelineSources, continuous_runs, day_bounds, sort_items,
};
use camstead_media::audio::AacFrame;
use camstead_media::mp4::AudioTrack;
use camstead_media::{MediaEngine, Source, SourceKey, VideoFrame};
use camstead_store::{ClipRecord, GapRecord, Store};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;
use tokio::sync::{Notify, broadcast, watch};
use tracing::{debug, info, warn};

use crate::api::{Authed, Body};
use crate::audit::Actor;
use crate::cameras::CameraManager;
use crate::cloud_recording::{current_mode, time_zone};
use crate::error::{ApiError, ApiResult};
use crate::recorder::Recorder;
use crate::segment::{Segment, cut_here};
use crate::state::AppState;

const META_PLANS: &str = "local_recording";
/// No frame for this long: the segment ends and a gap begins. Frames the
/// camera catches up with later still join on (placed by its clock).
pub const STALL: Duration = Duration::from_secs(3);
/// A jump this large in the camera's timestamps is video it never sent.
const TS_JUMP: u64 = 2 * 90_000;
/// Holes shorter than this aren't gaps (a keyframe interval).
pub const GAP_MIN_MS: i64 = 1000;
/// When continuous video starts (the hub starts, a schedule begins), the
/// wait for the camera's first keyframe isn't a gap until this long.
const START_GRACE_MS: i64 = 10_000;
/// A growing segment's length is saved this often (a crash keeps it).
const PROGRESS_EVERY: Duration = Duration::from_secs(10);
/// The camera's clock ahead of the hub's by more than this: re-anchored.
const AHEAD_MS: i64 = 300;
/// Frames later than this are a broken timebase, not a slow network.
const BEHIND_MS: i64 = 30_000;
/// Every frame of a segment this late: the camera's clock stood still
/// (frames it held back and caught up with would include prompt ones).
const FELL_BEHIND_MS: i64 = 2_000;
/// The hub's own clock jumped this far between ticks: it was paused.
const PAUSED_AFTER: chrono::Duration = chrono::Duration::seconds(5);
/// A segment cut at a keyframe still takes the sound from before that
/// keyframe for this long (it can come after it).
const TAIL_WAIT: Duration = Duration::from_secs(1);
/// Sound kept while no segment is open (the first keyframe can come after
/// the sound that goes with it).
const RECENT_AUDIO: Duration = Duration::from_secs(2);
/// A stream held for recording is let go this long after nothing wants it.
const RELEASE_AFTER: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(500);
const RECONCILE: Duration = Duration::from_secs(5);
const PRUNE_EVERY: Duration = Duration::from_secs(3600);
/// SD card listings are kept this long (a search pauses the E1 Pro's video):
/// today's, and a past day's.
const SD_TODAY: Duration = Duration::from_secs(120);
const SD_PAST: Duration = Duration::from_secs(1800);

fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

fn at_ms(t: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(t).unwrap_or_default()
}

fn reason_name(r: GapReason) -> &'static str {
    match r {
        GapReason::NoVideo => "no_video",
        GapReason::Privacy => "privacy",
        GapReason::DiskFull => "disk_full",
        GapReason::HubPaused => "hub_paused",
    }
}

fn reason_of(name: &str) -> GapReason {
    match name {
        "privacy" => GapReason::Privacy,
        "disk_full" => GapReason::DiskFull,
        "hub_paused" => GapReason::HubPaused,
        _ => GapReason::NoVideo,
    }
}

// ---- the writer's core: frames in, segments and gaps out -------------------

/// The camera's clock (RTP, 90 kHz) on the hub's: `utc = utc_ms + (ts − ts0) / 90`.
#[derive(Debug, Clone, Copy)]
struct Timebase {
    stream: StreamId,
    ts0: u64,
    utc_ms: i64,
    last_ts: u64,
}

impl Timebase {
    fn utc(&self, ts: u64) -> i64 {
        self.utc_ms + (ts.saturating_sub(self.ts0) / 90) as i64
    }
}

struct Open {
    seg: Segment,
    stream: StreamId,
    /// The smallest (hub time − camera time) of its frames: below zero, the
    /// camera's clock runs ahead.
    min_lag: i64,
    saved_at: Instant,
}

/// Not capturing while video is wanted: since when, and why.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Waiting {
    since_ms: i64,
    reason: GapReason,
    /// From the start of the span (no segment yet): a grace applies.
    at_start: bool,
}

/// Turns a camera's frames into contiguous segments and its silences into
/// gaps, for one wanted span at a time. Pure apart from the files and the
/// store, so it's tested with made-up frames.
pub(crate) struct Continuous {
    camera_id: String,
    dir: PathBuf,
    store: Arc<Store>,
    open: Option<Open>,
    base: Option<Timebase>,
    /// Frames were lost: wait for a keyframe.
    resync: bool,
    /// Where the last segment of this span ended.
    prev_end: Option<i64>,
    waiting: Option<Waiting>,
    last_received: Option<Instant>,
    spanning: bool,
    /// The sound track new segments get (the followed stream's, when the
    /// plan keeps sound).
    audio_track: Option<AudioTrack>,
    /// The segment just cut, still taking the sound from before its cut.
    closing: Option<(Open, Instant)>,
    /// The last moments of sound, for a segment that opens.
    recent_audio: VecDeque<Arc<AacFrame>>,
}

impl Continuous {
    pub(crate) fn new(camera_id: &str, dir: PathBuf, store: Arc<Store>) -> Self {
        Self {
            camera_id: camera_id.to_string(),
            dir,
            store,
            open: None,
            base: None,
            resync: false,
            prev_end: None,
            waiting: None,
            last_received: None,
            spanning: false,
            audio_track: None,
            closing: None,
            recent_audio: VecDeque::new(),
        }
    }

    /// The sound track for segments that open from now (`None`: video only).
    pub(crate) fn set_audio(&mut self, track: Option<AudioTrack>) {
        if track.is_none() {
            self.recent_audio.clear();
        }
        self.audio_track = track;
    }

    /// One sound frame of the followed stream.
    pub(crate) fn audio(&mut self, f: Arc<AacFrame>) {
        if self.audio_track.is_none() {
            return;
        }
        if let Some((o, _)) = self.closing.as_mut() {
            if o.seg.wants_audio(&f) {
                o.seg.push_audio(f);
                return;
            }
            // Sound past the cut: everything before it has come.
            self.finish_closing();
        }
        match self.open.as_mut() {
            Some(o) => o.seg.push_audio(f),
            // Kept for the segment that opens (only sound no segment took:
            // a frame given to two minutes would play twice).
            None => {
                self.recent_audio.push_back(Arc::clone(&f));
                while self
                    .recent_audio
                    .front()
                    .is_some_and(|a| f.received.saturating_duration_since(a.received) > RECENT_AUDIO)
                {
                    self.recent_audio.pop_front();
                }
            }
        }
    }

    /// Writes a segment's last parts and closes its file and row.
    fn finish(&self, o: Open) {
        let id = o.seg.id.clone();
        let lag = o.min_lag;
        match o.seg.close() {
            Some(done) => {
                let _ = self.store.update_clip_progress(&id, done.duration_ms, done.bytes, false);
                debug!(camera = %self.camera_id, ms = done.duration_ms, bytes = done.bytes, lag_ms = lag, "continuous segment done");
            }
            None => {
                let _ = self.store.delete_clip(&id);
            }
        }
    }

    fn finish_closing(&mut self) {
        if let Some((o, _)) = self.closing.take() {
            self.finish(o);
        }
    }

    /// The open segment was cut at a keyframe ([`Segment::cut`]) that
    /// arrived `at`: its video ends there, and with sound it waits a moment
    /// for the sound from before the cut ([`TAIL_WAIT`] from `at`).
    fn retire(&mut self, at: Instant) {
        self.finish_closing();
        let Some(mut o) = self.open.take() else { return };
        // Sound it was given that belongs after the cut (it can come before
        // the keyframe that cuts) goes to the next segment.
        self.recent_audio.extend(o.seg.audio_after_cut());
        if o.seg.frames == 0 {
            self.finish(o);
            return;
        }
        // Its video is complete: the next segment starts where it ends.
        self.prev_end = Some(ms(o.seg.started_at) + (o.seg.ticks / 90) as i64);
        if o.seg.has_audio() {
            let _ = self.store.update_clip_progress(&o.seg.id, o.seg.ticks / 90, o.seg.bytes, true);
            self.closing = Some((o, at));
        } else {
            self.finish(o);
        }
    }

    /// Continuous video became wanted at `now_ms`.
    pub(crate) fn begin(&mut self, now_ms: i64) {
        self.spanning = true;
        self.prev_end = None;
        self.waiting = Some(Waiting {
            since_ms: now_ms,
            reason: GapReason::NoVideo,
            at_start: true,
        });
    }

    /// It isn't any more (a schedule ended, the plan changed, the hub
    /// stops): the segment ends and an open gap is stored up to now.
    pub(crate) fn end_span(&mut self, now_ms: i64) {
        self.close(None, now_ms);
        if let Some(w) = self.waiting.take() {
            self.store_gap(w, now_ms);
        }
        self.spanning = false;
        self.prev_end = None;
    }

    pub(crate) fn capturing(&self, now: Instant) -> bool {
        self.open.is_some() && self.last_received.is_some_and(|t| now.duration_since(t) < STALL)
    }

    pub(crate) fn open_stream(&self) -> Option<StreamId> {
        self.open.as_ref().map(|o| o.stream)
    }

    pub(crate) fn waiting(&self) -> Option<(DateTime<Utc>, GapReason)> {
        self.waiting.map(|w| (at_ms(w.since_ms), w.reason))
    }

    /// The wait so far, once it's long enough to be a gap (the timeline
    /// shows it as one going on).
    pub(crate) fn ongoing_gap(&self, now_ms: i64) -> Option<(DateTime<Utc>, GapReason)> {
        let w = self.waiting?;
        let min = if w.at_start { START_GRACE_MS } else { GAP_MIN_MS };
        (now_ms - w.since_ms >= min).then(|| (at_ms(w.since_ms), w.reason))
    }

    /// Ends the segment (if any). With a reason, the hole that follows is a
    /// gap waiting to be closed.
    pub(crate) fn close(&mut self, reason: Option<GapReason>, now_ms: i64) {
        self.finish_closing();
        if let Some(o) = self.open.take() {
            let id = o.seg.id.clone();
            let lag = o.min_lag;
            match o.seg.close() {
                Some(done) => {
                    let _ = self.store.update_clip_progress(&id, done.duration_ms, done.bytes, false);
                    self.prev_end = Some(ms(done.started_at) + done.duration_ms as i64);
                    debug!(camera = %self.camera_id, ms = done.duration_ms, bytes = done.bytes, lag_ms = lag, "continuous segment done");
                }
                None => {
                    let _ = self.store.delete_clip(&id);
                }
            }
        }
        if let Some(reason) = reason
            && self.spanning
        {
            match &mut self.waiting {
                // The first reason stays; the hub's own pause says more.
                Some(w) if reason == GapReason::HubPaused => w.reason = reason,
                Some(_) => {}
                None => {
                    let since_ms = self.prev_end.unwrap_or(now_ms);
                    info!(camera = %self.camera_id, reason = reason_name(reason), "continuous recording: no video; waiting");
                    self.waiting = Some(Waiting {
                        since_ms,
                        reason,
                        at_start: false,
                    });
                }
            }
        }
    }

    /// Frames were lost (the hub fell behind): the GOP they belonged to
    /// can't decode, so the segment ends before it.
    pub(crate) fn lost(&mut self, now_ms: i64) {
        if let Some(o) = self.open.as_mut() {
            o.seg.drop_pending();
        }
        self.close(Some(GapReason::HubPaused), now_ms);
        self.resync = true;
    }

    /// Once a tick: a camera that went quiet ends its segment.
    pub(crate) fn tick(&mut self, now_ms: i64, now: Instant) {
        if self
            .closing
            .as_ref()
            .is_some_and(|(_, since)| now.saturating_duration_since(*since) >= TAIL_WAIT)
        {
            self.finish_closing();
        }
        if self.open.is_some() && self.last_received.is_none_or(|t| now.duration_since(t) >= STALL) {
            self.close(Some(GapReason::NoVideo), now_ms);
        }
    }

    fn store_gap(&self, w: Waiting, end_ms: i64) {
        let len = end_ms - w.since_ms;
        let min = if w.at_start { START_GRACE_MS } else { GAP_MIN_MS };
        if len < min {
            return;
        }
        info!(camera = %self.camera_id, seconds = len / 1000, reason = reason_name(w.reason), "continuous recording: gap");
        let _ = self.store.insert_gap(&GapRecord {
            id: camstead_core::ids::new_id(),
            camera_id: self.camera_id.clone(),
            started_at: at_ms(w.since_ms),
            ended_at: at_ms(end_ms),
            reason: reason_name(w.reason).to_string(),
        });
    }

    fn start_segment(&mut self, stream: StreamId, utc_ms: i64) -> bool {
        if let Some(w) = self.waiting.take() {
            self.store_gap(w, utc_ms);
            if !w.at_start {
                info!(camera = %self.camera_id, "continuous recording: capturing again");
            }
        }
        let id = camstead_core::ids::new_id();
        let path = self.dir.join(format!("{id}.mp4"));
        let started_at = at_ms(utc_ms);
        let Some(mut seg) = Segment::create(path, id.clone(), started_at, false).map(|s| s.with_audio(self.audio_track.clone())) else {
            warn!(camera = %self.camera_id, "continuous recording: can't create a segment");
            return false;
        };
        // Sound no segment took: from just before its first keyframe (most
        // is left out), or after the cut that opens it.
        for a in self.recent_audio.drain(..) {
            seg.push_audio(a);
        }
        let row = ClipRecord {
            id,
            camera_id: self.camera_id.clone(),
            started_at,
            duration_ms: 0,
            size_bytes: 0,
            kinds: Vec::new(),
            kept: false,
            title: None,
            recording: true,
            thumbnail_event_id: None,
            manual: false,
            segment: Some(stream),
            timelapse: false,
        };
        if let Err(e) = self.store.insert_clip(&row) {
            warn!(camera = %self.camera_id, "continuous recording: storing a segment: {e}");
            let _ = std::fs::remove_file(&seg.path);
            return false;
        }
        self.open = Some(Open {
            seg,
            stream,
            min_lag: i64::MAX,
            saved_at: Instant::now(),
        });
        true
    }

    /// One frame of the followed stream; `wall_ms` is when the hub got it.
    pub(crate) fn frame(&mut self, stream: StreamId, f: &Arc<VideoFrame>, wall_ms: i64, size: (u16, u16)) {
        // A new timebase: the first frame, another stream, a reconnect, or
        // the camera's clock going back (a new session).
        let reset = self
            .base
            .is_none_or(|b| b.stream != stream || f.discontinuity || f.ts90k < b.last_ts);
        if reset {
            if self.open.is_some() {
                self.close(Some(GapReason::NoVideo), wall_ms);
            }
            self.base = Some(Timebase {
                stream,
                ts0: f.ts90k,
                utc_ms: wall_ms,
                last_ts: f.ts90k,
            });
            self.resync = !f.keyframe;
        } else if let Some(b) = self.base
            && f.ts90k - b.last_ts > TS_JUMP
        {
            // Video the camera never sent: the segment ends at its last frame.
            self.close(Some(GapReason::NoVideo), wall_ms);
            self.resync = !f.keyframe;
        }
        let Some(b) = self.base.as_mut() else { return };
        b.last_ts = f.ts90k;
        let mut utc = b.utc(f.ts90k);
        let lag = wall_ms - utc;
        // Between segments, a clock gone wrong is put right.
        if self.open.is_none() && !(-AHEAD_MS..=BEHIND_MS).contains(&lag) {
            debug!(camera = %self.camera_id, lag, "continuous recording: re-anchored the camera's clock");
            b.ts0 = f.ts90k;
            b.utc_ms = wall_ms;
            utc = wall_ms;
        }
        self.last_received = Some(f.received);
        if self.resync {
            if !f.keyframe {
                return;
            }
            self.resync = false;
        }
        // At a minute, or where the picture changes (a new resolution:
        // the next file starts with it, no gap; 2026-10-17).
        let cut = self
            .open
            .as_ref()
            .filter(|o| f.keyframe && (cut_here(true, o.seg.length_at(f)) || o.seg.other_picture(f)))
            .map(|o| o.min_lag);
        if let Some(min_lag) = cut {
            let drift = !(-AHEAD_MS..=FELL_BEHIND_MS).contains(&min_lag);
            // The minute ends where this keyframe begins.
            if let Some(o) = self.open.as_mut() {
                o.seg.cut(f);
            }
            if drift && let Some(b) = self.base.as_mut() {
                // Ahead: the camera's clock runs fast, and the next segment
                // starts a little earlier (a slight overlap, never a hole).
                // Behind for a whole segment: its clock stood still while
                // time went on (a pause it didn't make up), so the next one
                // starts where the hub's clock is, after a gap.
                info!(camera = %self.camera_id, ms = min_lag, "continuous recording: the camera's clock drifted; re-anchored");
                b.utc_ms += min_lag;
                utc += min_lag;
            }
            self.retire(f.received);
            if min_lag > FELL_BEHIND_MS
                && let Some(since_ms) = self.prev_end
            {
                self.waiting = Some(Waiting {
                    since_ms,
                    reason: GapReason::NoVideo,
                    at_start: false,
                });
            }
        }
        // A segment starts at a keyframe.
        if self.open.is_none() && (!f.keyframe || !self.start_segment(stream, utc)) {
            return;
        }
        let Some(o) = self.open.as_mut() else { return };
        o.min_lag = o.min_lag.min(wall_ms - utc);
        if o.seg.push(Arc::clone(f), size) && o.saved_at.elapsed() >= PROGRESS_EVERY {
            o.saved_at = Instant::now();
            let _ = self.store.update_clip_progress(&o.seg.id, o.seg.ticks / 90, o.seg.bytes, true);
        }
        if o.seg.failed() {
            warn!(camera = %self.camera_id, "continuous recording: writing failed");
            self.close(Some(GapReason::DiskFull), wall_ms);
        }
    }
}

// ---- the writer task ------------------------------------------------------------

/// What a running writer shows (`status`).
#[derive(Debug, Clone, Default)]
struct Live {
    wanted: bool,
    capturing: bool,
    stream: Option<StreamId>,
    waiting: Option<(DateTime<Utc>, GapReason)>,
    /// The same, once it's long enough to show as a gap.
    gap: Option<(DateTime<Utc>, GapReason)>,
}

struct Writer {
    plan: LocalRecordingPlan,
    stop: watch::Sender<bool>,
    live: Arc<Mutex<Live>>,
    task: tokio::task::JoinHandle<()>,
}

struct WriterCtx {
    camera_id: String,
    plan: LocalRecordingPlan,
    engine: Arc<MediaEngine>,
    cameras: Arc<CameraManager>,
    store: Arc<Store>,
    recorder: Arc<Recorder>,
    clock: Arc<dyn Clock>,
    dir: PathBuf,
    live: Arc<Mutex<Live>>,
}

impl WriterCtx {
    fn size(&self, stream: StreamId) -> (u16, u16) {
        self.cameras
            .get(&self.camera_id)
            .ok()
            .and_then(|c| c.streams.into_iter().find(|s| s.id == stream))
            .map(|s| (s.width.min(u32::from(u16::MAX)) as u16, s.height.min(u32::from(u16::MAX)) as u16))
            .unwrap_or((0, 0))
    }

    /// When the hub got a frame, on its clock.
    fn wall_ms(&self, f: &VideoFrame) -> i64 {
        let ago = Instant::now().saturating_duration_since(f.received);
        ms(self.clock.now()) - ago.as_millis() as i64
    }
}

async fn next_frame(rx: Option<&mut broadcast::Receiver<Arc<VideoFrame>>>) -> Result<Arc<VideoFrame>, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn next_aac(rx: Option<&mut broadcast::Receiver<Arc<AacFrame>>>) -> Result<Arc<AacFrame>, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// One camera's continuous video, until `stop`.
async fn run_writer(ctx: WriterCtx, mut stop: watch::Receiver<bool>) {
    let id = ctx.camera_id.clone();
    let sub = ctx.engine.source(&SourceKey::new(&id, StreamId::Sub));
    let main = ctx.engine.source(&SourceKey::new(&id, StreamId::Main));
    let mut sub_rx = sub.as_ref().map(|s| s.subscribe().1);
    let mut main_rx = main.as_ref().map(|s| s.subscribe().1);
    // The camera's sound, when the plan keeps it (each stream has its own).
    let mut sub_aac = sub.as_ref().filter(|_| ctx.plan.audio).map(Source::subscribe_aac);
    let mut main_aac = main.as_ref().filter(|_| ctx.plan.audio).map(Source::subscribe_aac);
    let single = ctx.engine.is_single_stream(&id);
    // A single-stream camera's Standard plan records what flows and holds
    // nothing; anything else holds its stream while it records.
    let follows_flow = single && ctx.plan.stream == StreamId::Sub;
    let source_of = |s: StreamId| match s {
        StreamId::Main => main.clone(),
        StreamId::Sub => sub.clone(),
    };
    let mut core = Continuous::new(&id, ctx.dir.clone(), Arc::clone(&ctx.store));
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut wanted = false;
    let mut follow = ctx.plan.stream;
    let mut blocked: Option<GapReason> = None;
    let mut held: Option<Source> = None;
    let mut unwanted_since: Option<Instant> = None;
    let mut last_tick = ctx.clock.now();
    let mut sizes: HashMap<StreamId, (u16, u16)> = HashMap::new();
    info!(camera = %id, stream = ctx.plan.stream.as_str(), record = ?ctx.plan.record, "continuous recording: writing");
    loop {
        tokio::select! {
            biased;
            r = stop.changed() => {
                if r.is_err() || *stop.borrow() { break; }
            }
            _ = tick.tick() => {
                let now = ctx.clock.now();
                let paused = now - last_tick > PAUSED_AFTER;
                last_tick = now;
                let want = ctx.plan.records_now(&time_zone(&ctx.store), current_mode(&ctx.store), now);
                if want && !wanted {
                    core.begin(ms(now));
                } else if !want && wanted {
                    core.end_span(ms(now));
                }
                wanted = want;
                follow = if follows_flow {
                    match (&sub, &main) {
                        (Some(s), _) if s.is_running() => StreamId::Sub,
                        (_, Some(m)) if m.is_running() => StreamId::Main,
                        _ => StreamId::Sub,
                    }
                } else {
                    ctx.plan.stream
                };
                let src = source_of(follow);
                blocked = if ctx.recorder.paused() {
                    Some(GapReason::DiskFull)
                } else if src.as_ref().is_some_and(Source::is_private) {
                    Some(GapReason::Privacy)
                } else {
                    None
                };
                if wanted {
                    if paused {
                        info!(camera = %id, "continuous recording: the hub was paused");
                        core.close(Some(GapReason::HubPaused), ms(now));
                    }
                    if let Some(r) = blocked {
                        core.close(Some(r), ms(now));
                    }
                    core.tick(ms(now), Instant::now());
                }
                // Hold the stream while recording (main connects on demand).
                if wanted && !follows_flow && blocked != Some(GapReason::Privacy) {
                    unwanted_since = None;
                    if held.is_none() && let Some(s) = &src {
                        s.acquire();
                        held = Some(s.clone());
                    }
                    if let Some(s) = &held {
                        s.start();
                    }
                } else if held.is_some() {
                    let since = *unwanted_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= RELEASE_AFTER && let Some(s) = held.take() {
                        s.release();
                    }
                }
                // Segments that open get the followed stream's sound.
                core.set_audio(
                    src.as_ref()
                        .filter(|_| ctx.plan.audio && ctx.cameras.record_audio(&id) != Some(false))
                        .and_then(Source::audio_config)
                        .map(|c| AudioTrack::from_config(&c)),
                );
                if wanted && !sizes.contains_key(&follow) {
                    let size = ctx.size(follow);
                    if size != (0, 0) {
                        sizes.insert(follow, size);
                    }
                }
                let mut live = ctx.live.lock().expect("poisoned");
                *live = Live {
                    wanted,
                    capturing: wanted && core.capturing(Instant::now()),
                    stream: core.open_stream(),
                    waiting: if wanted { core.waiting() } else { None },
                    gap: if wanted { core.ongoing_gap(ms(now)) } else { None },
                };
            }
            f = next_frame(sub_rx.as_mut()) => match f {
                Ok(f) if wanted && blocked.is_none() && follow == StreamId::Sub && !sub.as_ref().is_some_and(Source::is_private) => {
                    let size = sizes.get(&StreamId::Sub).copied().unwrap_or_else(|| ctx.size(StreamId::Sub));
                    core.frame(StreamId::Sub, &f, ctx.wall_ms(&f), size);
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    if wanted && follow == StreamId::Sub {
                        warn!(camera = %id, lost = n, "continuous recording fell behind; frames lost");
                        core.lost(ms(ctx.clock.now()));
                    }
                }
                Err(broadcast::error::RecvError::Closed) => sub_rx = None,
            },
            f = next_frame(main_rx.as_mut()) => match f {
                Ok(f) if wanted && blocked.is_none() && follow == StreamId::Main && !main.as_ref().is_some_and(Source::is_private) => {
                    let size = sizes.get(&StreamId::Main).copied().unwrap_or_else(|| ctx.size(StreamId::Main));
                    core.frame(StreamId::Main, &f, ctx.wall_ms(&f), size);
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    if wanted && follow == StreamId::Main {
                        warn!(camera = %id, lost = n, "continuous recording fell behind; frames lost");
                        core.lost(ms(ctx.clock.now()));
                    }
                }
                Err(broadcast::error::RecvError::Closed) => main_rx = None,
            },
            a = next_aac(sub_aac.as_mut()) => match a {
                Ok(a) if wanted && blocked.is_none() && follow == StreamId::Sub => core.audio(a),
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => sub_aac = None,
            },
            a = next_aac(main_aac.as_mut()) => match a {
                Ok(a) if wanted && blocked.is_none() && follow == StreamId::Main => core.audio(a),
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => main_aac = None,
            },
        }
    }
    core.end_span(ms(ctx.clock.now()));
    if let Some(s) = held.take() {
        s.release();
    }
    *ctx.live.lock().expect("poisoned") = Live::default();
    info!(camera = %id, "continuous recording: writer stopped");
}

// ---- the hub's side ------------------------------------------------------------

/// An SD card day's listing and when it was read.
type SdDay = (tokio::time::Instant, Vec<Recording>);

/// A camera's card listings, a day each (2026-10-17 polish). A search
/// pauses the E1 Pro's video and its HTTPS is slow, so:
/// - a listing is kept a while ([SD_TODAY], [SD_PAST]);
/// - one search at a time per camera: a request that comes meanwhile
///   waits for its answer instead of searching again;
/// - a camera that doesn't answer (busy, a slow handshake, writing a
///   recording) gets its last listing served, younger than [SD_PAST];
/// - a failure is logged as a warning, with how long it took (the hub
///   inside the app logs at info: at debug it was never seen).
#[derive(Default)]
struct SdListings {
    days: Mutex<HashMap<(String, NaiveDate), SdDay>>,
    searches: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl SdListings {
    fn kept(&self, key: &(String, NaiveDate), max_age: Duration) -> Option<(Duration, Vec<Recording>)> {
        let days = self.days.lock().expect("poisoned");
        let (at, list) = days.get(key)?;
        (at.elapsed() < max_age).then(|| (at.elapsed(), list.clone()))
    }

    /// `camera_id`'s listing of `date`: kept for `ttl`, else `search`ed.
    async fn get<F, Fut>(&self, camera_id: &str, date: NaiveDate, ttl: Duration, search: F) -> ApiResult<Vec<Recording>>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = ApiResult<Vec<Recording>>>,
    {
        let key = (camera_id.to_string(), date);
        if let Some((_, list)) = self.kept(&key, ttl) {
            return Ok(list);
        }
        let turn = Arc::clone(self.searches.lock().expect("poisoned").entry(camera_id.to_string()).or_default());
        let _turn = turn.lock().await;
        // The search this one waited for answered it too.
        if let Some((_, list)) = self.kept(&key, ttl) {
            return Ok(list);
        }
        let started = tokio::time::Instant::now();
        match search().await {
            Ok(list) => {
                debug!(camera = camera_id, %date, ms = started.elapsed().as_millis() as u64, files = list.len(), "card listing");
                let mut days = self.days.lock().expect("poisoned");
                days.retain(|_, (at, _)| at.elapsed() < SD_PAST);
                days.insert(key, (tokio::time::Instant::now(), list.clone()));
                Ok(list)
            }
            // No card (any more): nothing to serve.
            Err(e) if e.code == "unsupported" => Err(e),
            Err(e) => {
                let ms = started.elapsed().as_millis() as u64;
                match self.kept(&key, SD_PAST) {
                    Some((age, list)) => {
                        warn!(camera = camera_id, %date, code = e.code, ms, age_s = age.as_secs(), "card listing failed, the last one served: {}", e.message);
                        Ok(list)
                    }
                    None => {
                        warn!(camera = camera_id, %date, code = e.code, ms, "card listing failed: {}", e.message);
                        Err(e)
                    }
                }
            }
        }
    }

    fn forget(&self, camera_id: &str) {
        self.days.lock().expect("poisoned").retain(|(id, _), _| id != camera_id);
    }
}

pub struct LocalRecorder {
    store: Arc<Store>,
    cameras: Arc<CameraManager>,
    engine: Arc<MediaEngine>,
    recorder: Arc<Recorder>,
    clock: Arc<dyn Clock>,
    dir: PathBuf,
    writers: Mutex<HashMap<String, Writer>>,
    sd_listings: SdListings,
    poke: Notify,
}

impl LocalRecorder {
    pub fn new(
        store: Arc<Store>,
        cameras: Arc<CameraManager>,
        engine: Arc<MediaEngine>,
        recorder: Arc<Recorder>,
        clock: Arc<dyn Clock>,
        data_dir: &std::path::Path,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            cameras,
            engine,
            recorder,
            clock,
            dir: data_dir.join("clips"),
            writers: Mutex::default(),
            sd_listings: SdListings::default(),
            poke: Notify::new(),
        })
    }

    /// Starts the writers the saved plans ask for, keeps them in step with
    /// the cameras, and prunes old video hourly.
    pub fn spawn(self: &Arc<Self>) {
        self.reconcile();
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = tokio::time::sleep(RECONCILE) => {}
                    () = me.poke.notified() => {}
                }
                me.reconcile();
            }
        });
        let me = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            loop {
                me.prune();
                tokio::time::sleep(PRUNE_EVERY).await;
            }
        });
    }

    fn plans(&self) -> BTreeMap<String, LocalRecordingPlan> {
        self.store
            .meta(META_PLANS)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    pub fn plan(&self, camera_id: &str) -> LocalRecordingPlan {
        self.plans().remove(camera_id).unwrap_or_default()
    }

    /// Saves a camera's plan and applies it now.
    pub fn set_plan(&self, camera_id: &str, plan: LocalRecordingPlan) -> anyhow::Result<()> {
        let mut plans = self.plans();
        plans.insert(camera_id.to_string(), plan);
        let known: Vec<String> = self.cameras.list().into_iter().map(|c| c.id).collect();
        plans.retain(|id, _| known.contains(id));
        self.store.set_meta(META_PLANS, &serde_json::to_string(&plans)?)?;
        self.reconcile();
        Ok(())
    }

    /// One writer for each camera whose plan records continuous video;
    /// every camera's event clips and retention set on the recorder.
    fn reconcile(&self) {
        let plans = self.plans();
        let cameras = self.cameras.list();
        let mut writers = self.writers.lock().expect("poisoned");
        let mut wanted: HashMap<String, LocalRecordingPlan> = HashMap::new();
        for c in &cameras {
            let plan = plans.get(&c.id).cloned().unwrap_or_default();
            // Sound when the plan keeps it and the camera's own Record audio
            // isn't off (its stream can keep sound regardless).
            let sound = plan.audio && self.cameras.record_audio(&c.id) != Some(false);
            self.recorder.set_camera_plan(&c.id, plan.event_clips(), plan.retention_days, sound);
            if plan.continuous().is_some() && !c.capabilities.battery {
                wanted.insert(c.id.clone(), plan);
            }
        }
        let gone: Vec<String> = writers
            .iter()
            .filter(|(id, w)| wanted.get(*id) != Some(&w.plan))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            let Some(w) = writers.remove(&id) else { continue };
            let _ = w.stop.send(true);
            if !cameras.iter().any(|c| c.id == id) {
                // A removed camera: what its writer closed last goes too.
                let recorder = Arc::clone(&self.recorder);
                tokio::spawn(async move {
                    let _ = w.task.await;
                    recorder.delete_camera_clips(&id);
                });
            }
        }
        for (id, plan) in wanted {
            if writers.contains_key(&id) {
                continue;
            }
            let (stop, stopped) = watch::channel(false);
            let live: Arc<Mutex<Live>> = Arc::default();
            let ctx = WriterCtx {
                camera_id: id.clone(),
                plan: plan.clone(),
                engine: Arc::clone(&self.engine),
                cameras: Arc::clone(&self.cameras),
                store: Arc::clone(&self.store),
                recorder: Arc::clone(&self.recorder),
                clock: Arc::clone(&self.clock),
                dir: self.dir.clone(),
                live: Arc::clone(&live),
            };
            let task = tokio::spawn(run_writer(ctx, stopped));
            writers.insert(id, Writer { plan, stop, live, task });
        }
    }

    /// Stops every writer (the hub is shutting down); waits for each to
    /// close its segment.
    pub async fn shutdown(&self) {
        let tasks: Vec<_> = self
            .writers
            .lock()
            .expect("poisoned")
            .drain()
            .map(|(_, w)| {
                let _ = w.stop.send(true);
                w.task
            })
            .collect();
        for t in tasks {
            let _ = tokio::time::timeout(Duration::from_secs(5), t).await;
        }
    }

    /// Continuous video past each camera's days, and old gaps.
    pub fn prune(&self) -> usize {
        let now = self.clock.now();
        let mut n = 0;
        for c in self.cameras.list() {
            let days = self.plan(&c.id).retention_days;
            let cutoff = now - chrono::Duration::days(i64::from(days));
            loop {
                let ids = self.store.expired_segments(&c.id, &cutoff, 500).unwrap_or_default();
                for id in &ids {
                    let _ = self.recorder.delete_quietly(id);
                }
                n += ids.len();
                if ids.len() < 500 {
                    break;
                }
            }
            let _ = self.store.prune_gaps(&c.id, &cutoff);
        }
        if n > 0 {
            info!(segments = n, "pruned old continuous video");
        }
        n
    }

    /// `GET /v1/cameras/{id}/local-recording`.
    pub fn status(&self, camera_id: &str) -> ApiResult<LocalRecording> {
        let camera = self.cameras.get(camera_id)?;
        let plan = self.plan(camera_id);
        let live = self
            .writers
            .lock()
            .expect("poisoned")
            .get(camera_id)
            .map(|w| w.live.lock().expect("poisoned").clone())
            .unwrap_or_default();
        let stats = self.store.segment_stats(camera_id)?;
        Ok(LocalRecording {
            plan,
            single_stream: self.engine.is_single_stream(camera_id),
            continuous: !camera.capabilities.battery,
            streams: camera.streams.iter().map(|s| s.id).collect(),
            audio: Some(camstead_core::timeline::LocalAudio {
                available: camera.capabilities.audio && self.cameras.record_audio(camera_id) != Some(false),
                follows_camera: self.cameras.records_audio_setting(camera_id).unwrap_or(false),
            }),
            status: LocalRecordingStatus {
                recording: live.wanted,
                capturing: live.capturing,
                stream: live.stream,
                waiting_since: live.waiting.map(|(t, _)| t),
                reason: live.waiting.map(|(_, r)| r),
                segments: stats.count,
                bytes: stats.bytes,
                oldest_at: stats.oldest,
            },
        })
    }

    /// The gap going on now, for the timeline.
    fn ongoing_gap(&self, camera_id: &str) -> Option<(DateTime<Utc>, GapReason)> {
        self.writers
            .lock()
            .expect("poisoned")
            .get(camera_id)
            .and_then(|w| w.live.lock().expect("poisoned").gap)
    }

    /// The camera's SD recordings of a day ([SdListings]: kept a while, one
    /// search at a time, the last one when the camera doesn't answer).
    async fn sd_day(&self, camera_id: &str, date: NaiveDate, today: bool) -> ApiResult<Vec<Recording>> {
        let ttl = if today { SD_TODAY } else { SD_PAST };
        self.sd_listings
            .get(camera_id, date, ttl, || self.cameras.recordings(camera_id, date, StreamId::Sub))
            .await
    }

    /// The camera's card was formatted (2026-10-17): what was read of its
    /// recordings is gone.
    pub fn forget_card(&self, camera_id: &str) {
        self.sd_listings.forget(camera_id);
    }
}

// ---- the timeline ----------------------------------------------------------------

/// Which sources a timeline request reads (`sources=hub,cloud,sd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sources {
    pub hub: bool,
    pub sd: bool,
    pub cloud: bool,
}

impl Sources {
    pub fn parse(s: Option<&str>) -> Result<Self, String> {
        let Some(s) = s else {
            return Ok(Self {
                hub: true,
                sd: true,
                cloud: true,
            });
        };
        let mut out = Self {
            hub: false,
            sd: false,
            cloud: false,
        };
        for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match part {
                "hub" => out.hub = true,
                "sd" => out.sd = true,
                "cloud" => out.cloud = true,
                other => return Err(format!("unknown source {other}")),
            }
        }
        Ok(out)
    }
}

/// A camera's day from every source the hub knows.
pub async fn timeline(s: &AppState, camera_id: &str, date: NaiveDate, sources: Sources) -> ApiResult<Timeline> {
    let camera = s.cameras.get(camera_id)?;
    let tz = time_zone(&s.store);
    let (from, to) = day_bounds(&tz, date).ok_or_else(|| ApiError::bad_request("no such day"))?;
    let now = s.clock.now();
    let date_text = date.format("%Y-%m-%d").to_string();
    let today = camstead_core::recording::local_date(&tz, now) == date_text;
    let mut items: Vec<TimelineItem> = Vec::new();
    let overlaps = |start: DateTime<Utc>, end: DateTime<Utc>| start < to && end > from;

    let hub = if sources.hub {
        // Clips start at most 2 minutes before they overlap the day.
        let rows = s.store.clips_between(camera_id, &(from - chrono::Duration::minutes(3)), &to)?;
        let mut spans = Vec::new();
        for c in rows {
            let end = c.started_at + chrono::Duration::milliseconds(c.duration_ms as i64);
            if !overlaps(c.started_at, end.max(c.started_at + chrono::Duration::milliseconds(1))) {
                continue;
            }
            match c.segment {
                Some(stream) => spans.push(SegmentSpan {
                    start: c.started_at,
                    duration_ms: c.duration_ms,
                    stream,
                    recording: c.recording,
                }),
                None => items.push(TimelineItem::Clip {
                    start: c.started_at,
                    end,
                    clip_id: c.id,
                    kinds: c.kinds,
                    manual: c.manual,
                    kept: c.kept,
                    recording: c.recording,
                }),
            }
        }
        items.extend(continuous_runs(&spans));
        for e in s.store.events_between(camera_id, &from, &to)? {
            if e.clip_id.is_none() {
                items.push(TimelineItem::Event {
                    start: e.started_at,
                    end: e.ended_at,
                    event_id: e.id,
                    kind: e.kind,
                });
            }
        }
        for g in s.store.gaps_between(camera_id, &from, &to)? {
            items.push(TimelineItem::Gap {
                start: g.started_at,
                end: g.ended_at,
                reason: reason_of(&g.reason),
                ongoing: false,
            });
        }
        if let Some((since, reason)) = s.local_recording.ongoing_gap(camera_id)
            && overlaps(since, now)
        {
            items.push(TimelineItem::Gap {
                start: since,
                end: now,
                reason,
                ongoing: true,
            });
        }
        SourceStatus::Ok
    } else {
        SourceStatus::Skipped
    };

    let cloud = if !sources.cloud {
        SourceStatus::Skipped
    } else {
        let state = s
            .cloud_recording
            .status(|id| id == camera_id)
            .cameras
            .into_iter()
            .find(|c| c.camera_id == camera_id)
            .map(|c| c.state);
        match state {
            None | Some(CloudCameraState::Off) => SourceStatus::Off,
            Some(_) => match s.cloud_recording.clips(camera_id, &date_text).await {
                Ok(clips) => {
                    for c in clips {
                        let end = c.started_at + chrono::Duration::milliseconds(c.duration_ms as i64);
                        if overlaps(c.started_at, end) {
                            items.push(TimelineItem::Cloud {
                                start: c.started_at,
                                end,
                                cloud_clip_id: c.id,
                                stream: c.stream,
                                kind: c.kind,
                            });
                        }
                    }
                    SourceStatus::Ok
                }
                Err(e) => {
                    debug!(camera = camera_id, "timeline: cloud clips: {e}");
                    SourceStatus::Unavailable
                }
            },
        }
    };

    let sd = if !sources.sd {
        SourceStatus::Skipped
    } else if !camera.capabilities.sd_card {
        SourceStatus::Off
    } else {
        match s.local_recording.sd_day(camera_id, date, today).await {
            Ok(list) => {
                for r in list {
                    if overlaps(r.start, r.end) {
                        items.push(TimelineItem::Sd {
                            start: r.start,
                            end: r.end,
                            recording_id: r.id,
                            stream: r.stream,
                        });
                    }
                }
                SourceStatus::Ok
            }
            Err(e) if e.code == "unsupported" => SourceStatus::Off,
            Err(e) => {
                debug!(camera = camera_id, code = e.code, "timeline: SD card: {}", e.message);
                SourceStatus::Unavailable
            }
        }
    };

    sort_items(&mut items);
    Ok(Timeline {
        camera_id: camera_id.to_string(),
        date: date_text,
        time_zone: tz,
        from,
        to,
        items,
        sources: TimelineSources { hub, sd, cloud },
    })
}

// ---- the API -----------------------------------------------------------------------

/// `GET /v1/cameras/{id}/local-recording` (owner, admin).
pub async fn get_local_recording(State(s): State<AppState>, auth: Authed, Path(id): Path<String>) -> ApiResult<Json<LocalRecording>> {
    auth.camera(&id)?;
    auth.manages()?;
    Ok(Json(s.local_recording.status(&id)?))
}

/// `PUT /v1/cameras/{id}/local-recording` (owner, admin).
pub async fn put_local_recording(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Body(plan): Body<LocalRecordingPlan>,
) -> ApiResult<Json<LocalRecording>> {
    auth.camera(&id)?;
    auth.manages()?;
    plan.validate().map_err(ApiError::bad_request)?;
    let camera = s.cameras.get(&id)?;
    if plan.continuous().is_some() && camera.capabilities.battery {
        return Err(ApiError::conflict(
            "unsupported",
            "a battery camera records its events only (24/7 would keep it awake)",
        ));
    }
    if !camera.streams.iter().any(|st| st.id == plan.stream) {
        return Err(ApiError::conflict("unsupported", "the camera has no such stream"));
    }
    let record = match plan.record {
        LocalRecord::Off => "off",
        LocalRecord::Events => "events",
        LocalRecord::Continuous => "continuous",
        LocalRecord::Schedule => "schedule",
    };
    s.local_recording.set_plan(&id, plan).map_err(ApiError::internal)?;
    let (cid, cname) = s.camera_subject(&id);
    s.audit(
        Actor::Device(&auth.0),
        AuditAction::CameraSettings,
        Some((&cid, &cname)),
        Some(&format!("hub_recording:{record}")),
    );
    Ok(Json(s.local_recording.status(&id)?))
}

#[derive(Deserialize)]
pub struct TimelineQuery {
    /// `YYYY-MM-DD`, the hub's local day.
    date: String,
    sources: Option<String>,
}

/// `GET /v1/cameras/{id}/timeline?date=YYYY-MM-DD[&sources=hub,cloud,sd]`.
pub async fn get_timeline(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Query(q): Query<TimelineQuery>,
) -> ApiResult<Json<Timeline>> {
    auth.history(&id)?;
    let date = NaiveDate::parse_from_str(&q.date, "%Y-%m-%d").map_err(|_| ApiError::bad_request("date is YYYY-MM-DD"))?;
    let sources = Sources::parse(q.sources.as_deref()).map_err(ApiError::bad_request)?;
    Ok(Json(timeline(&s, &id, date, sources).await?))
}

#[derive(Deserialize)]
pub struct SegmentQuery {
    /// RFC 3339.
    at: String,
    limit: Option<u32>,
}

/// `GET /v1/cameras/{id}/segments?at=&limit=`: the continuous segment that
/// holds `at` (or the next one), and those after it.
pub async fn get_segments(
    State(s): State<AppState>,
    auth: Authed,
    Path(id): Path<String>,
    Query(q): Query<SegmentQuery>,
) -> ApiResult<Json<SegmentPage>> {
    auth.history(&id)?;
    let at = DateTime::parse_from_rfc3339(&q.at)
        .map_err(|_| ApiError::bad_request("at is an RFC 3339 time"))?
        .with_timezone(&Utc);
    let limit = q.limit.unwrap_or(5).clamp(1, 50);
    // A segment is about a minute long (a little more with long GOPs).
    let rows = s.store.segments_from(&id, &(at - chrono::Duration::minutes(5)), limit + 10)?;
    let segments = rows
        .iter()
        .filter(|c| c.recording || c.started_at + chrono::Duration::milliseconds(c.duration_ms as i64) > at)
        .take(limit as usize)
        .map(|c| s.recorder.to_api(c))
        .collect();
    Ok(Json(SegmentPage { segments }))
}

/// Segments a crash or a hard stop left open: their row gets the length
/// and size of what the file holds (complete fragments), or goes when it
/// holds no video. Before the recorder closes open clips at start.
pub fn repair_open_segments(store: &Store, data_dir: &std::path::Path) {
    let Ok(open) = store.open_segments() else { return };
    for id in open {
        let path = data_dir.join("clips").join(format!("{id}.mp4"));
        match std::fs::read(&path) {
            Ok(data) if camstead_media::mp4::duration_ticks(&data) > 0 => {
                let ms = camstead_media::mp4::duration_ticks(&data) / 90;
                let _ = store.update_clip_progress(&id, ms, data.len() as u64, false);
            }
            _ => {
                let _ = std::fs::remove_file(&path);
                let _ = store.delete_clip(&id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame the muxer accepts: a keyframe carries SPS, PPS and an IDR
    /// slice, other frames a non-IDR slice.
    fn video(ts90k: u64, keyframe: bool, received: Instant, discontinuity: bool) -> Arc<VideoFrame> {
        let data: &[u8] = if keyframe {
            &[
                0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e, 0xab, 0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80, 0, 0, 0, 1, 0x65, 0x88, 0x84,
            ]
        } else {
            &[0, 0, 0, 1, 0x41, 0x9a, 0x02]
        };
        Arc::new(VideoFrame {
            seq: ts90k / 9000,
            data: Arc::from(data),
            keyframe,
            ts90k,
            received,
            discontinuity,
            session: 0,
            codec: camstead_media::VideoCodec::H264,
        })
    }

    struct Rig {
        core: Continuous,
        store: Arc<Store>,
        dir: PathBuf,
        /// The hub's clock at frame 0 (ms) and its instant.
        t0_ms: i64,
        t0: Instant,
    }

    impl Rig {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("camstead-continuous-{}", camstead_core::ids::new_id()));
            std::fs::create_dir_all(&dir).unwrap();
            let store = Arc::new(Store::open_in_memory().unwrap());
            let t0_ms = ms("2026-10-17T12:00:00Z".parse().unwrap());
            Self {
                core: Continuous::new("cam", dir.clone(), Arc::clone(&store)),
                store,
                dir,
                t0_ms,
                t0: Instant::now(),
            }
        }

        /// Feeds 10 fps frames, a keyframe every `gop` frames, from camera
        /// time `from_s` for `secs`, arriving `late_ms` after they were
        /// filmed; `ts0` is the camera's clock at hub time t0.
        fn feed(&mut self, stream: StreamId, ts0: u64, from_ms: i64, secs: u64, gop: u64, late_ms: i64) {
            let frames = secs * 10;
            for i in 0..frames {
                let t_ms = from_ms + (i as i64) * 100;
                let ts = ts0 + (t_ms as u64) * 90;
                let wall = self.t0_ms + t_ms + late_ms;
                let received = self.t0 + Duration::from_millis((t_ms + late_ms) as u64);
                let keyframe = ((t_ms / 100) as u64).is_multiple_of(gop);
                self.core.frame(stream, &video(ts, keyframe, received, false), wall, (896, 512));
            }
        }

        fn segments(&self) -> Vec<ClipRecord> {
            let from = at_ms(self.t0_ms - 3_600_000);
            let to = at_ms(self.t0_ms + 3_600_000);
            self.store
                .clips_between("cam", &from, &to)
                .unwrap()
                .into_iter()
                .filter(|c| c.segment.is_some())
                .collect()
        }

        fn gaps(&self) -> Vec<GapRecord> {
            self.store
                .gaps_between("cam", &at_ms(self.t0_ms - 3_600_000), &at_ms(self.t0_ms + 3_600_000))
                .unwrap()
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// A keyframe of a real picture size: `sps` (hex), a PPS, an IDR slice.
    fn picture(sps: &str, ts90k: u64, keyframe: bool, received: Instant) -> Arc<VideoFrame> {
        let mut data = vec![0, 0, 0, 1];
        if keyframe {
            data.extend(hex(sps));
            data.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80, 0, 0, 0, 1, 0x65, 0x88, 0x84]);
        } else {
            data.extend_from_slice(&[0x41, 0x9a, 0x02]);
        }
        Arc::new(VideoFrame {
            seq: ts90k / 9000,
            data: Arc::from(data),
            keyframe,
            ts90k,
            received,
            discontinuity: false,
            session: 0,
            codec: camstead_media::VideoCodec::H264,
        })
    }

    /// The E1 Pro's sub stream (896×512) and ffmpeg's 640×360.
    const SPS_896: &str = "67640033ac1514a0e010684000013d800018ce";
    const SPS_640: &str = "67640016acd940a02ff97011000003000100000300140f162d96";

    #[test]
    fn a_new_picture_starts_a_new_file_without_a_gap() {
        // 2026-10-17: a camera whose resolution changes on the same RTSP
        // session (its timestamps go on). Each file holds one picture, made
        // from that picture's own SPS whatever the stored size says.
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        for i in 0..200u64 {
            let sps = if i < 125 { SPS_896 } else { SPS_640 };
            let t_ms = i as i64 * 100;
            let f = picture(
                sps,
                1_000_000 + i * 9000,
                i % 10 == 0 || i == 125,
                r.t0 + Duration::from_millis(i * 100),
            );
            r.core.frame(StreamId::Sub, &f, r.t0_ms + t_ms, (896, 512));
        }
        r.core.end_span(r.t0_ms + 20_000);
        let segs = r.segments();
        assert_eq!(segs.len(), 2, "{segs:?}");
        assert_eq!(segs[0].duration_ms, 12_500, "cut where the new picture begins");
        assert_eq!(ms(segs[1].started_at), ms(segs[0].started_at) + 12_500, "no gap");
        assert!(r.gaps().is_empty(), "{:?}", r.gaps());
        let size = |s: &ClipRecord| {
            let data = std::fs::read(r.dir.join(format!("{}.mp4", s.id))).unwrap();
            let (_, init) = camstead_media::mp4::parse_init(&data).unwrap();
            (init.width, init.height)
        };
        assert_eq!(size(&segs[0]), (896, 512));
        assert_eq!(size(&segs[1]), (640, 360), "the picture's own size, not the stored one");
    }

    #[test]
    fn segments_are_contiguous_minutes_that_follow_the_cameras_clock() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        // 150 s of sub (keyframe every second), 80 ms on the way.
        r.feed(StreamId::Sub, 1_000_000, 0, 150, 10, 80);
        r.core.end_span(r.t0_ms + 150_080);
        let segs = r.segments();
        assert_eq!(segs.len(), 3, "{segs:?}");
        assert_eq!(segs[0].duration_ms, 60_000);
        assert_eq!(segs[1].duration_ms, 60_000);
        assert!((29_000..=30_000).contains(&segs[2].duration_ms), "{}", segs[2].duration_ms);
        // The first starts with its first frame (hub time), then each
        // starts where the last ended.
        assert_eq!(ms(segs[0].started_at), r.t0_ms + 80);
        for w in segs.windows(2) {
            let end = ms(w[0].started_at) + w[0].duration_ms as i64;
            assert_eq!(ms(w[1].started_at), end, "contiguous");
        }
        for s in &segs {
            assert!(!s.recording && s.segment == Some(StreamId::Sub));
            let data = std::fs::read(r.dir.join(format!("{}.mp4", s.id))).unwrap();
            assert_eq!(
                camstead_media::mp4::duration_ticks(&data) / 90,
                s.duration_ms,
                "the file holds what the row says"
            );
            assert_eq!(data.len() as u64, s.size_bytes);
        }
        assert!(r.gaps().is_empty(), "{:?}", r.gaps());
    }

    #[test]
    fn jittery_timestamps_still_join_up_to_the_millisecond() {
        // The E1 Pro's frames are stamped ±20 ms around 100 ms apart, and
        // its keyframes come every 4 s after a reset (2026-10-17): a minute
        // must end where the next keyframe begins, not where its own last
        // GOP seems to.
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        let mut seed: u64 = 7;
        for i in 0..1900u64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let jitter = (seed >> 33) % 3600;
            let ts = 1_000_000 + i * 9000 + jitter;
            let t_ms = (i * 100) as i64;
            let f = video(ts, i % 40 == 0, r.t0 + Duration::from_millis(t_ms as u64), false);
            r.core.frame(StreamId::Sub, &f, r.t0_ms + t_ms, (896, 512));
        }
        r.core.end_span(r.t0_ms + 190_000);
        let segs = r.segments();
        assert!(segs.len() >= 3, "{segs:?}");
        for w in segs.windows(2) {
            let end = ms(w[0].started_at) + w[0].duration_ms as i64;
            assert!((ms(w[1].started_at) - end).abs() <= 1, "{} vs {end}", ms(w[1].started_at));
            // Cut at the first keyframe past a minute (one every 4 s).
            assert!((59_900..=64_100).contains(&w[0].duration_ms), "{}", w[0].duration_ms);
        }
        assert!(r.gaps().is_empty());
    }

    #[test]
    fn a_camera_that_stops_sending_leaves_a_gap_with_its_reason() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        r.feed(StreamId::Sub, 0, 0, 20, 10, 50);
        // Nothing for 8 s: the tick ends the segment.
        let quiet = r.t0 + Duration::from_millis(23_000);
        r.core.tick(r.t0_ms + 23_000, quiet);
        assert!(!r.core.capturing(quiet));
        let (since, reason) = r.core.waiting().unwrap();
        assert_eq!((ms(since), reason), (r.t0_ms + 50 + 20_000, GapReason::NoVideo));
        // The camera comes back with frames it never sent in between (its
        // clock jumped 8 s).
        r.feed(StreamId::Sub, 0, 28_000, 10, 10, 50);
        r.core.end_span(r.t0_ms + 40_000);
        let segs = r.segments();
        assert_eq!(segs.len(), 2);
        assert_eq!(ms(segs[1].started_at), r.t0_ms + 50 + 28_000, "placed by the camera's clock");
        let gaps = r.gaps();
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert_eq!(ms(gaps[0].started_at), ms(segs[0].started_at) + segs[0].duration_ms as i64);
        assert_eq!(gaps[0].ended_at, segs[1].started_at);
        assert_eq!(gaps[0].reason, "no_video");
    }

    #[test]
    fn frames_the_camera_catches_up_with_join_on_without_a_gap() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        r.feed(StreamId::Sub, 0, 0, 10, 10, 50);
        // The camera pauses for 5 s and then sends what it held back, late
        // (its timestamps run on).
        r.core.tick(r.t0_ms + 15_000, r.t0 + Duration::from_millis(15_000));
        r.feed(StreamId::Sub, 0, 10_000, 10, 10, 5_050);
        r.core.end_span(r.t0_ms + 26_000);
        let segs = r.segments();
        assert_eq!(segs.len(), 2);
        let end0 = ms(segs[0].started_at) + segs[0].duration_ms as i64;
        assert_eq!(ms(segs[1].started_at), end0, "no hole: nothing was lost");
        assert!(r.gaps().is_empty(), "{:?}", r.gaps());
    }

    #[test]
    fn a_reconnect_starts_a_new_timebase() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        r.feed(StreamId::Sub, 5_000_000, 0, 12, 10, 50);
        // The camera rebooted: 40 s later a new session, its clock from 0.
        for i in 0..100u64 {
            let t_ms = 52_000 + i as i64 * 100;
            let f = video(i * 9000, i % 10 == 0, r.t0 + Duration::from_millis(t_ms as u64 + 50), i == 0);
            r.core.frame(StreamId::Sub, &f, r.t0_ms + t_ms + 50, (896, 512));
        }
        r.core.end_span(r.t0_ms + 63_000);
        let segs = r.segments();
        assert_eq!(segs.len(), 2);
        assert_eq!(
            ms(segs[1].started_at),
            r.t0_ms + 52_050,
            "the new session is placed on the hub's clock"
        );
        let gaps = r.gaps();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].ended_at, segs[1].started_at);
    }

    #[test]
    fn the_wait_for_the_first_keyframe_is_no_gap_but_a_camera_offline_at_the_start_is() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        // The first keyframe comes 0.9 s in.
        r.feed(StreamId::Sub, 0, 100, 5, 10, 0);
        r.core.end_span(r.t0_ms + 6_000);
        assert!(r.gaps().is_empty());
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        // Nothing for 30 s after the schedule began.
        r.feed(StreamId::Sub, 0, 30_000, 5, 10, 0);
        r.core.end_span(r.t0_ms + 36_000);
        let gaps = r.gaps();
        assert_eq!(gaps.len(), 1);
        assert_eq!((ms(gaps[0].started_at), ms(gaps[0].ended_at)), (r.t0_ms, r.t0_ms + 30_000));
    }

    #[test]
    fn a_span_that_ends_while_waiting_stores_the_gap_up_to_then() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        r.feed(StreamId::Sub, 0, 0, 5, 10, 0);
        r.core.close(Some(GapReason::Privacy), r.t0_ms + 5_000);
        // The schedule ends 60 s later, still in privacy mode.
        r.core.end_span(r.t0_ms + 65_000);
        let gaps = r.gaps();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].reason, "privacy");
        assert_eq!(ms(gaps[0].ended_at), r.t0_ms + 65_000);
    }

    #[test]
    fn hd_while_watched_is_its_own_segment() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        r.feed(StreamId::Sub, 0, 0, 10, 10, 0);
        // Sub paused for HD: main flows (its own clock), its first
        // keyframe 2 s after the last sub frame.
        r.feed(StreamId::Main, 777_000, 12_000, 10, 20, 0);
        r.core.end_span(r.t0_ms + 22_000);
        let segs = r.segments();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].segment, Some(StreamId::Sub));
        assert_eq!(segs[1].segment, Some(StreamId::Main));
        assert_eq!(ms(segs[1].started_at), r.t0_ms + 12_000);
        // The switch is a short gap, said as one.
        let gaps = r.gaps();
        assert_eq!(gaps.len(), 1);
        assert_eq!((ms(gaps[0].started_at), ms(gaps[0].ended_at)), (r.t0_ms + 10_000, r.t0_ms + 12_000));
    }

    #[test]
    fn a_camera_clock_running_ahead_is_pulled_back_at_a_cut() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        // The first frame came 400 ms late (it anchors), then the rest on time:
        // the camera's clock looks 400 ms ahead.
        let f = video(0, true, r.t0 + Duration::from_millis(400), false);
        r.core.frame(StreamId::Sub, &f, r.t0_ms + 400, (896, 512));
        r.feed(StreamId::Sub, 0, 100, 70, 10, 0);
        r.core.end_span(r.t0_ms + 71_000);
        let segs = r.segments();
        assert_eq!(segs.len(), 2);
        let end0 = ms(segs[0].started_at) + segs[0].duration_ms as i64;
        assert_eq!(end0 - ms(segs[1].started_at), 400, "a 400 ms overlap, never a hole");
    }

    #[test]
    fn a_camera_clock_that_stood_still_is_put_right_after_a_gap() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        r.feed(StreamId::Sub, 0, 0, 30, 10, 50);
        // The camera stops for 6 s, then goes on as if no time had passed
        // (its timestamps run on): every frame now arrives 6 s "late".
        r.core.tick(r.t0_ms + 34_000, r.t0 + Duration::from_millis(34_000));
        r.feed(StreamId::Sub, 0, 30_000, 100, 10, 6_050);
        r.core.end_span(r.t0_ms + 137_000);
        let segs = r.segments();
        assert_eq!(segs.len(), 3, "{segs:?}");
        // The segment after the pause is placed by the camera's clock (it
        // can't know yet), ...
        let end0 = ms(segs[0].started_at) + segs[0].duration_ms as i64;
        assert_eq!(ms(segs[1].started_at), end0);
        // ... and once a whole minute came 6 s late, the next one starts on
        // the hub's clock, after a gap.
        let end1 = ms(segs[1].started_at) + segs[1].duration_ms as i64;
        assert_eq!(ms(segs[2].started_at) - end1, 6_000);
        let gaps = r.gaps();
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert_eq!((ms(gaps[0].started_at), gaps[0].ended_at), (end1, segs[2].started_at));
    }

    #[test]
    fn a_segment_a_crash_left_open_keeps_what_its_file_holds() {
        let mut r = Rig::new();
        r.core.begin(r.t0_ms);
        // 25 s written, then the hub dies (no close).
        r.feed(StreamId::Sub, 0, 0, 25, 10, 0);
        let open = r.segments();
        assert!(open[0].recording);
        // And one whose file never got video.
        let empty = ClipRecord {
            id: camstead_core::ids::new_id(),
            started_at: at_ms(r.t0_ms + 30_000),
            ..open[0].clone()
        };
        r.store.insert_clip(&empty).unwrap();
        // `repair_open_segments` looks in `<data>/clips`.
        let data = r.dir.join("data");
        std::fs::create_dir_all(data.join("clips")).unwrap();
        std::fs::copy(
            r.dir.join(format!("{}.mp4", open[0].id)),
            data.join("clips").join(format!("{}.mp4", open[0].id)),
        )
        .unwrap();
        repair_open_segments(&r.store, &data);
        let segs = r.segments();
        assert_eq!(segs.len(), 1, "the empty one is gone");
        assert!(!segs[0].recording);
        // Complete fragments only: the GOP still pending at 24.x s is lost.
        assert_eq!(segs[0].duration_ms, 24_000);
    }

    /// A 16 kHz mono AAC frame (64 ms) filmed at camera time `ts90k`; its
    /// bytes say which.
    fn aac(n: u32, ts90k: u64, received: Instant) -> Arc<AacFrame> {
        Arc::new(AacFrame {
            data: Arc::from(&[0xa0, (n >> 8) as u8, n as u8][..]),
            ts90k,
            ts: ts90k * 16 / 90,
            sample_rate: 16_000,
            channels: 1,
            codec: camstead_media::audio::AudioCodec::Aac,
            received,
            session: 0,
        })
    }

    #[test]
    fn segments_carry_the_sound_in_step_and_the_sound_after_a_cut_stays_with_its_minute() {
        // The sound before a cut comes after its keyframe.
        sound_through_minutes(50, 104);
    }

    #[test]
    fn sound_that_comes_before_the_keyframe_of_its_minute_goes_to_that_minute() {
        // A big keyframe late on Wi-Fi: the next minute's first sound
        // arrives before the keyframe that opens it.
        sound_through_minutes(250, 70);
    }

    /// 130 s of video and sound through `Continuous`: video at 10 fps (a
    /// keyframe each second) arriving `video_late` ms after it was filmed,
    /// sound in 64 ms frames arriving `audio_late` ms after each began.
    /// Every frame heard lands in one minute, to the millisecond of its
    /// picture.
    fn sound_through_minutes(video_late: u64, audio_late: u64) {
        let mut r = Rig::new();
        r.core.set_audio(Some(AudioTrack {
            codec: camstead_media::audio::AudioCodec::Aac,
            asc: vec![0x14, 0x08],
            sample_rate: 16_000,
            channels: 1,
        }));
        r.core.begin(r.t0_ms);
        let ts0 = 1_000_000u64;
        let mut arrivals: Vec<(u64, Option<u32>, u64)> = Vec::new(); // (arrival ms, audio frame, capture ms)
        for i in 0..1300u64 {
            arrivals.push((i * 100 + video_late, None, i * 100));
        }
        let sound = (130_000 / 64) as u32;
        for n in 0..sound {
            let at = u64::from(n) * 64;
            arrivals.push((at + audio_late, Some(n), at));
        }
        arrivals.sort();
        for (arrival, audio, capture) in arrivals {
            let received = r.t0 + Duration::from_millis(arrival);
            let ts = ts0 + capture * 90;
            match audio {
                Some(n) => r.core.audio(aac(n, ts, received)),
                None => {
                    let f = video(ts, (capture / 100).is_multiple_of(10), received, false);
                    r.core.frame(StreamId::Sub, &f, r.t0_ms + arrival as i64, (896, 512));
                }
            }
            r.core.tick(r.t0_ms + arrival as i64, received);
        }
        r.core.end_span(r.t0_ms + 130_000 + video_late as i64 + 100);
        let segs = r.segments();
        assert_eq!(segs.len(), 3, "{segs:?}");
        let silent = camstead_media::audio::silent_aac(1).unwrap();
        let mut heard = std::collections::BTreeSet::new();
        for s in &segs {
            let data = std::fs::read(r.dir.join(format!("{}.mp4", s.id))).unwrap();
            assert_eq!(data.len() as u64, s.size_bytes, "the row has the tail's bytes too");
            assert!(!s.recording);
            // As long as the video: within a frame short, half a frame over.
            let video_ms = (camstead_media::mp4::duration_ticks(&data) / 90) as i64;
            let sound_ms = (camstead_media::mp4::audio_samples(&data) / 16) as i64;
            assert!((-32..64).contains(&(video_ms - sound_ms)), "{sound_ms} vs {video_ms}");
            for (at, bytes) in camstead_media::mp4::sound_samples(&data) {
                if bytes == silent {
                    continue;
                }
                let n = u32::from(bytes[1]) << 8 | u32::from(bytes[2]);
                assert!(heard.insert(n), "frame {n} written twice");
                // Where it plays (the segment's start + its time) against
                // when it was filmed (on the hub's clock, as late as the
                // video it's placed by): to the millisecond.
                let plays = ms(s.started_at) + (at / 16) as i64;
                let filmed = r.t0_ms + video_late as i64 + i64::from(n) * 64;
                assert!((plays - filmed).abs() <= 1, "frame {n}: plays {plays}, filmed {filmed}");
            }
        }
        // Every frame from the first keyframe to the last minute's end is
        // there, the ones that came after each cut included.
        let first = heard.first().copied().unwrap();
        let last = heard.last().copied().unwrap();
        assert_eq!(first, 0, "the first keyframe was filmed at 0");
        let missing: Vec<u32> = (first..=last).filter(|n| !heard.contains(n)).collect();
        assert!(missing.is_empty(), "missing {missing:?} between {first} and {last}");
        assert!(last + 3 >= sound - 1, "up to the end: {last} of {sound}");
    }

    #[test]
    fn sources_parse() {
        assert_eq!(
            Sources::parse(None).unwrap(),
            Sources {
                hub: true,
                sd: true,
                cloud: true
            }
        );
        assert_eq!(
            Sources::parse(Some("sd")).unwrap(),
            Sources {
                hub: false,
                sd: true,
                cloud: false
            }
        );
        assert!(Sources::parse(Some("hub,nas")).is_err());
    }

    // ---- the card's listings (2026-10-17 polish: "Card not reachable now")

    mod sd_listings {
        use std::sync::atomic::{AtomicU32, Ordering};

        use super::super::*;

        fn day() -> NaiveDate {
            NaiveDate::from_ymd_opt(2026, 10, 17).unwrap()
        }

        fn listing(n: usize) -> Vec<Recording> {
            (0..n)
                .map(|i| Recording {
                    id: format!("r{i}"),
                    start: "2026-10-17T14:00:00Z".parse().unwrap(),
                    end: "2026-10-17T14:01:00Z".parse().unwrap(),
                    size_bytes: 1,
                    stream: StreamId::Sub,
                })
                .collect()
        }

        fn busy() -> ApiError {
            ApiError::conflict("camera_offline", "the SD card didn't answer")
        }

        #[tokio::test(start_paused = true)]
        async fn a_listing_is_kept_a_while() {
            let l = SdListings::default();
            let searches = AtomicU32::new(0);
            let search = || async {
                searches.fetch_add(1, Ordering::SeqCst);
                Ok(listing(3))
            };
            assert_eq!(l.get("c", day(), SD_TODAY, search).await.unwrap().len(), 3);
            tokio::time::advance(Duration::from_secs(60)).await;
            l.get("c", day(), SD_TODAY, search).await.unwrap();
            assert_eq!(searches.load(Ordering::SeqCst), 1, "kept for two minutes");
            tokio::time::advance(SD_TODAY).await;
            l.get("c", day(), SD_TODAY, search).await.unwrap();
            assert_eq!(searches.load(Ordering::SeqCst), 2);
        }

        #[tokio::test(start_paused = true)]
        async fn one_search_at_a_time_and_the_one_waiting_gets_its_answer() {
            let l = SdListings::default();
            let searches = AtomicU32::new(0);
            // A slow camera: the search takes 12 s.
            let search = || async {
                searches.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_secs(12)).await;
                Ok(listing(2))
            };
            let (a, b) = tokio::join!(l.get("c", day(), SD_TODAY, search), l.get("c", day(), SD_TODAY, search));
            assert_eq!((a.unwrap().len(), b.unwrap().len()), (2, 2));
            assert_eq!(searches.load(Ordering::SeqCst), 1, "each search pauses the camera's video");
        }

        #[tokio::test(start_paused = true)]
        async fn a_camera_that_doesnt_answer_gets_its_last_listing() {
            let l = SdListings::default();
            l.get("c", day(), SD_TODAY, || async { Ok(listing(66)) }).await.unwrap();
            tokio::time::advance(SD_TODAY + Duration::from_secs(1)).await;
            // Busy: the listing from 2 minutes ago, not "not reachable".
            let served = l.get("c", day(), SD_TODAY, || async { Err(busy()) }).await.unwrap();
            assert_eq!(served.len(), 66);
            // It's still asked again next time, and a new answer replaces it.
            let fresh = l.get("c", day(), SD_TODAY, || async { Ok(listing(67)) }).await.unwrap();
            assert_eq!(fresh.len(), 67);
            // Too old to serve: the failure.
            tokio::time::advance(SD_PAST).await;
            let e = l.get("c", day(), SD_TODAY, || async { Err(busy()) }).await.unwrap_err();
            assert_eq!(e.code, "camera_offline");
        }

        #[tokio::test(start_paused = true)]
        async fn no_listing_yet_or_no_card_any_more_is_said() {
            let l = SdListings::default();
            let e = l.get("c", day(), SD_TODAY, || async { Err(busy()) }).await.unwrap_err();
            assert_eq!(e.code, "camera_offline");
            l.get("c", day(), SD_TODAY, || async { Ok(listing(1)) }).await.unwrap();
            tokio::time::advance(SD_TODAY).await;
            // The card was taken out: not the old listing.
            let gone = l
                .get("c", day(), SD_TODAY, || async {
                    Err(ApiError::conflict("unsupported", "no SD card"))
                })
                .await
                .unwrap_err();
            assert_eq!(gone.code, "unsupported");
            // Another camera, another day: their own.
            let other = l.get("d", day(), SD_TODAY, || async { Ok(listing(5)) }).await.unwrap();
            assert_eq!(other.len(), 5);
            l.forget("d");
            let e = l.get("d", day(), SD_TODAY, || async { Err(busy()) }).await.unwrap_err();
            assert_eq!(e.code, "camera_offline", "a formatted card's listing is gone");
        }
    }
}
