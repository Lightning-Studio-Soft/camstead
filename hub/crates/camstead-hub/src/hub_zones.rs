//! Hub zones at runtime (ADR 0112; `contracts/hub-api.md` → "Hub zones"):
//! each camera's motion zone, sensitivity and privacy zones applied by the
//! hub, on any camera.
//!
//! - [`ZoneState`] (in each camera's `Runtime`) keeps what the camera says
//!   (its detections, its boxes), what the hub's detector says, and decides
//!   with [`camstead_core::hub_zones::filter`] which detections count.
//! - **The detector** ([`spawn_detector`]) reads the camera's sub stream
//!   (warm on every mains camera) and runs on a thread of its own: OpenH264
//!   decodes (`camstead_picture::zones::MotionDecoder`), the core's
//!   [`MotionDetector`](camstead_core::motion::MotionDetector) decides. It
//!   starts on keyframes only, measures its own decoding, and decodes every
//!   frame when the [`Budget`] has room (a quarter of the hub's cores, at
//!   least half a core; a quarter of one core on a phone).
//! - **Privacy zones** paint the hub's pictures black ([`mask_picture`]); a
//!   picture that can't be masked isn't served.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use camstead_core::api::{Detection, StreamId};
use camstead_core::detection::MaskArea;
use camstead_core::hub_zones::{
    BOX_FRESH_MS, FilterInput, HubMotion, HubZones, MOTION_RECENT_MS, MotionBy, Position, PositionSource, ZonesConfig, ZonesStatus,
    ZonesUnavailable, filter,
};
use camstead_media::MediaEngine;
use tokio::task::JoinHandle;
use tracing::warn;

use crate::error::ApiError;

/// Milliseconds on the hub's monotonic clock: the detectors' and boxes'
/// time (a frame's `received`, or now).
pub fn mono_ms(at: Instant) -> u64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    // An hour back, so frames received before the first call still count.
    let base = *BASE.get_or_init(|| Instant::now().checked_sub(Duration::from_secs(3600)).unwrap_or_else(Instant::now));
    at.saturating_duration_since(base).as_millis() as u64
}

// ---------------------------------------------------------------- state

/// The hub's detector as last heard from.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct DetectorView {
    motion: Option<MotionBy>,
    cpu: Option<f32>,
    active: bool,
    last_motion: Option<u64>,
}

/// One camera's zones and what they decide from.
#[derive(Debug, Default)]
pub struct ZoneState {
    pub config: ZonesConfig,
    /// What the camera says is active now.
    raw: BTreeSet<Detection>,
    /// The camera's boxes, held while it holds their kind.
    camera_boxes: Vec<Position>,
    /// Other sources' boxes and when they came (they count for
    /// [`BOX_FRESH_MS`]).
    others: HashMap<PositionSource, (u64, Vec<Position>)>,
    /// The detector, while one runs.
    detector: Option<DetectorView>,
    /// Why no detector runs, with motion zones on.
    unavailable: Option<ZonesUnavailable>,
    /// Some source gave boxes since the hub started.
    seen_positions: bool,
    /// What [`ZoneState::decide`] returned last.
    was: BTreeSet<Detection>,
}

/// What the detector reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DetectorUpdate {
    /// Motion in the zone started or ended (`last_motion`: when last seen).
    Motion { active: bool, last_motion: Option<u64> },
    /// How it runs now and its measured share of one core (percent).
    Mode { motion: MotionBy, cpu: Option<f32> },
    /// It can't watch this camera (its stream turned out to be H.265).
    Unavailable(ZonesUnavailable),
}

impl ZoneState {
    /// From the stored JSON (`cameras.hub_zones`); none or unreadable: the
    /// defaults (motion zones off, no privacy zones).
    pub fn from_json(json: Option<&str>) -> Self {
        let config = json
            .and_then(|j| {
                serde_json::from_str(j)
                    .map_err(|e| warn!("stored hub zones unreadable, using the defaults: {e}"))
                    .ok()
            })
            .unwrap_or_default();
        Self { config, ..Self::default() }
    }

    /// The privacy zones in force (none when off).
    pub fn privacy(&self) -> &[MaskArea] {
        self.config.privacy.active()
    }

    /// The camera's detections now; its boxes of kinds it ended go.
    pub fn set_raw(&mut self, raw: BTreeSet<Detection>) {
        self.camera_boxes.retain(|p| raw.contains(&p.kind));
        self.raw = raw;
    }

    /// Every box `source` gives now (an empty list clears them).
    pub fn set_positions(&mut self, source: PositionSource, positions: Vec<Position>, now_ms: u64) {
        let positions: Vec<Position> = positions.into_iter().filter(Position::valid).collect();
        if !positions.is_empty() {
            self.seen_positions = true;
        }
        match source {
            PositionSource::Camera => self.camera_boxes = positions,
            other => {
                self.others.insert(other, (now_ms, positions));
            }
        }
    }

    /// A detector started (on keyframes, until it has measured itself).
    pub fn detector_started(&mut self) {
        self.detector = Some(DetectorView {
            motion: Some(MotionBy::Keyframes),
            ..DetectorView::default()
        });
        self.unavailable = None;
    }

    /// No detector: motion zones off, or `reason` it can't run.
    pub fn detector_stopped(&mut self, reason: Option<ZonesUnavailable>) {
        self.detector = None;
        self.unavailable = reason;
    }

    /// What the detector said; true when detections may change.
    pub fn detector_update(&mut self, update: DetectorUpdate) -> bool {
        match update {
            DetectorUpdate::Unavailable(reason) => {
                let was = self.detector.is_some();
                self.detector_stopped(Some(reason));
                was
            }
            DetectorUpdate::Mode { motion, cpu } => {
                let d = self.detector.get_or_insert_with(DetectorView::default);
                d.motion = Some(motion);
                d.cpu = cpu;
                self.unavailable = None;
                false
            }
            DetectorUpdate::Motion { active, last_motion } => {
                let d = self.detector.get_or_insert_with(DetectorView::default);
                let changed = d.active != active;
                d.active = active;
                d.last_motion = last_motion.or(d.last_motion);
                changed
            }
        }
    }

    /// Whether a detector runs (it adds motion to what the camera reports).
    pub fn detecting(&self) -> bool {
        self.config.motion.enabled && self.detector.is_some()
    }

    /// The detections that count now (`filter`), remembered for the next.
    pub fn decide(&mut self, now_ms: u64) -> BTreeSet<Detection> {
        let mut boxes: BTreeMap<Detection, Vec<Position>> = BTreeMap::new();
        let fresh = self
            .others
            .values()
            .filter(|(at, _)| now_ms < at + BOX_FRESH_MS)
            .flat_map(|(_, b)| b.iter());
        for p in self.camera_boxes.iter().chain(fresh) {
            boxes.entry(p.kind).or_default().push(*p);
        }
        let hub = self.detector.filter(|_| self.config.motion.enabled).map(|d| HubMotion {
            active: d.active,
            recent: d.last_motion.is_some_and(|t| now_ms < t + MOTION_RECENT_MS),
        });
        let out = filter(&FilterInput {
            zone: &self.config.motion,
            privacy: self.config.privacy.active(),
            raw: &self.raw,
            boxes: &boxes,
            hub,
            was: &self.was,
        });
        self.was.clone_from(&out);
        out
    }

    pub fn status(&self) -> ZonesStatus {
        let off = ZonesStatus {
            motion: MotionBy::Off,
            reason: None,
            cpu_percent: None,
        };
        if !self.config.motion.enabled {
            return off;
        }
        if let Some(d) = self.detector {
            return ZonesStatus {
                motion: d.motion.unwrap_or(MotionBy::Keyframes),
                cpu_percent: d.cpu,
                ..off
            };
        }
        if self.seen_positions {
            return ZonesStatus {
                motion: MotionBy::Positions,
                ..off
            };
        }
        ZonesStatus {
            motion: MotionBy::Unavailable,
            reason: Some(self.unavailable.unwrap_or(ZonesUnavailable::NoStream)),
            ..off
        }
    }

    pub fn view(&self) -> HubZones {
        HubZones::new(&self.config, self.status())
    }
}

// ---------------------------------------------------------------- pictures

/// `jpeg` with `areas` painted black. None: the same bytes. A picture that
/// can't be masked is an error, never sent unmasked (ADR 0112).
pub async fn mask_picture(jpeg: Bytes, areas: Vec<MaskArea>) -> Result<Bytes, ApiError> {
    if areas.is_empty() {
        return Ok(jpeg);
    }
    mask_with_decoder(jpeg, areas).await
}

#[cfg(feature = "keyframe-pictures")]
async fn mask_with_decoder(jpeg: Bytes, areas: Vec<MaskArea>) -> Result<Bytes, ApiError> {
    camstead_picture::zones::mask(Arc::from(&jpeg[..]), areas)
        .await
        .map(Bytes::from)
        .map_err(|e| ApiError::conflict("camera_offline", format!("the picture couldn't be masked: {e}")))
}

#[cfg(not(feature = "keyframe-pictures"))]
async fn mask_with_decoder(_jpeg: Bytes, _areas: Vec<MaskArea>) -> Result<Bytes, ApiError> {
    Err(ApiError::conflict("unsupported", "this hub can't mask pictures"))
}

// ---------------------------------------------------------------- budget

/// What the detectors together may use, in percent of one core.
#[derive(Debug)]
pub struct Budget {
    limit: f32,
    used: Mutex<HashMap<String, f32>>,
}

impl Budget {
    pub fn new(limit: f32) -> Self {
        Self {
            limit,
            used: Mutex::new(HashMap::new()),
        }
    }

    /// A quarter of one core on a phone; elsewhere a quarter of the cores,
    /// at least half a core.
    pub fn limit_for(cores: usize, phone: bool) -> f32 {
        if phone { 25.0 } else { (cores as f32 * 25.0).max(50.0) }
    }

    /// The hub's.
    pub fn global() -> &'static Budget {
        static B: OnceLock<Budget> = OnceLock::new();
        B.get_or_init(|| {
            let cores = std::thread::available_parallelism().map_or(1, usize::from);
            Budget::new(Self::limit_for(cores, cfg!(any(target_os = "android", target_os = "ios"))))
        })
    }

    pub fn set(&self, id: &str, cpu: f32) {
        self.used.lock().expect("poisoned").insert(id.to_string(), cpu);
    }

    pub fn remove(&self, id: &str) {
        self.used.lock().expect("poisoned").remove(id);
    }

    /// The detectors use more than the limit.
    pub fn over(&self) -> bool {
        self.used.lock().expect("poisoned").values().sum::<f32>() > self.limit
    }

    /// Whether `id` may use `cpu` beside the others.
    pub fn fits(&self, id: &str, cpu: f32) -> bool {
        let others: f32 = self
            .used
            .lock()
            .expect("poisoned")
            .iter()
            .filter(|(k, _)| k.as_str() != id)
            .map(|(_, v)| v)
            .sum();
        others + cpu <= self.limit
    }
}

// ---------------------------------------------------------------- detector

/// What a detector watches: a change restarts it.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectorSpec {
    pub camera_id: String,
    pub stream: StreamId,
    pub sensitivity: u8,
    /// `GRID_W × GRID_H` blocks, true where motion counts.
    pub mask: Vec<bool>,
}

impl DetectorSpec {
    pub fn new(camera_id: &str, stream: StreamId, config: &ZonesConfig) -> Self {
        use camstead_core::motion::{GRID_H, GRID_W};
        Self {
            camera_id: camera_id.to_string(),
            stream,
            sensitivity: config.motion.sensitivity,
            mask: config.motion.zone.block_mask(GRID_W, GRID_H, config.privacy.active()),
        }
    }
}

/// A running detector; dropped, it stops (its thread with it).
pub struct DetectorHandle {
    pub spec: DetectorSpec,
    task: JoinHandle<()>,
}

impl Drop for DetectorHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub type OnUpdate = Arc<dyn Fn(DetectorUpdate) + Send + Sync>;

/// Starts a detector on `spec`'s stream; `on` hears from it (on the
/// runtime, so it may start tasks).
pub fn spawn_detector(engine: Arc<MediaEngine>, spec: DetectorSpec, on: OnUpdate) -> DetectorHandle {
    let task = tokio::spawn(run(engine, spec.clone(), on));
    DetectorHandle { spec, task }
}

/// Frames waiting for the detector's thread; more and it's behind (frames
/// dropped, decoding starts again at a keyframe).
#[cfg_attr(not(feature = "keyframe-pictures"), allow(dead_code))]
const FRAME_QUEUE: usize = 32;
/// The detector measures itself over this long.
#[cfg_attr(not(feature = "keyframe-pictures"), allow(dead_code))]
const WINDOW: Duration = Duration::from_secs(10);
/// After falling back to keyframes, this long before decoding every frame
/// is tried again.
#[cfg_attr(not(feature = "keyframe-pictures"), allow(dead_code))]
const RETRY_FULL: Duration = Duration::from_secs(60);

#[cfg(not(feature = "keyframe-pictures"))]
async fn run(_engine: Arc<MediaEngine>, _spec: DetectorSpec, on: OnUpdate) {
    on(DetectorUpdate::Unavailable(ZonesUnavailable::NoDecoder));
}

#[cfg(feature = "keyframe-pictures")]
async fn run(engine: Arc<MediaEngine>, spec: DetectorSpec, on: OnUpdate) {
    use camstead_media::{SourceKey, VideoCodec};
    use tokio::sync::{broadcast, mpsc};

    let (frames_tx, frames_rx) = std::sync::mpsc::sync_channel(FRAME_QUEUE);
    let (updates_tx, mut updates) = mpsc::unbounded_channel();
    let gap = Arc::new(AtomicBool::new(true));
    {
        let (thread_spec, gap) = (spec.clone(), Arc::clone(&gap));
        let started = std::thread::Builder::new()
            .name("camstead-zones".into())
            .spawn(move || detect(&thread_spec, &frames_rx, &gap, &updates_tx));
        if let Err(e) = started {
            warn!(camera = %spec.camera_id, "motion detector thread: {e}");
            on(DetectorUpdate::Unavailable(ZonesUnavailable::NoDecoder));
            return;
        }
    }
    let key = SourceKey::new(&spec.camera_id, spec.stream);
    let mut h265 = false;
    loop {
        let Some(source) = engine.source(&key) else {
            // Not registered (yet): look again in a moment, still passing on
            // what the thread says (motion ending).
            if pause(Duration::from_secs(2), &mut updates, &on).await.is_err() {
                return;
            }
            continue;
        };
        // Held open while the detector runs (a sub stream is warm anyway).
        source.acquire();
        source.start();
        let (_, mut rx) = source.subscribe();
        gap.store(true, Ordering::SeqCst);
        let ended = loop {
            tokio::select! {
                got = rx.recv() => match got {
                    Ok(f) => {
                        if f.codec != VideoCodec::H264 {
                            if !h265 {
                                h265 = true;
                                on(DetectorUpdate::Unavailable(ZonesUnavailable::H265));
                            }
                            continue;
                        }
                        h265 = false;
                        match frames_tx.try_send(f) {
                            Ok(()) => {}
                            Err(std::sync::mpsc::TrySendError::Full(_)) => gap.store(true, Ordering::SeqCst),
                            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break true,
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => gap.store(true, Ordering::SeqCst),
                    // The source was replaced (new links): take the new one.
                    Err(broadcast::error::RecvError::Closed) => break false,
                },
                u = updates.recv() => match u {
                    Some(u) => on(u),
                    None => break true,
                },
            }
        };
        source.release();
        if ended || pause(Duration::from_secs(1), &mut updates, &on).await.is_err() {
            return;
        }
    }
}

/// Waits `d`, passing on the detector's updates; `Err` when it stopped.
#[cfg(feature = "keyframe-pictures")]
async fn pause(d: Duration, updates: &mut tokio::sync::mpsc::UnboundedReceiver<DetectorUpdate>, on: &OnUpdate) -> Result<(), ()> {
    let until = tokio::time::Instant::now() + d;
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(until) => return Ok(()),
            u = updates.recv() => match u {
                Some(u) => on(u),
                None => return Err(()),
            },
        }
    }
}

/// The detector's thread: decodes, detects, measures itself.
#[cfg(feature = "keyframe-pictures")]
fn detect(
    spec: &DetectorSpec,
    frames: &std::sync::mpsc::Receiver<Arc<camstead_media::VideoFrame>>,
    gap: &AtomicBool,
    out: &tokio::sync::mpsc::UnboundedSender<DetectorUpdate>,
) {
    use camstead_core::motion::MotionDetector;
    use camstead_picture::zones::MotionDecoder;
    use std::sync::mpsc::RecvTimeoutError;

    struct Leave<'a>(&'a str);
    impl Drop for Leave<'_> {
        fn drop(&mut self) {
            Budget::global().remove(self.0);
        }
    }
    let _leave = Leave(&spec.camera_id);
    let budget = Budget::global();
    let Ok(mut decoder) = MotionDecoder::new() else {
        let _ = out.send(DetectorUpdate::Unavailable(ZonesUnavailable::NoDecoder));
        return;
    };
    let mut mode = MotionBy::Keyframes;
    let mut detector = MotionDetector::new(spec.sensitivity, spec.mask.clone(), true);
    // Decoding every frame is tried after the first measure.
    let mut switched = Instant::now().checked_sub(RETRY_FULL).unwrap_or_else(Instant::now);
    let mut was_active = false;
    let mut window = Window::new();
    let _ = out.send(DetectorUpdate::Mode { motion: mode, cpu: None });
    loop {
        match frames.recv_timeout(Duration::from_millis(500)) {
            Ok(frame) => {
                window.frames += 1;
                if gap.swap(false, Ordering::SeqCst) {
                    decoder.reset();
                }
                if mode == MotionBy::Pixels || frame.keyframe {
                    let at = mono_ms(frame.received);
                    let t = Instant::now();
                    match decoder.decode(&frame.data, frame.keyframe) {
                        Ok(Some(grid)) if detector.wants(at) => {
                            detector.push(at, &grid);
                        }
                        Ok(_) => {}
                        Err(e) => tracing::debug!(camera = %spec.camera_id, "motion decode: {e}"),
                    }
                    let took = t.elapsed();
                    window.decoding += took;
                    if frame.keyframe {
                        window.keyframes += 1;
                        window.keyframe_decoding += took;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let active = detector.tick(mono_ms(Instant::now()));
        if active != was_active {
            was_active = active;
            let _ = out.send(DetectorUpdate::Motion {
                active,
                last_motion: detector.last_motion(),
            });
        }
        let elapsed = window.started.elapsed();
        if elapsed < WINDOW {
            continue;
        }
        let cpu = window.cpu(elapsed);
        budget.set(&spec.camera_id, cpu);
        match mode {
            MotionBy::Pixels if budget.over() => {
                mode = MotionBy::Keyframes;
                switched = Instant::now();
                detector = MotionDetector::new(spec.sensitivity, spec.mask.clone(), true);
                tracing::info!(camera = %spec.camera_id, cpu, "motion detector: keyframes only (over the hub's budget)");
            }
            MotionBy::Keyframes if switched.elapsed() >= RETRY_FULL => {
                if let Some(full) = window.full_estimate(elapsed)
                    && budget.fits(&spec.camera_id, full)
                {
                    mode = MotionBy::Pixels;
                    budget.set(&spec.camera_id, full);
                    decoder.reset();
                    detector = MotionDetector::new(spec.sensitivity, spec.mask.clone(), false);
                    tracing::info!(camera = %spec.camera_id, estimate = full, "motion detector: every frame");
                }
            }
            _ => {}
        }
        if was_active && !detector.active() {
            was_active = false;
            let _ = out.send(DetectorUpdate::Motion {
                active: false,
                last_motion: detector.last_motion(),
            });
        }
        let _ = out.send(DetectorUpdate::Mode {
            motion: mode,
            cpu: Some((cpu * 10.0).round() / 10.0),
        });
        window = Window::new();
    }
}

/// What a detector measured of itself.
#[cfg_attr(not(feature = "keyframe-pictures"), allow(dead_code))]
struct Window {
    started: Instant,
    frames: u32,
    keyframes: u32,
    decoding: Duration,
    keyframe_decoding: Duration,
}

#[cfg_attr(not(feature = "keyframe-pictures"), allow(dead_code))]
impl Window {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            frames: 0,
            keyframes: 0,
            decoding: Duration::ZERO,
            keyframe_decoding: Duration::ZERO,
        }
    }

    /// Its share of one core (percent).
    fn cpu(&self, elapsed: Duration) -> f32 {
        (self.decoding.as_secs_f64() / elapsed.as_secs_f64().max(0.001) * 100.0) as f32
    }

    /// Decoding every frame would cost about this (percent), from its
    /// keyframes: pessimistic, a keyframe costs more than a P frame.
    fn full_estimate(&self, elapsed: Duration) -> Option<f32> {
        if self.keyframes == 0 {
            return None;
        }
        let per_frame = self.keyframe_decoding.as_secs_f64() / f64::from(self.keyframes);
        let fps = f64::from(self.frames) / elapsed.as_secs_f64().max(0.001);
        Some((per_frame * fps * 100.0) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_core::hub_zones::{GRID_COLS, GRID_ROWS};

    fn left_half() -> ZonesConfig {
        let mut c = ZonesConfig::default();
        c.motion.enabled = true;
        let mut cells = String::new();
        for _ in 0..GRID_ROWS {
            for col in 0..GRID_COLS {
                cells.push(if col < GRID_COLS / 2 { '1' } else { '0' });
            }
        }
        c.motion.zone.cells = cells;
        c
    }

    fn person(left: f64, right: f64) -> Position {
        Position::from_fractions(Detection::Person, left, 0.2, right, 0.9).unwrap()
    }

    fn set(kinds: &[Detection]) -> BTreeSet<Detection> {
        kinds.iter().copied().collect()
    }

    #[test]
    fn zones_off_pass_the_camera_through() {
        let mut z = ZoneState::default();
        z.set_raw(set(&[Detection::Person, Detection::Motion]));
        assert_eq!(z.decide(0), set(&[Detection::Person, Detection::Motion]));
        assert_eq!(z.status().motion, MotionBy::Off);
    }

    #[test]
    fn the_cameras_boxes_place_its_detections() {
        let mut z = ZoneState {
            config: left_half(),
            ..ZoneState::default()
        };
        // Outside the zone: not counted; inside: counted.
        z.set_positions(PositionSource::Camera, vec![person(0.7, 0.9)], 0);
        z.set_raw(set(&[Detection::Person]));
        assert!(z.decide(0).is_empty());
        z.set_positions(PositionSource::Camera, vec![person(0.1, 0.3)], 100);
        assert_eq!(z.decide(100), set(&[Detection::Person]));
        // The camera ends it: its boxes go with it.
        z.set_raw(BTreeSet::new());
        assert!(z.decide(200).is_empty());
        assert_eq!(z.status().motion, MotionBy::Positions);
    }

    #[test]
    fn another_sources_boxes_count_while_fresh() {
        let mut z = ZoneState {
            config: left_half(),
            ..ZoneState::default()
        };
        z.set_positions(PositionSource::Hub, vec![person(0.1, 0.3)], 1_000);
        assert_eq!(z.decide(1_500), set(&[Detection::Person]));
        assert!(z.decide(1_000 + BOX_FRESH_MS).is_empty());
    }

    #[test]
    fn the_hubs_motion_replaces_the_cameras_and_gates_objects() {
        let mut z = ZoneState {
            config: left_half(),
            ..ZoneState::default()
        };
        z.detector_started();
        z.set_raw(set(&[Detection::Motion, Detection::Person, Detection::Visitor]));
        // The hub saw nothing in the zone: only the doorbell.
        assert_eq!(z.decide(0), set(&[Detection::Visitor]));
        assert!(z.detector_update(DetectorUpdate::Motion {
            active: true,
            last_motion: Some(10),
        }));
        assert_eq!(z.decide(20), set(&[Detection::Motion, Detection::Person, Detection::Visitor]));
        // Motion ends; the person stays while the camera holds it.
        z.detector_update(DetectorUpdate::Motion {
            active: false,
            last_motion: Some(10),
        });
        assert_eq!(z.decide(10 + MOTION_RECENT_MS + 1), set(&[Detection::Person, Detection::Visitor]));
        assert_eq!(z.status().motion, MotionBy::Keyframes);
        // An H.265 stream: the detector stops and the camera's pass.
        z.detector_update(DetectorUpdate::Unavailable(ZonesUnavailable::H265));
        let s = z.status();
        assert_eq!((s.motion, s.reason), (MotionBy::Unavailable, Some(ZonesUnavailable::H265)));
        assert_eq!(z.decide(99_999), set(&[Detection::Motion, Detection::Person, Detection::Visitor]));
    }

    #[test]
    fn stored_zones_come_back_and_bad_ones_fall_back() {
        let json = serde_json::to_string(&left_half()).unwrap();
        assert_eq!(ZoneState::from_json(Some(&json)).config, left_half());
        assert_eq!(ZoneState::from_json(Some("{nope")).config, ZonesConfig::default());
        assert_eq!(ZoneState::from_json(None).config, ZonesConfig::default());
    }

    #[test]
    fn the_budget_is_shared() {
        assert_eq!(Budget::limit_for(1, false), 50.0);
        assert_eq!(Budget::limit_for(32, false), 800.0);
        assert_eq!(Budget::limit_for(8, true), 25.0);
        let b = Budget::new(25.0);
        b.set("a", 10.0);
        assert!(b.fits("b", 15.0));
        assert!(!b.fits("b", 15.1));
        assert!(b.fits("a", 25.0), "its own share doesn't count against it");
        b.set("b", 16.0);
        assert!(b.over());
        b.remove("a");
        assert!(!b.over());
    }

    #[tokio::test]
    async fn an_empty_mask_list_leaves_the_picture_alone() {
        let jpeg = Bytes::from_static(b"not even a jpeg");
        assert_eq!(mask_picture(jpeg.clone(), Vec::new()).await.unwrap(), jpeg);
        let area = MaskArea {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        };
        assert!(mask_picture(jpeg, vec![area]).await.is_err(), "unmaskable: refused");
    }
}
