//! The hub's free local AI (ADR 0113): the models on disk and their
//! downloads, the owner's switches, and one worker thread that looks at
//! pictures with backpressure. The models are `camstead_ai`'s.
//!
//! - **Samples**: while a camera is busy, [`crate::cameras`] hands the
//!   newest keyframe here at most once per tier interval; latest wins per
//!   camera. Detection on it reports [`Outcome::Seen`].
//! - **Event pictures**: each event's picture once: detection (labels,
//!   boxes), the search embedding, then its caption (queued last).
//! - Results go to the store; [`Outcome`]s go to `lib.rs`'s task, which
//!   feeds the cameras and the app's updates.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use camstead_ai::catalog::{self, Spec, Task};
use camstead_ai::detect::{Detector, Found, Kind};
use camstead_ai::models::Models;
use camstead_ai::tier::{Machine, Tier};
use camstead_ai::{Rgb, caption::Captioner, clip};
use camstead_core::api::Detection;
use camstead_core::hub_zones::Position;
use camstead_core::local_ai::{
    AiMachine, AiModel, AiPatch, AiQueue, AiStatus, AiTask, AiTaskStatus, AiTier, EventSearch, ModelState, SearchBy, SearchHit,
};
use camstead_core::scenery::{self, Scenery};
use camstead_store::Store;
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::error::ApiError;

/// Event pictures and captions waiting, each; the oldest goes when full.
pub const QUEUE_CAP: usize = 64;
/// A kind the hub saw stays active this long after it was last seen.
pub const HOLD: Duration = Duration::from_secs(10);
/// Where the owner's switches are kept.
const SETTINGS_KEY: &str = "ai_tasks";
/// A search model's events looked at, newest first, on a machine with 8
/// cores or more; [`SEARCH_WINDOW_SMALL`] on a smaller one.
const SEARCH_WINDOW: u32 = 20_000;
const SEARCH_WINDOW_SMALL: u32 = 5_000;
/// The kinds the hub's detection can raise.
pub const KINDS: [Detection; 3] = [Detection::Person, Detection::Vehicle, Detection::Pet];
/// How long a search waits for a free slot before the hub answers busy.
pub const SEARCH_WAIT: Duration = Duration::from_secs(3);
/// Below this, a picture search finds nothing (CLIP's cosine for unrelated
/// words and pictures sits around 0.15–0.2).
const SEARCH_FLOOR: f32 = 0.2;

/// What the worker tells the rest of the hub.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Detection on camera `camera_id`'s picture now: the boxes of each
    /// kind seen, and the labels by kind ("dog" for `pet`).
    Seen {
        camera_id: String,
        positions: Vec<Position>,
        labels: BTreeMap<Detection, Vec<String>>,
    },
    /// These events have new AI results in the store.
    Updated { event_ids: Vec<String> },
}

#[derive(Debug, Clone)]
struct EventJob {
    event_ids: Vec<String>,
    camera_id: String,
    jpeg: Bytes,
}

#[derive(Default)]
struct Queue {
    samples: VecDeque<(String, Bytes)>,
    events: VecDeque<EventJob>,
    captions: VecDeque<EventJob>,
    dropped: u64,
    analysed: u64,
    last_ms: Option<u32>,
    busy: bool,
    stop: bool,
}

impl Queue {
    fn waiting(&self) -> usize {
        self.samples.len() + self.events.len() + self.captions.len() + usize::from(self.busy)
    }
}

enum Job {
    Sample(String, Bytes),
    Event(EventJob),
    Caption(EventJob),
}

#[derive(Default)]
struct Downloads {
    running: HashMap<Task, tokio::task::AbortHandle>,
    failed: HashMap<Task, String>,
}

pub struct Ai {
    models: Models,
    machine: Machine,
    tier: Tier,
    tier_reason: &'static str,
    store: Arc<Store>,
    /// `<mirror>/<model id>/<file>` instead of the catalog's URLs.
    mirror: Option<String>,
    http: reqwest::Client,
    on: Mutex<BTreeSet<Task>>,
    downloads: Mutex<Downloads>,
    queue: Arc<(Mutex<Queue>, Condvar)>,
    text: Mutex<Option<(String, clip::TextEmbedder)>>,
    outcomes: mpsc::UnboundedSender<Outcome>,
    /// Searches running at once, hub-wide: two on a big machine, one on a
    /// small one; each scores up to [`Self::search_window`] embeddings.
    search_slots: Arc<tokio::sync::Semaphore>,
    search_window: u32,
    /// What is part of each camera's scene, by camera id; times are since
    /// `started`.
    scenery: Mutex<HashMap<String, Scenery>>,
    started: Instant,
}

impl std::fmt::Debug for Ai {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ai").field("tier", &self.tier).finish_non_exhaustive()
    }
}

fn task_of(t: AiTask) -> Task {
    match t {
        AiTask::Detection => Task::Detection,
        AiTask::Search => Task::Search,
        AiTask::Captions => Task::Captions,
    }
}

fn api_task(t: Task) -> AiTask {
    match t {
        Task::Detection => AiTask::Detection,
        Task::Search => AiTask::Search,
        Task::Captions => AiTask::Captions,
    }
}

fn api_tier(t: Tier) -> AiTier {
    match t {
        Tier::Off => AiTier::Off,
        Tier::Phone => AiTier::Phone,
        Tier::Small => AiTier::Small,
        Tier::Desktop => AiTier::Desktop,
    }
}

/// The hub's kind for what the detector found.
pub fn detection_of(kind: Kind) -> Detection {
    match kind {
        Kind::Person => Detection::Person,
        Kind::Vehicle => Detection::Vehicle,
        Kind::Pet => Detection::Pet,
    }
}

/// Where something was found, with its score in percent.
fn position(f: &Found) -> Option<Position> {
    let mut p = Position::from_fractions(detection_of(f.kind), f.left.into(), f.top.into(), f.right.into(), f.bottom.into())?;
    p.score = Some((f.score.clamp(0.0, 1.0) * 100.0).round() as u8);
    Some(p)
}

/// Boxes and labels by kind, most sure first.
pub fn positions(found: &[Found]) -> (Vec<Position>, BTreeMap<Detection, Vec<String>>) {
    let mut sorted: Vec<&Found> = found.iter().collect();
    sorted.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut boxes = Vec::new();
    let mut labels: BTreeMap<Detection, Vec<String>> = BTreeMap::new();
    for f in sorted {
        let kind = detection_of(f.kind);
        boxes.extend(position(f));
        let l = labels.entry(kind).or_default();
        if !l.iter().any(|x| x == f.label) {
            l.push(f.label.to_string());
        }
    }
    (boxes, labels)
}

/// Every label, most sure kind first, once each.
fn all_labels(found: &[Found]) -> Vec<String> {
    let mut sorted: Vec<&Found> = found.iter().collect();
    sorted.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut out: Vec<String> = Vec::new();
    for f in sorted {
        if !out.iter().any(|x| x == f.label) {
            out.push(f.label.to_string());
        }
    }
    out
}

impl Ai {
    /// The AI of a hub whose data is in `data_dir`; `phone`: the hub runs
    /// inside the app. Starts the worker thread. `CAMSTEAD_AI_MIRROR`
    /// points downloads at a mirror.
    pub fn start(store: Arc<Store>, data_dir: &std::path::Path, phone: bool) -> (Arc<Self>, mpsc::UnboundedReceiver<Outcome>) {
        let machine = Machine::here(phone);
        Self::start_on(store, data_dir.join("models"), machine, std::env::var("CAMSTEAD_AI_MIRROR").ok())
    }

    pub fn start_on(
        store: Arc<Store>,
        models_dir: PathBuf,
        machine: Machine,
        mirror: Option<String>,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<Outcome>) {
        let (tier, tier_reason) = machine.tier();
        let big = machine.cores >= 8;
        let on: BTreeSet<Task> = store
            .meta(SETTINGS_KEY)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str::<AiPatch>(&v).ok())
            .map(|p| AiTask::ALL.into_iter().filter(|t| p.get(*t) == Some(true)).map(task_of).collect())
            .unwrap_or_default();
        let http = crate::http::client_builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()
            .expect("http client");
        let (tx, rx) = mpsc::unbounded_channel();
        let ai = Arc::new(Self {
            models: Models::new(models_dir),
            machine,
            tier,
            tier_reason,
            store,
            mirror: mirror.map(|m| m.trim_end_matches('/').to_string()),
            http,
            on: Mutex::new(on),
            downloads: Mutex::new(Downloads::default()),
            queue: Arc::new((Mutex::new(Queue::default()), Condvar::new())),
            text: Mutex::new(None),
            outcomes: tx,
            search_slots: Arc::new(tokio::sync::Semaphore::new(if big { 2 } else { 1 })),
            search_window: if big { SEARCH_WINDOW } else { SEARCH_WINDOW_SMALL },
            scenery: Mutex::default(),
            started: Instant::now(),
        });
        // Models of tasks no longer on, or of another tier, go.
        let keep: Vec<&Spec> = ai.wanted_specs();
        ai.models.tidy(&keep);
        let worker = Arc::downgrade(&ai);
        let queue = Arc::clone(&ai.queue);
        std::thread::Builder::new()
            .name("camstead-ai".into())
            .spawn(move || work(&worker, &queue))
            .expect("ai thread");
        info!(tier = tier.as_str(), reason = tier_reason, "local AI");
        (ai, rx)
    }

    /// Resumes the downloads of tasks that are on (a restart cut them).
    pub fn resume(self: &Arc<Self>) {
        let on: Vec<Task> = self.on.lock().expect("poisoned").iter().copied().collect();
        for task in on {
            if let Some(spec) = self.spec(task)
                && !self.models.installed(spec)
            {
                self.download(task, spec);
            }
        }
    }

    pub fn stop(&self) {
        let (q, cv) = &*self.queue;
        q.lock().expect("poisoned").stop = true;
        cv.notify_all();
    }

    fn spec(&self, task: Task) -> Option<&'static Spec> {
        catalog::for_task(task, self.tier)
    }

    fn wanted_specs(&self) -> Vec<&'static Spec> {
        self.on.lock().expect("poisoned").iter().filter_map(|t| self.spec(*t)).collect()
    }

    /// The task is on and its model is on disk.
    pub fn ready(&self, task: Task) -> Option<&'static Spec> {
        if !self.on.lock().expect("poisoned").contains(&task) {
            return None;
        }
        self.spec(task).filter(|s| self.models.installed(s))
    }

    /// How often to look at a busy camera, when detection is ready and the
    /// tier samples.
    pub fn sample_every(&self) -> Option<Duration> {
        self.ready(Task::Detection)?;
        self.tier.sample_every()
    }

    /// Detection runs on event pictures (the hub raises kinds from them).
    pub fn detects(&self) -> bool {
        self.ready(Task::Detection).is_some()
    }

    fn any_ready(&self) -> bool {
        Task::ALL.into_iter().any(|t| self.ready(t).is_some())
    }

    /// The newest picture of a busy camera: replaces one not looked at yet.
    pub fn sample(&self, camera_id: &str, jpeg: Bytes) {
        if self.sample_every().is_none() {
            return;
        }
        let (q, cv) = &*self.queue;
        let mut q = q.lock().expect("poisoned");
        if let Some(slot) = q.samples.iter_mut().find(|(c, _)| c == camera_id) {
            slot.1 = jpeg;
            q.dropped += 1;
        } else {
            q.samples.push_back((camera_id.to_string(), jpeg));
        }
        cv.notify_one();
    }

    /// An event's picture, for everything that's on.
    pub fn event_picture(&self, camera_id: &str, event_ids: Vec<String>, jpeg: Bytes) {
        if !self.any_ready() {
            return;
        }
        let (q, cv) = &*self.queue;
        let mut q = q.lock().expect("poisoned");
        if q.events.len() >= QUEUE_CAP {
            q.events.pop_front();
            q.dropped += 1;
        }
        q.events.push_back(EventJob {
            event_ids,
            camera_id: camera_id.to_string(),
            jpeg,
        });
        cv.notify_one();
    }

    pub fn status(&self) -> AiStatus {
        let on = self.on.lock().expect("poisoned").clone();
        let downloads = self.downloads.lock().expect("poisoned");
        let tasks = Task::ALL
            .into_iter()
            .map(|task| {
                let spec = self.spec(task);
                let state = match spec {
                    None => ModelState::Absent,
                    Some(_) if downloads.running.contains_key(&task) => ModelState::Downloading,
                    Some(s) if self.models.installed(s) => ModelState::Ready,
                    Some(_) if downloads.failed.contains_key(&task) => ModelState::Failed,
                    Some(_) => ModelState::Absent,
                };
                AiTaskStatus {
                    task: api_task(task),
                    on: on.contains(&task),
                    allowed: spec.is_some(),
                    model: spec.map(|s| AiModel {
                        id: s.id.into(),
                        title: s.title.into(),
                        licence: s.licence.into(),
                        size: s.size(),
                    }),
                    state,
                    downloaded: spec.map_or(0, |s| self.models.bytes_on_disk(s)),
                    error: (state == ModelState::Failed)
                        .then(|| downloads.failed.get(&task).cloned())
                        .flatten(),
                }
            })
            .collect();
        let q = self.queue.0.lock().expect("poisoned");
        AiStatus {
            tier: api_tier(self.tier),
            tier_reason: self.tier_reason.into(),
            machine: AiMachine {
                cores: u32::try_from(self.machine.cores).unwrap_or(u32::MAX),
                memory_mib: self.machine.memory_mib,
                arch: self.machine.arch.clone(),
                os: self.machine.os.clone(),
            },
            tasks,
            queue: AiQueue {
                waiting: u32::try_from(q.waiting()).unwrap_or(u32::MAX),
                dropped: q.dropped,
                analysed: q.analysed,
                last_ms: q.last_ms,
            },
        }
    }

    /// The owner's switches: a task turned on downloads its model, one
    /// turned off loses it.
    pub fn apply(self: &Arc<Self>, patch: &AiPatch) -> Result<AiStatus, ApiError> {
        for t in AiTask::ALL {
            if patch.get(t) == Some(true) && self.spec(task_of(t)).is_none() {
                return Err(ApiError::conflict("unsupported", "this hub can't run that"));
            }
        }
        let saved = {
            let mut on = self.on.lock().expect("poisoned");
            for t in AiTask::ALL {
                match patch.get(t) {
                    Some(true) => {
                        on.insert(task_of(t));
                    }
                    Some(false) => {
                        on.remove(&task_of(t));
                    }
                    None => {}
                }
            }
            AiPatch {
                detection: Some(on.contains(&Task::Detection)),
                search: Some(on.contains(&Task::Search)),
                captions: Some(on.contains(&Task::Captions)),
            }
        };
        self.store
            .set_meta(SETTINGS_KEY, &serde_json::to_string(&saved).unwrap_or_default())
            .map_err(ApiError::internal)?;
        for t in AiTask::ALL {
            let task = task_of(t);
            let Some(spec) = self.spec(task) else { continue };
            match patch.get(t) {
                Some(true) => {
                    if !self.models.installed(spec) {
                        self.download(task, spec);
                    }
                }
                Some(false) => {
                    if let Some(h) = self.downloads.lock().expect("poisoned").running.remove(&task) {
                        h.abort();
                    }
                    self.downloads.lock().expect("poisoned").failed.remove(&task);
                    if task == Task::Search {
                        *self.text.lock().expect("poisoned") = None;
                    }
                    if let Err(e) = self.models.remove(spec) {
                        warn!("removing model {}: {e}", spec.id);
                    }
                }
                None => {}
            }
        }
        info!(?saved, "local AI switched");
        Ok(self.status())
    }

    fn download(self: &Arc<Self>, task: Task, spec: &'static Spec) {
        let mut d = self.downloads.lock().expect("poisoned");
        if d.running.contains_key(&task) {
            return;
        }
        d.failed.remove(&task);
        let me = Arc::clone(self);
        let handle = tokio::spawn(async move {
            let result = me.fetch(spec).await;
            let mut d = me.downloads.lock().expect("poisoned");
            d.running.remove(&task);
            match result {
                Ok(()) => info!(model = spec.id, "model downloaded"),
                Err(e) => {
                    warn!(model = spec.id, "model download failed: {e}");
                    d.failed.insert(task, e);
                }
            }
        });
        d.running.insert(task, handle.abort_handle());
    }

    async fn fetch(&self, spec: &'static Spec) -> Result<(), String> {
        for f in spec.files {
            if std::fs::metadata(self.models.path(spec, f.name)).is_ok_and(|m| m.len() == f.size) {
                continue;
            }
            let url = match &self.mirror {
                Some(m) => format!("{m}/{}/{}", spec.id, f.name),
                None => f.url.to_string(),
            };
            let mut resp = self
                .http
                .get(&url)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(|e| format!("{}: {}", f.name, e.without_url()))?;
            let mut inc = self.models.incoming(spec, f).map_err(|e| e.to_string())?;
            while let Some(chunk) = resp.chunk().await.map_err(|e| format!("{}: {}", f.name, e.without_url()))? {
                inc.write(&chunk).map_err(|e| e.to_string())?;
            }
            inc.finish().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// A slot to run one search in, waiting at most [`SEARCH_WAIT`]; `None`
    /// while the hub is busy with others. Held until the search ends.
    pub async fn search_slot(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        tokio::time::timeout(SEARCH_WAIT, Arc::clone(&self.search_slots).acquire_owned())
            .await
            .ok()?
            .ok()
    }

    /// Events matching `words`: by their pictures with the search model,
    /// else by their labels and captions. `only`: the cameras the device
    /// may look back at (None: all).
    pub fn search(
        &self,
        words: &str,
        only: Option<&[String]>,
        camera_id: Option<&str>,
        limit: u32,
    ) -> Result<(SearchBy, Vec<(camstead_store::EventRecord, f32)>), ApiError> {
        let words = words.trim();
        if words.is_empty() || words.len() > 200 {
            return Err(ApiError::bad_request("q: 1–200 characters"));
        }
        if let Some(spec) = self.ready(Task::Search) {
            let query = self.embed_text(spec, words)?;
            let rows = self.store.event_embeddings(only, camera_id, spec.id, self.search_window)?;
            let mut hits: Vec<(camstead_store::EventRecord, f32)> = rows
                .into_iter()
                .filter_map(|r| clip::from_bytes(&r.embedding).map(|e| (r.event, clip::similarity(&e, &query))))
                .filter(|(_, s)| *s >= SEARCH_FLOOR)
                .collect();
            hits.sort_by(|a, b| b.1.total_cmp(&a.1));
            hits.truncate(limit as usize);
            return Ok((SearchBy::Pictures, hits));
        }
        let terms: Vec<String> = words
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 1 && !STOP_WORDS.contains(w))
            .map(str::to_string)
            .collect();
        let rows = self.store.events_by_words(only, camera_id, &terms, limit)?;
        Ok((SearchBy::Words, rows.into_iter().map(|e| (e, 1.0)).collect()))
    }

    fn embed_text(&self, spec: &'static Spec, words: &str) -> Result<clip::Embedding, ApiError> {
        let mut text = self.text.lock().expect("poisoned");
        if text.as_ref().is_none_or(|(id, _)| id != spec.id) {
            let m = |f: &str| self.models.path(spec, f);
            let loaded = clip::TextEmbedder::load(&m("text.onnx"), &m("vocab.json"), &m("merges.txt"))
                .map_err(|e| ApiError::conflict("unavailable", e.to_string()))?;
            *text = Some((spec.id.to_string(), loaded));
        }
        let (_, embedder) = text.as_ref().expect("loaded");
        embedder.embed(words).map_err(ApiError::internal)
    }
}

/// Words a search leaves out when it matches labels and captions.
const STOP_WORDS: &[&str] = &["a", "an", "the", "of", "in", "on", "at", "with", "and", "to", "by", "is", "my"];

/// A search's results for the API, with what the AI found in each.
pub fn search_page(store: &Store, by: SearchBy, hits: Vec<(camstead_store::EventRecord, f32)>) -> EventSearch {
    let ids: Vec<String> = hits.iter().map(|(e, _)| e.id.clone()).collect();
    let mut ai = store.event_ai(&ids).unwrap_or_default();
    EventSearch {
        by,
        results: hits
            .into_iter()
            .map(|(rec, score)| {
                let mut event = crate::cameras::to_api_event(&rec);
                event.ai = ai.remove(&rec.id);
                SearchHit { event, score }
            })
            .collect(),
    }
}

// ---------------------------------------------------------------- one camera

/// A kind the AI saw on a camera, until when it holds, and what it saw.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub until: Instant,
    pub labels: Vec<String>,
    pub boxes: Vec<Position>,
}

/// Kinds only the AI saw, with its labels and boxes.
pub type ByHub = BTreeMap<Detection, (Vec<String>, Vec<Position>)>;

/// The hub's AI on one camera: the camera's own detections and what the AI
/// saw lately.
#[derive(Debug, Default)]
pub struct AiCam {
    /// What the camera says is active.
    pub driver: BTreeSet<Detection>,
    pub seen: BTreeMap<Detection, Seen>,
    /// A sampler runs for this camera.
    pub sampling: bool,
    /// The owner turned the hub's AI off for this camera
    /// (`/v1/cameras/{id}/ai`): no samples, its pictures aren't looked at.
    pub off: bool,
}

impl AiCam {
    /// A camera's, off when the owner turned the AI off for it.
    pub fn off_if(off: bool) -> Self {
        Self { off, ..Self::default() }
    }

    /// What detection found now, without the camera's scenery. `own`: the
    /// kinds the camera reports itself; only it raises those, the AI just
    /// labels their events (a fixed thing beside a door can look like a
    /// person to the model all day). For the
    /// rest the model must be surer than for a label
    /// ([`scenery::RAISE`]). Ignored while the camera says nothing is
    /// happening.
    pub fn see(&mut self, positions: &[Position], labels: &BTreeMap<Detection, Vec<String>>, own: &[Detection], now: Instant) {
        // Only while the camera says something is happening: a late answer
        // about an old picture never starts events by itself.
        if self.driver.is_empty() {
            return;
        }
        for (kind, words) in labels.iter().filter(|(k, _)| !own.contains(k)) {
            let boxes: Vec<Position> = positions
                .iter()
                .filter(|p| p.kind == *kind && p.score.is_none_or(|s| s >= scenery::RAISE))
                .copied()
                .collect();
            if boxes.is_empty() {
                continue;
            }
            self.seen.insert(
                *kind,
                Seen {
                    until: now + HOLD,
                    labels: words.clone(),
                    boxes,
                },
            );
        }
    }

    /// The kinds active now (the camera's and the AI's), and of them the
    /// ones only the AI saw, with its labels and boxes.
    /// `counts`: whether a box counts (the hub's motion zones).
    pub fn merged(&mut self, now: Instant, counts: impl Fn(&Position) -> bool) -> (BTreeSet<Detection>, ByHub) {
        self.seen.retain(|_, s| s.until > now);
        let mut active = self.driver.clone();
        let mut by_hub = BTreeMap::new();
        for (kind, s) in &self.seen {
            if !s.boxes.iter().any(&counts) {
                continue;
            }
            if active.insert(*kind) {
                by_hub.insert(*kind, (s.labels.clone(), s.boxes.clone()));
            }
        }
        (active, by_hub)
    }

    /// Privacy mode: nothing is active.
    pub fn clear(&mut self) {
        self.driver.clear();
        self.seen.clear();
    }

    /// The camera or the AI says something is happening.
    pub fn busy(&self) -> bool {
        !self.driver.is_empty() || !self.seen.is_empty()
    }
}

// ---------------------------------------------------------------- worker

#[derive(Default)]
struct Loaded {
    detector: Option<(&'static str, Detector)>,
    image: Option<(&'static str, clip::ImageEmbedder)>,
    captioner: Option<(&'static str, Captioner)>,
}

fn next(queue: &(Mutex<Queue>, Condvar)) -> Option<Job> {
    let (q, cv) = queue;
    let mut q = q.lock().expect("poisoned");
    loop {
        if q.stop {
            return None;
        }
        let job = if let Some((c, j)) = q.samples.pop_front() {
            Some(Job::Sample(c, j))
        } else if let Some(e) = q.events.pop_front() {
            Some(Job::Event(e))
        } else {
            q.captions.pop_front().map(Job::Caption)
        };
        if let Some(job) = job {
            q.busy = true;
            return Some(job);
        }
        q = cv.wait(q).expect("poisoned");
    }
}

fn work(ai: &std::sync::Weak<Ai>, queue: &(Mutex<Queue>, Condvar)) {
    let mut loaded = Loaded::default();
    while let Some(job) = next(queue) {
        let Some(ai) = ai.upgrade() else { break };
        let started = Instant::now();
        if let Err(e) = ai.run(&mut loaded, job) {
            warn!("local AI: {e}");
        }
        let mut q = queue.0.lock().expect("poisoned");
        q.busy = false;
        q.analysed += 1;
        q.last_ms = Some(u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX));
    }
}

impl Ai {
    fn detector<'a>(&self, loaded: &'a mut Loaded) -> Result<Option<&'a Detector>, camstead_ai::AiError> {
        let Some(spec) = self.ready(Task::Detection) else {
            loaded.detector = None;
            return Ok(None);
        };
        if loaded.detector.as_ref().is_none_or(|(id, _)| *id != spec.id) {
            loaded.detector = Some((spec.id, Detector::load(&self.models.path(spec, "model.onnx"), spec.side)?));
        }
        Ok(loaded.detector.as_ref().map(|(_, d)| d))
    }

    /// What was found on a camera's picture now without its scenery
    /// ([`camstead_core::scenery`]): a parked car or a bin taken for a
    /// person raises nothing and names nothing.
    fn without_scenery(&self, camera_id: &str, found: Vec<Found>) -> Vec<Found> {
        let (found, boxes): (Vec<Found>, Vec<Position>) = found.into_iter().filter_map(|f| position(&f).map(|p| (f, p))).unzip();
        let mut scenery = self.scenery.lock().expect("poisoned");
        let counts = scenery
            .entry(camera_id.to_string())
            .or_default()
            .look(&boxes, self.started.elapsed());
        found.into_iter().zip(counts).filter_map(|(f, c)| c.then_some(f)).collect()
    }

    fn run(&self, loaded: &mut Loaded, job: Job) -> Result<(), camstead_ai::AiError> {
        match job {
            Job::Sample(camera_id, jpeg) => {
                let Some(d) = self.detector(loaded)? else { return Ok(()) };
                let found = self.without_scenery(&camera_id, d.detect(&Rgb::from_jpeg(&jpeg)?)?);
                let (positions, labels) = positions(&found);
                let _ = self.outcomes.send(Outcome::Seen {
                    camera_id,
                    positions,
                    labels,
                });
            }
            Job::Event(job) => {
                let pic = Rgb::from_jpeg(&job.jpeg)?;
                let mut updated = false;
                if let Some(d) = self.detector(loaded)? {
                    let found = self.without_scenery(&job.camera_id, d.detect(&pic)?);
                    let (positions, labels) = positions(&found);
                    let words = all_labels(&found);
                    for id in &job.event_ids {
                        if let Err(e) = self.store.set_event_found(id, &words, &positions) {
                            warn!("storing what the AI found: {e}");
                        }
                    }
                    updated = true;
                    let _ = self.outcomes.send(Outcome::Seen {
                        camera_id: job.camera_id.clone(),
                        positions,
                        labels,
                    });
                }
                if let Some(spec) = self.ready(Task::Search) {
                    if loaded.image.as_ref().is_none_or(|(id, _)| *id != spec.id) {
                        loaded.image = Some((spec.id, clip::ImageEmbedder::load(&self.models.path(spec, "vision.onnx"))?));
                    }
                    let e = loaded.image.as_ref().expect("loaded").1.embed(&pic)?;
                    let bytes = clip::to_bytes(&e);
                    for id in &job.event_ids {
                        if let Err(e) = self.store.set_event_embedding(id, spec.id, &bytes) {
                            warn!("storing a search embedding: {e}");
                        }
                    }
                } else {
                    loaded.image = None;
                }
                if self.ready(Task::Captions).is_some() {
                    let (q, cv) = &*self.queue;
                    let mut q = q.lock().expect("poisoned");
                    if q.captions.len() >= QUEUE_CAP {
                        q.captions.pop_front();
                        q.dropped += 1;
                    }
                    q.captions.push_back(job.clone());
                    cv.notify_one();
                } else {
                    loaded.captioner = None;
                }
                if updated {
                    let _ = self.outcomes.send(Outcome::Updated { event_ids: job.event_ids });
                }
            }
            Job::Caption(job) => {
                let Some(spec) = self.ready(Task::Captions) else {
                    loaded.captioner = None;
                    return Ok(());
                };
                if loaded.captioner.as_ref().is_none_or(|(id, _)| *id != spec.id) {
                    let m = |f: &str| self.models.path(spec, f);
                    loaded.captioner = Some((spec.id, Captioner::load(&m("encoder.onnx"), &m("decoder.onnx"), &m("vocab.json"))?));
                }
                let text = loaded.captioner.as_ref().expect("loaded").1.caption(&Rgb::from_jpeg(&job.jpeg)?)?;
                if text.is_empty() {
                    return Ok(());
                }
                for id in &job.event_ids {
                    if let Err(e) = self.store.set_event_caption(id, &text) {
                        warn!("storing a caption: {e}");
                    }
                }
                let _ = self.outcomes.send(Outcome::Updated { event_ids: job.event_ids });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(kind: Kind, label: &'static str, score: f32) -> Found {
        Found {
            kind,
            label,
            score,
            left: 0.1,
            top: 0.2,
            right: 0.4,
            bottom: 0.9,
        }
    }

    #[test]
    fn found_things_become_boxes_and_labels_by_kind() {
        let (boxes, labels) = positions(&[
            found(Kind::Pet, "dog", 0.6),
            found(Kind::Person, "person", 0.9),
            found(Kind::Pet, "dog", 0.5),
            found(Kind::Vehicle, "truck", 0.7),
        ]);
        assert_eq!(boxes.len(), 4);
        assert_eq!((boxes[0].kind, boxes[0].score), (Detection::Person, Some(90)));
        assert_eq!((boxes[0].x, boxes[0].y, boxes[0].width, boxes[0].height), (1000, 2000, 3000, 7000));
        assert_eq!(labels[&Detection::Pet], vec!["dog"]);
        assert_eq!(labels[&Detection::Vehicle], vec!["truck"]);
        assert_eq!(
            all_labels(&[found(Kind::Pet, "dog", 0.6), found(Kind::Person, "person", 0.9)]),
            vec!["person", "dog"]
        );
    }

    fn ai(dir: &std::path::Path) -> Arc<Ai> {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let machine = Machine {
            cores: 8,
            memory_mib: 16_384,
            arch: "x86_64".into(),
            os: "linux".into(),
            phone: false,
        };
        Ai::start_on(store, dir.to_path_buf(), machine, None).0
    }

    #[tokio::test]
    async fn tasks_start_off_and_a_phone_cant_search() {
        let dir = std::env::temp_dir().join(format!("camstead-hub-ai-{}", std::process::id()));
        let a = ai(&dir);
        let s = a.status();
        assert_eq!(s.tier, AiTier::Desktop);
        assert!(s.tasks.iter().all(|t| !t.on && t.allowed && t.state == ModelState::Absent));
        // Nothing ready: pictures are not even queued.
        a.event_picture("c1", vec!["e1".into()], Bytes::from_static(b"jpeg"));
        a.sample("c1", Bytes::from_static(b"jpeg"));
        assert_eq!(a.status().queue.waiting, 0);
        a.stop();

        let store = Arc::new(Store::open_in_memory().unwrap());
        let phone = Machine {
            cores: 8,
            memory_mib: 8_192,
            arch: "aarch64".into(),
            os: "android".into(),
            phone: true,
        };
        let (p, _rx) = Ai::start_on(store, dir.clone(), phone, None);
        let st = p.status();
        assert_eq!(st.tier, AiTier::Phone);
        assert!(st.tasks.iter().any(|t| t.task == AiTask::Detection && t.allowed));
        assert!(st.tasks.iter().any(|t| t.task == AiTask::Search && !t.allowed && t.model.is_none()));
        assert!(
            p.apply(&AiPatch {
                search: Some(true),
                ..Default::default()
            })
            .is_err()
        );
        p.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Scenery goes before boxes, labels and raised kinds are made of what
    /// was found, for each camera apart.
    #[tokio::test]
    async fn scenery_is_taken_out_per_camera() {
        let dir = std::env::temp_dir().join(format!("camstead-hub-ai-s-{}", std::process::id()));
        let mut a = Arc::into_inner(ai(&dir)).unwrap_or_else(|| panic!("the worker holds it weakly"));
        let car = || found(Kind::Vehicle, "car", 0.9);
        assert_eq!(a.without_scenery("c1", vec![car()]).len(), 1, "it may be arriving");
        a.started -= scenery::PARKED_AFTER;
        assert!(a.without_scenery("c1", vec![car()]).is_empty(), "parked");
        assert_eq!(a.without_scenery("c2", vec![car()]).len(), 1, "another camera");
        let left = a.without_scenery("c1", vec![car(), found(Kind::Person, "person", 0.8)]);
        assert_eq!(all_labels(&left), vec!["person"]);
    }

    /// Backpressure: a camera's newer sample replaces the one not looked at
    /// yet; event pictures beyond the queue's room push out the oldest.
    #[tokio::test]
    async fn a_busy_ai_drops_old_pictures_instead_of_falling_behind() {
        let dir = std::env::temp_dir().join(format!("camstead-hub-ai-q-{}", std::process::id()));
        let a = ai(&dir);
        // A model "on disk" (its size is what `installed` checks), and the
        // worker stopped so nothing is taken off the queue.
        let spec = catalog::for_task(Task::Detection, Tier::Desktop).unwrap();
        std::fs::create_dir_all(a.models.dir(spec)).unwrap();
        std::fs::File::create(a.models.path(spec, "model.onnx"))
            .unwrap()
            .set_len(spec.files[0].size)
            .unwrap();
        a.apply(&AiPatch {
            detection: Some(true),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(a.status().tasks[0].state, ModelState::Ready);
        a.stop();
        std::thread::sleep(Duration::from_millis(50));
        a.sample("c1", Bytes::from_static(b"1"));
        a.sample("c2", Bytes::from_static(b"1"));
        a.sample("c1", Bytes::from_static(b"2"));
        for n in 0..QUEUE_CAP + 6 {
            a.event_picture("c1", vec![format!("e{n}")], Bytes::from_static(b"jpeg"));
        }
        let q = a.status().queue;
        assert_eq!((q.waiting as usize, q.dropped), (2 + QUEUE_CAP, 7));
        {
            let q = a.queue.0.lock().unwrap();
            assert_eq!(q.samples[0], ("c1".to_string(), Bytes::from_static(b"2")));
            assert_eq!(q.events[0].event_ids, vec!["e6".to_string()]);
        }
        // Turned off: the model goes.
        a.apply(&AiPatch {
            detection: Some(false),
            ..Default::default()
        })
        .unwrap();
        assert!(!a.models.dir(spec).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod cam_tests {
    use super::*;

    fn at(kind: Detection, l: f64) -> Position {
        Position::from_fractions(kind, l, 0.2, l + 0.2, 0.8).unwrap()
    }

    /// What the AI saw joins the camera's kinds, holds for [`HOLD`], and is
    /// marked as the hub's when the camera didn't say it.
    #[test]
    fn seen_kinds_join_the_camera_s_and_hold_a_while() {
        let t0 = Instant::now();
        let mut cam = AiCam {
            driver: BTreeSet::from([Detection::Motion, Detection::Person]),
            ..AiCam::default()
        };
        let labels = BTreeMap::from([
            (Detection::Person, vec!["person".to_string()]),
            (Detection::Pet, vec!["dog".to_string()]),
        ]);
        cam.see(
            &[at(Detection::Person, 0.1), at(Detection::Pet, 0.5)],
            &labels,
            &[Detection::Motion],
            t0,
        );
        let (active, by_hub) = cam.merged(t0, |_| true);
        assert_eq!(active, BTreeSet::from([Detection::Motion, Detection::Person, Detection::Pet]));
        assert_eq!(
            by_hub.keys().copied().collect::<Vec<_>>(),
            vec![Detection::Pet],
            "the camera said person"
        );
        assert_eq!(by_hub[&Detection::Pet].0, vec!["dog"]);
        assert_eq!(by_hub[&Detection::Pet].1, vec![at(Detection::Pet, 0.5)]);
        cam.driver.clear();
        assert!(
            cam.merged(t0 + HOLD - Duration::from_millis(1), |_| true)
                .0
                .contains(&Detection::Pet)
        );
        assert!(cam.busy());
        assert!(cam.merged(t0 + HOLD, |_| true).0.is_empty());
        assert!(!cam.busy());
    }

    /// A doorbell that reports people itself (ADR 0113, 2026-12-13): a
    /// "person" the hub sees while a car passes raises nothing.
    #[test]
    fn a_kind_the_camera_reports_is_raised_only_by_the_camera() {
        let t0 = Instant::now();
        let mut cam = AiCam {
            driver: BTreeSet::from([Detection::Vehicle]),
            ..AiCam::default()
        };
        let own = [Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Visitor];
        let labels = BTreeMap::from([
            (Detection::Person, vec!["person".to_string()]),
            (Detection::Pet, vec!["dog".to_string()]),
        ]);
        cam.see(&[at(Detection::Person, 0.1), at(Detection::Pet, 0.5)], &labels, &own, t0);
        let (active, by_hub) = cam.merged(t0, |_| true);
        assert_eq!(active, BTreeSet::from([Detection::Vehicle, Detection::Pet]));
        assert_eq!(
            by_hub.keys().copied().collect::<Vec<_>>(),
            [Detection::Pet],
            "it doesn't report pets"
        );
        // Outside the hub's motion zone: it doesn't count.
        assert_eq!(cam.merged(t0, |p| p.x < 5000).0, BTreeSet::from([Detection::Vehicle]));
        cam.clear();
        assert!(cam.merged(t0, |_| true).0.is_empty());
    }

    #[test]
    fn raising_a_kind_needs_a_better_score_than_a_label() {
        let t0 = Instant::now();
        let mut cam = AiCam {
            driver: BTreeSet::from([Detection::Motion]),
            ..AiCam::default()
        };
        let labels = BTreeMap::from([(Detection::Person, vec!["person".to_string()])]);
        let scored = |score: u8| Position {
            score: Some(score),
            ..at(Detection::Person, 0.1)
        };
        cam.see(&[scored(scenery::RAISE - 1)], &labels, &[Detection::Motion], t0);
        assert!(cam.merged(t0, |_| true).1.is_empty());
        cam.see(
            &[scored(scenery::RAISE - 1), scored(scenery::RAISE)],
            &labels,
            &[Detection::Motion],
            t0,
        );
        assert_eq!(cam.merged(t0, |_| true).1[&Detection::Person].1, [scored(scenery::RAISE)]);
    }
}

impl Drop for Ai {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Feeds the worker's outcomes to the cameras (kinds seen) and the app
/// (events updated).
pub fn spawn_outcomes(cameras: std::sync::Weak<crate::cameras::CameraManager>, mut rx: mpsc::UnboundedReceiver<Outcome>) {
    tokio::spawn(async move {
        while let Some(outcome) = rx.recv().await {
            let Some(cameras) = cameras.upgrade() else { return };
            match outcome {
                Outcome::Seen {
                    camera_id,
                    positions,
                    labels,
                } => cameras.ai_seen(&camera_id, &positions, &labels),
                Outcome::Updated { event_ids } => {
                    for id in &event_ids {
                        cameras.send_event_update(id);
                    }
                }
            }
        }
    });
}
