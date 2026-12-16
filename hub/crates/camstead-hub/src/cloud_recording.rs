//! Cloud recording on the hub (ADR 0029, `contracts/recording.md`,
//! `contracts/hub-api.md` → Cloud recording).
//!
//! - **Asking:** every `checkAgainAt` (15 min with a plan, 6 h without),
//!   at once on `refresh` or a new helper, the hub sends its cameras and
//!   what it measured (`POST <helper>/v1/recording/hub`, signed like push)
//!   and gets each camera's plan and short-lived credentials limited to
//!   those cameras' prefixes. A helper without cloud recording answers
//!   `404`: nothing is recorded for the cloud.
//! - **Writing:** one task per (camera, stream) of an active plan writes
//!   60-second segments (24/7, or while a schedule is on) or event clips
//!   (from the stream's pre-roll to 5 s after the last detection, 2 min at
//!   most) into `cloud-spool/` on the hub's disk: never waiting on the
//!   network, like History's clips.
//! - **Uploading:** every few seconds the spool is sealed (`crate::seal`,
//!   a key only the hub holds) and put under the stream's prefix with the
//!   upload credentials. Segments of a stream no longer in the plan, or of
//!   a plan that ended, are dropped. The spool keeps at most 1 GiB and a
//!   day; the oldest go first.
//! - **Playing:** the hub lists and fetches its cameras' cloud clips with
//!   the read credentials (also after the plan ended, until `deleteAt`),
//!   opens the seal and serves the MP4 with `Range`.
//! - **Measuring:** each stream's bit rate as received (sampled every
//!   minute), events a day from the clips of the last week, the share of
//!   time in Away: the plan builder's price comes from these.
//!
//! The hub's own recording (History clips, the storage target) is
//! untouched: when a plan ends, uploads stop and the hub records only to
//! its own storage, as it always did.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use camstead_core::api::{CloudStatus, ModeAutomation, ModeKind, StreamId};
use camstead_core::clock::Clock;
use camstead_core::driver::SelfUpload;
use camstead_core::recording::{
    CameraUsage, ClipPlace, CloudCameraState, CloudClip, CloudClipKind, CloudRecording as Status, CloudRecordingCamera,
    DEFAULT_AWAY_PERMILLE, DEFAULT_EVENT_SECONDS_PER_DAY, DEFAULT_EVENTS_PER_DAY, DEFAULT_MAIN_BPS, DEFAULT_SUB_BPS, FtpsLogin,
    FtpsLoginRequest, HubCameraState, HubCameraUsage, HubRecording, HubRecordingRequest, ObjectName, RETENTION_DAYS, RecordWhat,
    RecordingCredentials, RecordingStorage, StreamPlan, UploadStatus, UsageField, local_date, records_now,
};
use camstead_media::{MediaEngine, Source, SourceKey, VideoFrame};
use camstead_store::Store;
use chrono::{DateTime, Utc};
use futures::StreamExt;
use object_store::aws::AmazonS3Builder;
use object_store::path::Path as Key;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, broadcast, watch};
use tracing::{debug, info, warn};

use crate::cameras::CameraManager;
use crate::cloud::Cloud;
use crate::identity::Identity;
use crate::segment::{Segment, cut_here};

const META_PLAN: &str = "cloud_recording_plan";
const META_USAGE: &str = "cloud_recording_usage";
const META_UPLOADS: &str = "cloud_recording_uploads";
const META_SELF: &str = "cloud_recording_self_upload";
/// Phone only: the cameras' own uploads are checked this often.
const SELF_AGAIN: Duration = Duration::from_secs(15 * 60);
/// Files the camera uploads are cut at this size (MB): about 20 minutes of
/// the sub stream; the ingest holds each file in memory.
const SELF_MAX_MB_SUB: u32 = 20;
const SELF_MAX_MB_MAIN: u32 = 50;
const SPOOL: &str = "cloud-spool";
/// The spool's limits: the oldest segments go first past them.
pub const SPOOL_MAX_BYTES: u64 = 1 << 30;
pub const SPOOL_MAX_AGE: chrono::Duration = chrono::Duration::hours(24);
/// After a failed request, ask again this much later (doubling to 15 min).
const RETRY_FIRST: chrono::Duration = chrono::Duration::seconds(60);
const RETRY_MAX: chrono::Duration = chrono::Duration::minutes(15);
/// A helper without cloud recording isn't asked again for this long.
const NO_RECORDING_FOR: chrono::Duration = chrono::Duration::hours(6);
const UPLOAD_TICK: Duration = Duration::from_secs(5);
const METER_TICK: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Event clips: kept this long after the last detection ends, and never
/// longer than this.
const POSTROLL: Duration = Duration::from_secs(5);
const MAX_EVENT: Duration = Duration::from_secs(120);
const PREROLL: Duration = Duration::from_secs(3);
/// A stream acquired for recording is let go this long after nothing wants it.
const RELEASE_AFTER: Duration = Duration::from_secs(10);

/// What a segment is, next to its video in the spool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spooled {
    camera_id: String,
    stream: StreamId,
    prefix: String,
    kind: CloudClipKind,
    start_ms: i64,
    duration_ms: u64,
    /// The hub's local day of the start.
    date: String,
    id: String,
}

impl Spooled {
    fn name(&self) -> ObjectName {
        ObjectName {
            start_ms: self.start_ms,
            duration_ms: self.duration_ms,
            kind: self.kind,
            id: self.id.clone(),
            sealed: true,
        }
    }

    fn key(&self) -> String {
        format!("{}{}/{}", self.prefix, self.date, self.name())
    }
}

/// The plan as last answered, kept across restarts (no credentials).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedPlan {
    cameras: Vec<camstead_core::recording::HubRecordingCamera>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Uploaded {
    uploaded: u64,
    uploaded_bytes: u64,
    #[serde(default, with = "camstead_core::time::option")]
    last_upload_at: Option<DateTime<Utc>>,
}

/// Phone only: what a camera was set to upload (ADR 0034).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SelfSet {
    stream: camstead_core::recording::HubStream,
    #[serde(with = "camstead_core::time")]
    set_at: DateTime<Utc>,
    /// Why it isn't uploading (`None`: it is).
    error: Option<String>,
    /// The hub wrote the camera's FTP settings: they're Camstead's until
    /// the plan ends, and cleared then. False when it left them alone (the
    /// owner's own upload was on).
    #[serde(default = "taken")]
    taken: bool,
}

/// Entries from before `taken` were all written.
fn taken() -> bool {
    true
}

/// Why a camera's own upload wasn't set, and whether its FTP settings were
/// written before it stopped.
struct SelfError {
    message: String,
    written: bool,
}

/// The camera's FTP is the owner's own (on, with a server): cloud recording
/// waits until they turn it off, never replaces it silently.
pub const OWN_FTP: &str = "the camera uploads to its owner's FTP server: turn that off to record to the cloud";

/// A stream's measured bit rate (bits per second, averaged).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Measured {
    #[serde(default)]
    main_bps: Option<f64>,
    #[serde(default)]
    sub_bps: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedUsage {
    #[serde(default)]
    cameras: BTreeMap<String, Measured>,
    /// Seconds seen in each mode (halved past two weeks: recent counts most).
    #[serde(default)]
    home_secs: u64,
    #[serde(default)]
    away_secs: u64,
}

#[derive(Default)]
struct St {
    /// The helper the answer came from.
    helper: Option<String>,
    answer: Option<HubRecording>,
    available: bool,
    checked_at: Option<DateTime<Utc>>,
    next_check: Option<DateTime<Utc>>,
    retry: Option<chrono::Duration>,
    last_error: Option<String>,
    upload_error: Option<String>,
    uploader: Option<(RecordingCredentials, Arc<dyn ObjectStore>)>,
    reader: Option<(RecordingCredentials, Arc<dyn ObjectStore>)>,
}

/// One running writer.
struct Writer {
    plan: StreamPlan,
    prefix: String,
    stop: watch::Sender<bool>,
    recording: Arc<std::sync::atomic::AtomicBool>,
}

/// Per camera: an event is on, or ended at this instant.
#[derive(Default, Clone, Copy)]
struct EventState {
    on: bool,
    cleared: Option<Instant>,
}

impl EventState {
    fn wants(&self, now: Instant) -> bool {
        self.on || self.cleared.is_some_and(|c| now.duration_since(c) < POSTROLL)
    }
}

/// Bit-rate sampling of one source.
#[derive(Default)]
struct Sample0 {
    bytes: u64,
    frames: u64,
    at: Option<Instant>,
}

pub struct CloudRecording {
    store: Arc<Store>,
    cameras: Arc<CameraManager>,
    engine: Arc<MediaEngine>,
    cloud: Arc<Cloud>,
    identity: Arc<Identity>,
    clock: Arc<dyn Clock>,
    spool: PathBuf,
    key: [u8; 32],
    http: reqwest::Client,
    st: Mutex<St>,
    writers: Mutex<HashMap<(String, StreamId), Writer>>,
    events: Arc<Mutex<HashMap<String, EventState>>>,
    samples: Mutex<HashMap<(String, StreamId), Sample0>>,
    poke: Notify,
    /// One request to the helper at a time.
    asking: tokio::sync::Mutex<()>,
    /// One upload pass at a time.
    uploading: tokio::sync::Mutex<()>,
    /// Phone only: the plans `apply` hands over, for the cameras to upload
    /// themselves instead of writers (ADR 0034).
    self_wanted: Mutex<Vec<camstead_core::recording::HubRecordingCamera>>,
    self_poke: Notify,
    /// Phone only: the owner's clip keys (keyId → seed) for clips sealed with
    /// their key (ADR 0035); in memory, from the app.
    clip_keys: Mutex<HashMap<String, [u8; 32]>>,
}

/// The hub's recording key (`seal`), made once and kept in `hub.db`.
fn load_or_create_key(store: &Store) -> anyhow::Result<[u8; 32]> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    if let Some(raw) = store.meta(crate::seal::META_KEY)?
        && let Ok(bytes) = b64.decode(raw.trim())
        && let Ok(key) = <[u8; 32]>::try_from(bytes.as_slice())
    {
        return Ok(key);
    }
    let key = crate::seal::new_key().map_err(|e| anyhow::anyhow!("{e}"))?;
    store.set_meta(crate::seal::META_KEY, &b64.encode(key))?;
    Ok(key)
}

fn s3(storage: &RecordingStorage, creds: &RecordingCredentials) -> anyhow::Result<Arc<dyn ObjectStore>> {
    let mut b = AmazonS3Builder::new()
        .with_client_options(crate::http::s3_client_options())
        .with_region(&storage.region)
        .with_bucket_name(&storage.bucket)
        .with_access_key_id(&creds.access_key_id)
        .with_secret_access_key(&creds.secret_access_key)
        .with_virtual_hosted_style_request(false)
        .with_endpoint(&storage.endpoint)
        .with_allow_http(storage.endpoint.starts_with("http://"));
    if let Some(token) = &creds.session_token {
        b = b.with_token(token);
    }
    let store: Arc<dyn ObjectStore> = Arc::new(b.build()?);
    // A cloud that shares its bucket keeps its keys under a folder.
    let root = storage.root.trim_matches('/');
    if root.is_empty() {
        Ok(store)
    } else {
        Ok(Arc::new(object_store::prefix::PrefixStore::new(store, root)))
    }
}

/// One line, never a credential.
fn short(e: &dyn std::fmt::Display) -> String {
    let s = e.to_string();
    s.lines().next().unwrap_or_default().chars().take(200).collect()
}

impl CloudRecording {
    pub fn new(
        store: Arc<Store>,
        cameras: Arc<CameraManager>,
        engine: Arc<MediaEngine>,
        cloud: Arc<Cloud>,
        identity: Arc<Identity>,
        clock: Arc<dyn Clock>,
        data_dir: &FsPath,
    ) -> anyhow::Result<Arc<Self>> {
        let spool = data_dir.join(SPOOL);
        std::fs::create_dir_all(&spool)?;
        let key = load_or_create_key(&store)?;
        Ok(Arc::new(Self {
            store,
            cameras,
            engine,
            cloud,
            identity,
            clock,
            spool,
            key,
            http: crate::http::client_builder().timeout(REQUEST_TIMEOUT).build()?,
            st: Mutex::default(),
            writers: Mutex::default(),
            events: Arc::default(),
            samples: Mutex::default(),
            poke: Notify::new(),
            asking: tokio::sync::Mutex::new(()),
            uploading: tokio::sync::Mutex::new(()),
            self_wanted: Mutex::default(),
            self_poke: Notify::new(),
            clip_keys: Mutex::default(),
        }))
    }

    /// Starts asking, writing, uploading and measuring.
    pub fn spawn(self: &Arc<Self>, activity: broadcast::Receiver<(String, bool)>) {
        // Whatever was being recorded before a restart goes on at once.
        self.apply(&self.saved_plan().cameras);
        let me = Arc::clone(self);
        tokio::spawn(async move { me.follow_events(activity).await });
        let me = Arc::clone(self);
        tokio::spawn(async move { me.ask_loop().await });
        if self.cloud.this_phone() {
            let me = Arc::clone(self);
            tokio::spawn(async move { me.self_upload_loop().await });
        }
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(UPLOAD_TICK);
            loop {
                tick.tick().await;
                me.upload_once().await;
            }
        });
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(METER_TICK);
            loop {
                tick.tick().await;
                me.measure();
            }
        });
    }

    /// Ask the cloud now (`POST /v1/cloud-recording/refresh`).
    pub async fn refresh(&self) {
        self.ask().await;
        self.upload_once().await;
    }

    async fn follow_events(&self, mut rx: broadcast::Receiver<(String, bool)>) {
        loop {
            match rx.recv().await {
                Ok((camera, on)) => {
                    let mut events = self.events.lock().expect("poisoned");
                    let e = events.entry(camera).or_default();
                    e.on = on;
                    if !on {
                        e.cleared = Some(Instant::now());
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    }

    async fn ask_loop(self: Arc<Self>) {
        let mut helper = self.cloud.subscribe();
        let mut status = self.cloud.subscribe_status();
        loop {
            let due = {
                let st = self.st.lock().expect("poisoned");
                let now = self.clock.now();
                // The cloud asked last (for this phone: its account's, though
                // away access is off); a new one is asked at once.
                let asks = helper.borrow().clone().or_else(|| self.cloud.account_url());
                match st.next_check {
                    Some(t) if st.helper == asks => (t - now).to_std().unwrap_or_default(),
                    _ => Duration::ZERO,
                }
            };
            tokio::select! {
                () = tokio::time::sleep(due) => {}
                () = self.poke.notified() => {}
                r = helper.changed() => if r.is_err() { return },
                r = status.changed() => {
                    if r.is_err() {
                        return;
                    }
                    // The helper knows the hub's key once the rendezvous
                    // took its hello: an ask refused just before (a 401
                    // right after linking or turning Away on) works now,
                    // not after the backoff.
                    let online = *status.borrow_and_update() == CloudStatus::Online;
                    // An ask in flight (a refresh from the app) lands first.
                    drop(self.asking.lock().await);
                    if !online || self.st.lock().expect("poisoned").retry.is_none() {
                        continue;
                    }
                }
            }
            self.ask().await;
        }
    }

    /// Ask the helper soon, without waiting for the answer (the hub was
    /// just linked to an account).
    pub fn poke(&self) {
        self.poke.notify_one();
    }

    fn cameras_usage(&self) -> Vec<HubCameraUsage> {
        self.cameras
            .list()
            .into_iter()
            .map(|c| HubCameraUsage {
                usage: self.usage(&c.id),
                camera_id: c.id,
                name: c.name,
            })
            .collect()
    }

    /// One request to the helper; the answer (or its absence) applied.
    async fn ask(&self) {
        let _turn = self.asking.lock().await;
        // This phone isn't reached from away, but its account is there.
        let helper = self.cloud.account_url();
        let now = self.clock.now();
        let Some(url) = helper.clone() else {
            // Home only: nothing can reach the cloud.
            self.answered(None, None, false, Some("the hub is home only".into()), now + NO_RECORDING_FOR);
            return;
        };
        let body = match serde_json::to_vec(&HubRecordingRequest {
            cameras: self.cameras_usage(),
        }) {
            Ok(b) => b,
            Err(e) => {
                warn!("cloud recording request: {e}");
                return;
            }
        };
        let ts = now.timestamp().to_string();
        let sig = self.identity.sign(crate::push::signing_input(&ts, &body).as_bytes());
        let sent = self
            .http
            .post(format!("{}/v1/recording/hub", url.trim_end_matches('/')))
            .header("content-type", "application/json")
            .header("X-Camstead-Hub", &self.identity.hub_id)
            .header("X-Camstead-Timestamp", &ts)
            .header("X-Camstead-Signature", sig)
            .body(body)
            .send()
            .await;
        let now = self.clock.now();
        match sent {
            Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND => {
                info!(helper = %url, "this helper has no cloud recording; the hub records on its own storage");
                self.answered(
                    helper,
                    None,
                    false,
                    Some("this helper has no cloud recording".into()),
                    now + NO_RECORDING_FOR,
                );
            }
            Ok(resp) if resp.status().is_success() => match resp.json::<HubRecording>().await {
                Ok(answer) => {
                    let next = answer.check_again_at.max(now + chrono::Duration::seconds(30));
                    self.answered(helper, Some(answer), true, None, next);
                }
                Err(e) => self.failed(helper, format!("cloud recording answer: {}", short(&e))),
            },
            Ok(resp) => self.failed(helper, format!("the helper answered {}", resp.status())),
            Err(e) => self.failed(helper, format!("cloud recording: {}", short(&e))),
        }
    }

    fn failed(&self, helper: Option<String>, why: String) {
        warn!("{why}");
        let now = self.clock.now();
        let mut st = self.st.lock().expect("poisoned");
        let retry = st.retry.map(|r| (r * 2).min(RETRY_MAX)).unwrap_or(RETRY_FIRST);
        st.retry = Some(retry);
        st.helper = helper;
        st.next_check = Some(now + retry);
        st.last_error = Some(why);
        // The last answer stays: writers go on spooling, and its
        // credentials work until they expire.
    }

    fn answered(&self, helper: Option<String>, answer: Option<HubRecording>, available: bool, error: Option<String>, next: DateTime<Utc>) {
        let cameras = answer.as_ref().map(|a| a.cameras.clone()).unwrap_or_default();
        {
            let mut st = self.st.lock().expect("poisoned");
            st.helper = helper;
            st.available = available;
            st.checked_at = Some(self.clock.now());
            st.next_check = Some(next);
            st.retry = None;
            st.last_error = error;
            st.uploader = None;
            st.reader = None;
            st.answer = answer;
        }
        let saved = SavedPlan { cameras: cameras.clone() };
        if let Ok(json) = serde_json::to_string(&saved) {
            let _ = self.store.set_meta(META_PLAN, &json);
        }
        self.apply(&cameras);
        debug!(cameras = cameras.len(), "cloud recording plan applied");
    }

    fn saved_plan(&self) -> SavedPlan {
        self.store
            .meta(META_PLAN)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    /// Writers for exactly the active streams of `cameras`; in Phone only, the
    /// cameras upload themselves instead ([`Self::sync_self_uploads`]).
    fn apply(&self, cameras: &[camstead_core::recording::HubRecordingCamera]) {
        if self.cloud.this_phone() {
            *self.self_wanted.lock().expect("poisoned") = cameras.to_vec();
            self.self_poke.notify_one();
            for (_, w) in self.writers.lock().expect("poisoned").drain() {
                let _ = w.stop.send(true);
            }
            return;
        }
        let mut wanted: HashMap<(String, StreamId), (StreamPlan, String)> = HashMap::new();
        for c in cameras.iter().filter(|c| c.state == HubCameraState::Active) {
            let single = self.engine.is_single_stream(&c.camera_id);
            for (i, s) in c.streams.iter().enumerate() {
                if single && i > 0 {
                    warn!(camera = %c.camera_id, "this camera serves one stream at a time: recording only the first");
                    continue;
                }
                wanted.insert((c.camera_id.clone(), s.plan.stream), (s.plan.clone(), s.prefix.clone()));
            }
        }
        let mut writers = self.writers.lock().expect("poisoned");
        writers.retain(|k, w| {
            let keep = wanted.get(k).is_some_and(|(plan, prefix)| *plan == w.plan && *prefix == w.prefix);
            if !keep {
                let _ = w.stop.send(true);
            }
            keep
        });
        for (k, (plan, prefix)) in wanted {
            if writers.contains_key(&k) {
                continue;
            }
            let (stop, stopped) = watch::channel(false);
            let recording = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let ctx = WriterCtx {
                camera_id: k.0.clone(),
                stream: k.1,
                plan: plan.clone(),
                prefix: prefix.clone(),
                engine: Arc::clone(&self.engine),
                cameras: Arc::clone(&self.cameras),
                store: Arc::clone(&self.store),
                clock: Arc::clone(&self.clock),
                events: Arc::clone(&self.events),
                spool: self.spool.clone(),
                recording: Arc::clone(&recording),
            };
            info!(camera = %k.0, stream = k.1.as_str(), record = ?plan.record, "cloud recording: writing");
            tokio::spawn(write_stream(ctx, stopped));
            writers.insert(
                k,
                Writer {
                    plan,
                    prefix,
                    stop,
                    recording,
                },
            );
        }
    }

    /// Phone only: the owner's clip keys from the app (`PUT
    /// /v1/cloud-recording/keys`), replacing the last ones. Each seed must
    /// be the key its id names.
    pub fn set_clip_keys(&self, keys: &[(String, String)]) -> Result<usize, String> {
        let mut parsed = HashMap::new();
        for (id, seed) in keys {
            let seed = camstead_clipseal::decode_key(seed).map_err(|_| "a seed isn't a key".to_string())?;
            let public = camstead_clipseal::public_key(&seed).map_err(|_| "a seed isn't a key".to_string())?;
            if camstead_clipseal::key_id_text(&public) != *id {
                return Err("a key's id doesn't match its seed".into());
            }
            parsed.insert(id.clone(), seed);
        }
        let n = parsed.len();
        *self.clip_keys.lock().expect("poisoned") = parsed;
        Ok(n)
    }
    // ---- Phone only: cameras that upload themselves (ADR 0034) ------------

    async fn self_upload_loop(self: Arc<Self>) {
        loop {
            self.sync_self_uploads().await;
            tokio::select! {
                _ = self.self_poke.notified() => {}
                _ = tokio::time::sleep(SELF_AGAIN) => {}
            }
        }
    }

    fn saved_self(&self) -> BTreeMap<String, SelfSet> {
        self.store
            .meta(META_SELF)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    /// Each camera with an active plan uploads its first stream itself, with
    /// a login from the cloud; a camera whose plan ended stops. Cameras out
    /// of reach are tried again on the next pass.
    pub async fn sync_self_uploads(&self) {
        let wanted = self.self_wanted.lock().expect("poisoned").clone();
        let active: BTreeMap<String, camstead_core::recording::HubStream> = wanted
            .iter()
            .filter(|c| c.state == HubCameraState::Active)
            .filter_map(|c| c.streams.first().map(|s| (c.camera_id.clone(), s.clone())))
            .collect();
        let mut saved = self.saved_self();
        let gone: Vec<String> = saved.keys().filter(|id| !active.contains_key(*id)).cloned().collect();
        for id in gone {
            // Settings the hub never wrote stay the owner's.
            if saved.get(&id).is_some_and(|s| !s.taken) {
                saved.remove(&id);
                continue;
            }
            match self.cameras.clear_self_upload(&id).await {
                Ok(()) => {
                    info!(camera = %id, "cloud recording: the camera stopped uploading");
                    saved.remove(&id);
                }
                // A camera removed from the hub has nothing left to clear.
                Err(e) if e.status == axum::http::StatusCode::NOT_FOUND => {
                    saved.remove(&id);
                }
                Err(e) => warn!(camera = %id, "cloud recording: the camera's upload not cleared: {}", e.message),
            }
        }
        for (id, stream) in active {
            if saved.get(&id).is_some_and(|s| s.error.is_none() && s.stream == stream) {
                continue;
            }
            // The camera has one FTP destination: the owner's own upload is
            // never replaced without them turning it off (the app asks).
            let ours = saved.get(&id).is_some_and(|s| s.taken);
            if !ours && self.owners_ftp_on(&id).await {
                info!(camera = %id, "cloud recording: waits; the camera uploads to its owner's own FTP server");
                saved.insert(
                    id,
                    SelfSet {
                        stream,
                        set_at: self.clock.now(),
                        error: Some(OWN_FTP.into()),
                        taken: false,
                    },
                );
                continue;
            }
            let outcome = self.set_self_upload(&id, &stream).await;
            match &outcome {
                Ok(()) => info!(camera = %id, stream = stream.plan.stream.as_str(), "cloud recording: the camera uploads itself"),
                Err(e) => warn!(camera = %id, "cloud recording: the camera's upload not set: {}", e.message),
            }
            let written = ours || outcome.as_ref().err().is_none_or(|e| e.written);
            saved.insert(
                id,
                SelfSet {
                    stream,
                    set_at: self.clock.now(),
                    error: outcome.err().map(|e| e.message),
                    taken: written,
                },
            );
        }
        if let Ok(json) = serde_json::to_string(&saved) {
            let _ = self.store.set_meta(META_SELF, &json);
        }
    }

    /// A fresh login from the cloud, set on the camera, then the camera's
    /// own test upload.
    async fn set_self_upload(&self, camera_id: &str, stream: &camstead_core::recording::HubStream) -> Result<(), SelfError> {
        let before = |message: String| SelfError { message, written: false };
        let after = |message: String| SelfError { message, written: true };
        let plan = &stream.plan;
        if plan.record == RecordWhat::Schedule {
            // The camera's week is in its own clock, whose zone isn't known.
            return Err(before("schedules need a hub".into()));
        }
        let login: FtpsLogin = self
            .post_signed(
                "/v1/recording/ftps",
                &FtpsLoginRequest {
                    camera_id: camera_id.into(),
                },
            )
            .await
            .map_err(before)?;
        let upload = SelfUpload {
            host: login.host,
            port: login.port,
            user: login.user,
            password: login.password,
            stream: plan.stream,
            continuous: vec![plan.record == RecordWhat::Continuous; 168],
            events: plan.record == RecordWhat::Events,
            max_mb: if plan.stream == StreamId::Main {
                SELF_MAX_MB_MAIN
            } else {
                SELF_MAX_MB_SUB
            },
        };
        // A write that timed out may have landed: count it as written.
        self.cameras
            .set_self_upload(camera_id, &upload)
            .await
            .map_err(|e| after(e.message))?;
        match self.cameras.test_self_upload(camera_id, &upload).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(after("the camera couldn't reach the cloud's upload server".into())),
            Err(e) => Err(after(e.message)),
        }
    }

    /// The camera's FTP upload is on, to a server of the owner's. A camera
    /// whose FTP can't be read (another driver, or out of reach: setting it
    /// would fail too) isn't.
    async fn owners_ftp_on(&self, camera_id: &str) -> bool {
        match self.cameras.camera_ftp(camera_id).await {
            Ok(ftp) => ftp.in_use(),
            Err(_) => false,
        }
    }

    /// Phone only: Camstead's cloud recording has the camera's FTP settings
    /// (`GET /v1/cameras/{id}/ftp` says so, and they can't be changed there).
    pub fn uses_camera_ftp(&self, camera_id: &str) -> bool {
        self.saved_self().get(camera_id).is_some_and(|s| s.taken)
    }

    /// The owner changed a camera's own FTP: a plan waiting for it is set
    /// now rather than at the next pass.
    pub fn poke_self_uploads(&self) {
        if self.cloud.this_phone() {
            self.self_poke.notify_one();
        }
    }

    /// A request to the account's cloud, signed by the hub (as push).
    async fn post_signed<T: serde::de::DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T, String> {
        let url = self.cloud.account_url().ok_or("the hub isn't linked to a cloud")?;
        let body = serde_json::to_vec(body).map_err(|e| e.to_string())?;
        let ts = self.clock.now().timestamp().to_string();
        let sig = self.identity.sign(crate::push::signing_input(&ts, &body).as_bytes());
        let resp = self
            .http
            .post(format!("{}{path}", url.trim_end_matches('/')))
            .header("content-type", "application/json")
            .header("X-Camstead-Hub", &self.identity.hub_id)
            .header("X-Camstead-Timestamp", &ts)
            .header("X-Camstead-Signature", sig)
            .body(body)
            .send()
            .await
            .map_err(|e| format!("the cloud: {}", short(&e)))?;
        if !resp.status().is_success() {
            return Err(format!("the cloud answered {}", resp.status()));
        }
        resp.json().await.map_err(|e| format!("the cloud's answer: {}", short(&e)))
    }
    // ---- the spool and uploads -------------------------------------------

    fn spooled(&self) -> Vec<(PathBuf, Spooled, u64)> {
        let Ok(dir) = std::fs::read_dir(&self.spool) else {
            return vec![];
        };
        let mut items: Vec<(PathBuf, Spooled, u64)> = dir
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| {
                let meta: Spooled = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
                let video = e.path().with_extension("mp4");
                let size = std::fs::metadata(&video).ok()?.len();
                Some((video, meta, size))
            })
            .collect();
        items.sort_by_key(|(_, m, _)| m.start_ms);
        items
    }

    fn drop_spooled(video: &FsPath) {
        let _ = std::fs::remove_file(video);
        let _ = std::fs::remove_file(video.with_extension("json"));
    }

    /// Credentials that still work for a while, with their store.
    fn uploader(&self) -> Option<Arc<dyn ObjectStore>> {
        let now = self.clock.now();
        let mut st = self.st.lock().expect("poisoned");
        if let Some((c, s)) = &st.uploader
            && c.expires_at > now + chrono::Duration::seconds(30)
        {
            return Some(Arc::clone(s));
        }
        let answer = st.answer.as_ref()?;
        let (storage, creds) = (answer.storage.clone()?, answer.upload.clone()?);
        if creds.expires_at <= now + chrono::Duration::seconds(30) {
            return None;
        }
        let s = s3(&storage, &creds).ok()?;
        st.uploader = Some((creds, Arc::clone(&s)));
        Some(s)
    }

    fn reader(&self) -> Option<Arc<dyn ObjectStore>> {
        let now = self.clock.now();
        let mut st = self.st.lock().expect("poisoned");
        if let Some((c, s)) = &st.reader
            && c.expires_at > now
        {
            return Some(Arc::clone(s));
        }
        let answer = st.answer.as_ref()?;
        let (storage, creds) = (answer.storage.clone()?, answer.read.clone()?);
        if creds.expires_at <= now {
            return None;
        }
        let s = s3(&storage, &creds).ok()?;
        st.reader = Some((creds, Arc::clone(&s)));
        Some(s)
    }

    /// The prefixes the plan writes now (from the last answer, or the saved
    /// plan before the first one).
    fn writing_prefixes(&self) -> Option<Vec<String>> {
        let st = self.st.lock().expect("poisoned");
        let cameras = match &st.answer {
            Some(a) => a.cameras.clone(),
            None if st.checked_at.is_none() => return None,
            None => vec![],
        };
        Some(
            cameras
                .iter()
                .filter(|c| c.state == HubCameraState::Active)
                .flat_map(|c| c.streams.iter().map(|s| s.prefix.clone()))
                .collect(),
        )
    }

    /// One pass: drop what can't go any more, upload the rest, oldest first.
    pub async fn upload_once(&self) {
        let _pass = self.uploading.lock().await;
        let now = self.clock.now();
        let mut items = self.spooled();
        // Segments of a stream no longer recorded can't be uploaded (the
        // credentials don't cover them): dropped. Before the first answer
        // after a start, nothing is judged.
        if let Some(prefixes) = self.writing_prefixes() {
            items.retain(|(video, m, _)| {
                let keep = prefixes.contains(&m.prefix);
                if !keep {
                    debug!(camera = %m.camera_id, "cloud recording: dropping a segment the plan no longer covers");
                    Self::drop_spooled(video);
                }
                keep
            });
        }
        // At most a day and 1 GiB, the oldest first out.
        let cutoff = (now - SPOOL_MAX_AGE).timestamp_millis();
        let mut total: u64 = items.iter().map(|(_, _, n)| n).sum();
        items.retain(|(video, m, size)| {
            if m.start_ms < cutoff || total > SPOOL_MAX_BYTES {
                warn!(camera = %m.camera_id, "cloud recording: the spool is full or old; dropping the oldest segment");
                total = total.saturating_sub(*size);
                Self::drop_spooled(video);
                false
            } else {
                true
            }
        });
        if items.is_empty() {
            return;
        }
        let Some(target) = self.uploader() else { return };
        let mut uploads = self.saved_uploads();
        for (video, m, _) in items {
            let Ok(plain) = tokio::fs::read(&video).await else {
                Self::drop_spooled(&video);
                continue;
            };
            let key = m.key();
            let sealed = match crate::seal::seal(&self.key, &key, &plain) {
                Ok(s) => s,
                Err(e) => {
                    warn!("sealing a segment: {e}");
                    continue;
                }
            };
            let size = sealed.len() as u64;
            match target.put(&Key::from(key.as_str()), PutPayload::from(sealed)).await {
                Ok(_) => {
                    Self::drop_spooled(&video);
                    let u = uploads.entry(m.camera_id.clone()).or_default();
                    u.uploaded += 1;
                    u.uploaded_bytes += size;
                    u.last_upload_at = Some(self.clock.now());
                    self.st.lock().expect("poisoned").upload_error = None;
                }
                Err(e) => {
                    let why = short(&e);
                    warn!(camera = %m.camera_id, "uploading a segment: {why}");
                    self.st.lock().expect("poisoned").upload_error = Some(why);
                    break;
                }
            }
        }
        if let Ok(json) = serde_json::to_string(&uploads) {
            let _ = self.store.set_meta(META_UPLOADS, &json);
        }
    }

    fn saved_uploads(&self) -> BTreeMap<String, Uploaded> {
        self.store
            .meta(META_UPLOADS)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    // ---- measuring --------------------------------------------------------

    fn saved_usage(&self) -> SavedUsage {
        self.store
            .meta(META_USAGE)
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    /// The camera's encoder changed (a resolution, frame rate or bit rate,
    /// 2026-10-17): what was measured of it no longer holds. Its bit rates
    /// are measured again from the next sample on (until then [`Self::usage`]
    /// takes the encoder's new bit rate), and no sample spans the change.
    pub fn encoder_changed(&self, camera_id: &str) {
        let mut saved = self.saved_usage();
        if let Some(m) = saved.cameras.get_mut(camera_id) {
            m.main_bps = None;
            m.sub_bps = None;
            if let Ok(json) = serde_json::to_string(&saved) {
                let _ = self.store.set_meta(META_USAGE, &json);
            }
        }
        self.samples.lock().expect("poisoned").retain(|(id, _), _| id != camera_id);
        info!(camera = %camera_id, "cloud recording: the camera's encoder changed; measuring its bit rate again");
    }

    /// Samples every stream's bit rate and the mode (every minute).
    fn measure(&self) {
        let mut saved = self.saved_usage();
        let now = Instant::now();
        for cam in self.cameras.list() {
            for stream in [StreamId::Main, StreamId::Sub] {
                let Some(source) = self.engine.source(&SourceKey::new(&cam.id, stream)) else {
                    continue;
                };
                let (bytes, frames) = (source.video_bytes(), source.frames_total());
                let streaming = source.is_running() && matches!(*source.state().borrow(), camstead_media::SourceState::Streaming);
                let mut samples = self.samples.lock().expect("poisoned");
                let s = samples.entry((cam.id.clone(), stream)).or_default();
                if let Some(at) = s.at
                    && streaming
                    && frames > s.frames
                    && bytes >= s.bytes
                {
                    let secs = now.duration_since(at).as_secs_f64();
                    if secs >= 10.0 {
                        let bps = (bytes - s.bytes) as f64 * 8.0 / secs;
                        let m = saved.cameras.entry(cam.id.clone()).or_default();
                        let slot = match stream {
                            StreamId::Main => &mut m.main_bps,
                            StreamId::Sub => &mut m.sub_bps,
                        };
                        *slot = Some(match *slot {
                            Some(old) => old * 0.8 + bps * 0.2,
                            None => bps,
                        });
                    }
                }
                *s = Sample0 {
                    bytes,
                    frames,
                    at: streaming.then_some(now),
                };
            }
        }
        let mode = current_mode(&self.store);
        match mode {
            ModeKind::Away => saved.away_secs += METER_TICK.as_secs(),
            ModeKind::Home => saved.home_secs += METER_TICK.as_secs(),
        }
        if saved.home_secs + saved.away_secs > 14 * 86_400 {
            saved.home_secs /= 2;
            saved.away_secs /= 2;
        }
        let ids: Vec<String> = self.cameras.list().into_iter().map(|c| c.id).collect();
        saved.cameras.retain(|id, _| ids.contains(id));
        if let Ok(json) = serde_json::to_string(&saved) {
            let _ = self.store.set_meta(META_USAGE, &json);
        }
    }

    /// What the hub measured of a camera, with defaults where it couldn't.
    pub fn usage(&self, camera_id: &str) -> CameraUsage {
        let saved = self.saved_usage();
        let m = saved.cameras.get(camera_id).cloned().unwrap_or_default();
        let info = self.cameras.get(camera_id).ok();
        let encoder = |stream: StreamId| {
            info.as_ref()
                .and_then(|c| c.streams.iter().find(|s| s.id == stream))
                .map(|s| u64::from(s.bitrate_kbps) * 1000)
                .filter(|b| *b > 0)
        };
        let mut estimated = Vec::new();
        let mut bps = |measured: Option<f64>, stream: StreamId, field: UsageField, default: u64| match measured {
            Some(b) if b > 0.0 => b.round() as u64,
            _ => {
                estimated.push(field);
                encoder(stream).unwrap_or(default)
            }
        };
        let main_bps = bps(m.main_bps, StreamId::Main, UsageField::MainBps, DEFAULT_MAIN_BPS);
        let sub_bps = bps(m.sub_bps, StreamId::Sub, UsageField::SubBps, DEFAULT_SUB_BPS);
        let now = self.clock.now();
        let (events_per_day, event_seconds_per_day) = match self.store.clip_activity(camera_id, &(now - chrono::Duration::days(7))) {
            Ok((n, ms, Some(first))) if n > 0 => {
                let days = ((now - first).num_seconds() as f64 / 86_400.0).clamp(1.0, 7.0);
                ((n as f64 / days).ceil() as u32, (ms as f64 / 1000.0 / days).ceil() as u32)
            }
            _ => {
                estimated.push(UsageField::EventsPerDay);
                estimated.push(UsageField::EventSecondsPerDay);
                (DEFAULT_EVENTS_PER_DAY, DEFAULT_EVENT_SECONDS_PER_DAY)
            }
        };
        let total = saved.home_secs + saved.away_secs;
        let away_permille = if total >= 86_400 {
            (saved.away_secs * 1000 / total) as u32
        } else {
            estimated.push(UsageField::AwayPermille);
            DEFAULT_AWAY_PERMILLE
        };
        estimated.sort();
        CameraUsage {
            main_bps,
            sub_bps,
            events_per_day,
            event_seconds_per_day,
            away_permille,
            estimated,
        }
    }

    // ---- the hub API -------------------------------------------------------

    /// `GET /v1/cloud-recording` for the cameras `sees` lets through.
    pub fn status(&self, sees: impl Fn(&str) -> bool) -> Status {
        let st = self.st.lock().expect("poisoned");
        let plan = match &st.answer {
            Some(a) => a.cameras.clone(),
            None => self.saved_plan().cameras,
        };
        let upload_error = st.upload_error.clone();
        let (available, checked_at, last_error) = (st.available, st.checked_at, st.last_error.clone());
        drop(st);
        let uploads = self.saved_uploads();
        let spooled = self.spooled();
        let selves = if self.cloud.this_phone() {
            self.saved_self()
        } else {
            BTreeMap::new()
        };
        let writers = self.writers.lock().expect("poisoned");
        let cameras = self
            .cameras
            .list()
            .into_iter()
            .filter(|c| sees(&c.id))
            .map(|c| {
                let p = plan.iter().find(|p| p.camera_id == c.id);
                let state = match p.map(|p| p.state) {
                    Some(HubCameraState::Active) => CloudCameraState::Active,
                    Some(HubCameraState::Ended) => CloudCameraState::Ended,
                    None => CloudCameraState::Off,
                };
                let up = uploads.get(&c.id).cloned().unwrap_or_default();
                let mut recording: Vec<StreamId> = writers
                    .iter()
                    .filter(|((id, _), w)| *id == c.id && w.recording.load(std::sync::atomic::Ordering::Relaxed))
                    .map(|((_, s), _)| *s)
                    .collect();
                recording.sort_by_key(|s| s.as_str());
                // Phone only: the camera uploads its stream itself.
                let own = selves.get(&c.id).filter(|_| state == CloudCameraState::Active);
                if let Some(s) = own.filter(|s| s.error.is_none()) {
                    recording = vec![s.stream.plan.stream];
                }
                CloudRecordingCamera {
                    state,
                    streams: p.map(|p| p.streams.iter().map(|s| s.plan.clone()).collect()).unwrap_or_default(),
                    recording,
                    // Phone only: the camera uploads one stream itself.
                    single_stream: self.engine.is_single_stream(&c.id) || self.cloud.this_phone(),
                    ended_at: p.and_then(|p| p.ended_at),
                    delete_at: p.and_then(|p| p.delete_at),
                    usage: self.usage(&c.id),
                    upload: UploadStatus {
                        pending: spooled.iter().filter(|(_, m, _)| m.camera_id == c.id).count() as u64,
                        uploaded: up.uploaded,
                        uploaded_bytes: up.uploaded_bytes,
                        last_upload_at: up.last_upload_at,
                        last_error: match own {
                            Some(s) => s.error.clone(),
                            None if state == CloudCameraState::Active => upload_error.clone(),
                            None => None,
                        },
                    },
                    self_upload: own.is_some_and(|s| s.error.is_none()),
                    camera_id: c.id,
                }
            })
            .collect();
        Status {
            available,
            checked_at,
            last_error,
            time_zone: time_zone(&self.store),
            cameras,
        }
    }

    /// Days of `month` (`YYYY-MM`) with cloud clips of this camera.
    pub async fn days(&self, camera_id: &str, month: &str) -> Result<Vec<u32>, CloudClipError> {
        let reader = self.reader().ok_or(CloudClipError::Unavailable)?;
        let hub = self.identity.hub_id.clone();
        let lists = futures::future::join_all(stream_prefixes(&hub, camera_id).into_iter().map(|p| {
            let reader = Arc::clone(&reader);
            async move { reader.list_with_delimiter(Some(&Key::from(p.as_str()))).await }
        }))
        .await;
        let mut days = std::collections::BTreeSet::new();
        for list in lists {
            let list = list.map_err(|e| CloudClipError::Storage(short(&e)))?;
            for p in list.common_prefixes {
                let date = p.filename().unwrap_or_default().to_string();
                if let Some(day) = date.strip_prefix(&format!("{month}-")).and_then(|d| d.parse::<u32>().ok()) {
                    days.insert(day);
                }
            }
        }
        Ok(days.into_iter().collect())
    }

    /// The cloud clips of this camera on `date` (the hub's local day),
    /// newest first.
    pub async fn clips(&self, camera_id: &str, date: &str) -> Result<Vec<CloudClip>, CloudClipError> {
        let reader = self.reader().ok_or(CloudClipError::Unavailable)?;
        let hub = self.identity.hub_id.clone();
        let mut places = Vec::new();
        for d in RETENTION_DAYS {
            for stream in [StreamId::Main, StreamId::Sub] {
                places.push((d, stream));
            }
        }
        let lists = futures::future::join_all(places.into_iter().map(|(d, stream)| {
            let reader = Arc::clone(&reader);
            let prefix = format!("{}{date}", camstead_core::recording::stream_prefix(d, &hub, camera_id, stream));
            async move {
                let found: Vec<_> = reader.list(Some(&Key::from(prefix.as_str()))).collect().await;
                (d, stream, found)
            }
        }))
        .await;
        let mut clips = Vec::new();
        for (d, stream, found) in lists {
            for item in found {
                let meta = item.map_err(|e| CloudClipError::Storage(short(&e)))?;
                let Some(name) = meta.location.filename().and_then(ObjectName::parse) else {
                    continue;
                };
                let Some(started_at) = DateTime::<Utc>::from_timestamp_millis(name.start_ms) else {
                    continue;
                };
                let place = ClipPlace {
                    retention_days: d,
                    stream,
                    date: date.to_string(),
                    name: name.clone(),
                };
                clips.push(CloudClip {
                    id: place.id(),
                    camera_id: camera_id.to_string(),
                    stream,
                    kind: name.kind,
                    started_at,
                    duration_ms: name.duration_ms,
                    size_bytes: meta.size,
                    sealed: name.sealed,
                });
            }
        }
        clips.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(a.id.cmp(&b.id)));
        Ok(clips)
    }

    /// One clip's MP4 (opened when sealed).
    pub async fn video(&self, camera_id: &str, clip_id: &str) -> Result<Bytes, CloudClipError> {
        let place = ClipPlace::parse_id(clip_id).ok_or(CloudClipError::NotFound)?;
        let reader = self.reader().ok_or(CloudClipError::Unavailable)?;
        let key = place.key(&self.identity.hub_id, camera_id);
        let got = reader.get(&Key::from(key.as_str())).await.map_err(|e| match e {
            object_store::Error::NotFound { .. } => CloudClipError::NotFound,
            e => CloudClipError::Storage(short(&e)),
        })?;
        let bytes = got.bytes().await.map_err(|e| CloudClipError::Storage(short(&e)))?;
        if !place.name.sealed {
            return Ok(bytes);
        }
        // Sealed with the owner's key by the ingest (ADR 0035), not the hub's.
        if let Some(id) = camstead_clipseal::sealed_key_id_text(&bytes) {
            let seed = self.clip_keys.lock().expect("poisoned").get(&id).copied();
            let Some(seed) = seed else {
                return Err(CloudClipError::NeedsKey(id));
            };
            return tokio::task::spawn_blocking(move || camstead_clipseal::open(&seed, &key, &bytes))
                .await
                .map_err(|_| CloudClipError::Damaged)?
                .map(Bytes::from)
                .map_err(|_| CloudClipError::Damaged);
        }
        let master = self.key;
        tokio::task::spawn_blocking(move || crate::seal::open(&master, &key, &bytes))
            .await
            .map_err(|_| CloudClipError::Damaged)?
            .map(Bytes::from)
            .map_err(|_| CloudClipError::Damaged)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CloudClipError {
    #[error("cloud clips aren't reachable now")]
    Unavailable,
    #[error("cloud clip not found")]
    NotFound,
    #[error("the cloud clip's seal doesn't check out")]
    Damaged,
    /// Sealed with an owner's key this phone doesn't have (its id).
    #[error("this clip needs your key")]
    NeedsKey(String),
    #[error("{0}")]
    Storage(String),
}

/// `r<d>/<hub>/<camera>/<stream>/` for every retention and stream.
fn stream_prefixes(hub: &str, camera: &str) -> Vec<String> {
    let mut out = Vec::new();
    for d in RETENTION_DAYS {
        for stream in [StreamId::Main, StreamId::Sub] {
            out.push(camstead_core::recording::stream_prefix(d, hub, camera, stream));
        }
    }
    out
}

pub(crate) fn current_mode(store: &Store) -> ModeKind {
    store.mode().ok().flatten().map(|m| m.mode).unwrap_or(ModeKind::Home)
}

/// The hub's time zone (Home & Away settings), UTC by default.
pub(crate) fn time_zone(store: &Store) -> String {
    store
        .meta("mode_automation")
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str::<ModeAutomation>(&j).ok())
        .map(|a| a.time_zone)
        .unwrap_or_else(|| "UTC".into())
}

// ---- writers ----------------------------------------------------------------

struct WriterCtx {
    camera_id: String,
    stream: StreamId,
    plan: StreamPlan,
    prefix: String,
    engine: Arc<MediaEngine>,
    cameras: Arc<CameraManager>,
    store: Arc<Store>,
    clock: Arc<dyn Clock>,
    events: Arc<Mutex<HashMap<String, EventState>>>,
    spool: PathBuf,
    recording: Arc<std::sync::atomic::AtomicBool>,
}

/// Where a finished segment goes.
struct SpoolTo<'a> {
    camera_id: &'a str,
    stream: StreamId,
    prefix: &'a str,
    spool: &'a FsPath,
}

impl WriterCtx {
    fn to(&self) -> SpoolTo<'_> {
        SpoolTo {
            camera_id: &self.camera_id,
            stream: self.stream,
            prefix: &self.prefix,
            spool: &self.spool,
        }
    }

    fn wants(&self) -> bool {
        let event = self
            .events
            .lock()
            .expect("poisoned")
            .get(&self.camera_id)
            .is_some_and(|e| e.wants(Instant::now()));
        records_now(
            &self.plan,
            &time_zone(&self.store),
            current_mode(&self.store),
            event,
            self.clock.now(),
        )
    }

    fn size(&self) -> (u16, u16) {
        self.cameras
            .get(&self.camera_id)
            .ok()
            .and_then(|c| c.streams.into_iter().find(|s| s.id == self.stream))
            .map(|s| (s.width.min(u32::from(u16::MAX)) as u16, s.height.min(u32::from(u16::MAX)) as u16))
            .unwrap_or((0, 0))
    }
}

/// A new segment in the spool (`<id>.part` until it's finished).
fn open_spooled(spool: &FsPath, started_at: DateTime<Utc>, restamp: bool) -> Option<Segment> {
    let id = camstead_core::ids::new_id();
    Segment::create(spool.join(format!("{id}.part")), id, started_at, restamp)
}

/// Writes the rest and moves it into the spool with its sidecar; a segment
/// with no video is thrown away.
fn finish(seg: Segment, ctx: &SpoolTo<'_>, kind: CloudClipKind, tz: &str) {
    let Some(done) = seg.close() else { return };
    let meta = Spooled {
        camera_id: ctx.camera_id.to_string(),
        stream: ctx.stream,
        prefix: ctx.prefix.to_string(),
        kind,
        start_ms: done.started_at.timestamp_millis(),
        duration_ms: done.duration_ms,
        date: local_date(tz, done.started_at),
        id: done.id.clone(),
    };
    let video = ctx.spool.join(format!("{}.mp4", done.id));
    let Ok(json) = serde_json::to_vec(&meta) else { return };
    if std::fs::rename(&done.path, &video).is_err() || std::fs::write(video.with_extension("json"), json).is_err() {
        let _ = std::fs::remove_file(&done.path);
        let _ = std::fs::remove_file(&video);
        return;
    }
    debug!(camera = %ctx.camera_id, stream = ctx.stream.as_str(), ms = meta.duration_ms, "cloud segment spooled");
}

/// Keeps frames from the latest keyframe at least `PREROLL` old.
fn push_preroll(buf: &mut VecDeque<Arc<VideoFrame>>, frame: &Arc<VideoFrame>) {
    if buf.is_empty() && !frame.keyframe {
        return;
    }
    buf.push_back(Arc::clone(frame));
    if let Some(cut) = frame.received.checked_sub(PREROLL) {
        while let Some(second) = buf.iter().skip(1).position(|f| f.keyframe).map(|p| p + 1) {
            if buf[second].received <= cut {
                buf.drain(..second);
            } else {
                break;
            }
        }
    }
    while buf.len() > 600 {
        buf.pop_front();
        while buf.front().is_some_and(|f| !f.keyframe) {
            buf.pop_front();
        }
    }
}

/// One (camera, stream) of an active plan, until `stop`.
async fn write_stream(ctx: WriterCtx, mut stop: watch::Receiver<bool>) {
    let kind = match ctx.plan.record {
        RecordWhat::Events => CloudClipKind::Event,
        _ => CloudClipKind::Continuous,
    };
    let key = SourceKey::new(&ctx.camera_id, ctx.stream);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut source: Option<Source> = None;
    let mut frames: Option<broadcast::Receiver<Arc<VideoFrame>>> = None;
    let mut acquired = false;
    let mut unwanted_since: Option<Instant> = None;
    let mut preroll: VecDeque<Arc<VideoFrame>> = VecDeque::new();
    let mut seg: Option<Segment> = None;
    let mut size = ctx.size();
    let mut wanted = false;
    // A camera that serves one stream at a time keeps its warm sub stream
    // by itself and pauses it for HD; holding it here would keep both up
    // (which freezes the E1 family): a sub plan records what flows.
    let hold = !(ctx.engine.is_single_stream(&ctx.camera_id) && ctx.stream == StreamId::Sub);
    loop {
        let frame = tokio::select! {
            biased;
            r = stop.changed() => {
                if r.is_err() || *stop.borrow() { break; }
                None
            }
            _ = tick.tick() => {
                // The plan, the schedule, the mode and events: once a second.
                wanted = ctx.wants();
                None
            }
            f = next_frame(frames.as_mut()) => match f {
                Ok(f) => Some(f),
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // A gap: the segment can't go on seamlessly.
                    if let Some(s) = seg.take() {
                        finish(s, &ctx.to(), kind, &time_zone(&ctx.store));
                    }
                    None
                }
                Err(broadcast::error::RecvError::Closed) => { frames = None; None }
            },
        };
        if source.is_none() {
            source = ctx.engine.source(&key);
            if let Some(s) = &source {
                frames = Some(s.subscribe().1);
            }
        }
        let Some(src) = source.clone() else { continue };
        let want = wanted && !src.is_private();
        // Keep the stream connected while wanted (main connects on demand).
        if want && hold {
            unwanted_since = None;
            if !acquired {
                src.acquire();
                acquired = true;
            }
            src.start();
        } else if acquired && !want {
            let since = *unwanted_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= RELEASE_AFTER {
                src.release();
                acquired = false;
            }
        }
        if size == (0, 0) {
            size = ctx.size();
        }
        if let Some(f) = frame {
            if src.is_private() {
                preroll.clear();
            } else if kind == CloudClipKind::Event {
                push_preroll(&mut preroll, &f);
            }
            if want && !src.is_private() {
                let s = match seg.as_mut() {
                    Some(s) => s,
                    None => {
                        // Events start from the pre-roll; continuous at the
                        // next keyframe.
                        let fresh: Vec<Arc<VideoFrame>> = if kind == CloudClipKind::Event {
                            preroll.iter().cloned().collect()
                        } else {
                            vec![]
                        };
                        let back = fresh
                            .first()
                            .map(|first| f.received.saturating_duration_since(first.received))
                            .unwrap_or_default();
                        let started = ctx.clock.now() - chrono::Duration::from_std(back).unwrap_or_default();
                        let Some(mut s) = open_spooled(&ctx.spool, started, fresh.is_empty()) else {
                            continue;
                        };
                        for p in fresh {
                            if !Arc::ptr_eq(&p, &f) {
                                s.push(p, size);
                            }
                        }
                        seg.insert(s)
                    }
                };
                // A continuous segment ends at the first keyframe past 60 s:
                // the next one starts with that keyframe (no gap). Any
                // segment ends where the picture changes (a new resolution,
                // 2026-10-17): a file holds one.
                if (kind == CloudClipKind::Continuous && cut_here(f.keyframe, s.length_at(&f))) || s.other_picture(&f) {
                    if let Some(mut done) = seg.take() {
                        // The minute ends where this keyframe begins.
                        done.end_before(&f);
                        finish(done, &ctx.to(), kind, &time_zone(&ctx.store));
                    }
                    let Some(mut next) = open_spooled(&ctx.spool, ctx.clock.now(), true) else {
                        continue;
                    };
                    next.push(f, size);
                    seg = Some(next);
                } else {
                    s.push(f, size);
                }
            }
        }
        // Not wanted any more (an event's post-roll is over, a schedule
        // ended), too long, or privacy: the segment ends.
        let too_long = seg
            .as_ref()
            .is_some_and(|s| kind == CloudClipKind::Event && s.duration() >= MAX_EVENT);
        if (!want || too_long || src.is_private())
            && let Some(s) = seg.take()
        {
            finish(s, &ctx.to(), kind, &time_zone(&ctx.store));
            if too_long {
                // The same long event doesn't start a new clip.
                if let Some(e) = ctx.events.lock().expect("poisoned").get_mut(&ctx.camera_id) {
                    e.on = false;
                    e.cleared = None;
                }
            }
        }
        ctx.recording.store(seg.is_some(), std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(s) = seg.take() {
        finish(s, &ctx.to(), kind, &time_zone(&ctx.store));
    }
    if acquired && let Some(src) = &source {
        src.release();
    }
    ctx.recording.store(false, std::sync::atomic::Ordering::Relaxed);
    info!(camera = %ctx.camera_id, stream = ctx.stream.as_str(), "cloud recording: writer stopped");
}

async fn next_frame(rx: Option<&mut broadcast::Receiver<Arc<VideoFrame>>>) -> Result<Arc<VideoFrame>, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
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
    fn events_want_video_until_the_postroll_ends() {
        let t0 = Instant::now();
        let mut e = EventState::default();
        assert!(!e.wants(t0));
        e.on = true;
        assert!(e.wants(t0 + Duration::from_secs(30)));
        e.on = false;
        e.cleared = Some(t0 + Duration::from_secs(30));
        assert!(e.wants(t0 + Duration::from_secs(34)));
        assert!(!e.wants(t0 + Duration::from_secs(36)));
    }

    #[test]
    fn the_preroll_keeps_a_gop_three_seconds_back() {
        let t0 = Instant::now();
        let mut buf = VecDeque::new();
        for i in 0..60u64 {
            push_preroll(&mut buf, &frame(i, i % 10 == 0, t0 + Duration::from_millis(i * 100)));
        }
        assert!(buf.front().unwrap().keyframe);
        let span = buf.back().unwrap().received - buf.front().unwrap().received;
        assert!(span >= PREROLL && span < PREROLL + Duration::from_secs(1), "{span:?}");
    }

    /// A tiny H.264 access unit: SPS + PPS + IDR for keyframes.
    fn h264(seq: u64, keyframe: bool, at: Instant) -> Arc<VideoFrame> {
        let data: Vec<u8> = if keyframe {
            [
                &[0u8, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1e, 0xda, 0x02, 0x80, 0x2d, 0xd0][..],
                &[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80],
                &[0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00, 0x33],
            ]
            .concat()
        } else {
            vec![0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x03]
        };
        Arc::new(VideoFrame {
            seq,
            data: Arc::from(data.into_boxed_slice()),
            keyframe,
            ts90k: seq * 9000,
            received: at,
            discontinuity: false,
            session: 0,
            codec: camstead_media::VideoCodec::H264,
        })
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("camstead-cloud-spool-{}", camstead_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn continuous_video_is_cut_into_minutes_at_keyframes_without_gaps() {
        let dir = scratch();
        let to = SpoolTo {
            camera_id: "cam",
            stream: StreamId::Sub,
            prefix: "r7/hub/cam/sub/",
            spool: &dir,
        };
        let t0 = Instant::now();
        let start: DateTime<Utc> = "2026-10-12T18:00:00Z".parse().unwrap();
        let mut seg: Option<Segment> = None;
        // 130 s at 10 fps, a keyframe every second; the stream starts mid-GOP.
        for i in 3..1300u64 {
            let f = h264(i, i % 10 == 0, t0 + Duration::from_millis(i * 100));
            let s = seg.get_or_insert_with(|| open_spooled(&dir, start, true).unwrap());
            if cut_here(f.keyframe, s.length_at(&f)) {
                let mut done = seg.take().unwrap();
                let at = done.started_at + chrono::Duration::from_std(done.length_at(&f)).unwrap();
                done.end_before(&f);
                finish(done, &to, CloudClipKind::Continuous, "UTC");
                let mut next = open_spooled(&dir, at, false).unwrap();
                next.push(f, (896, 512));
                seg = Some(next);
            } else {
                s.push(f, (896, 512));
            }
        }
        finish(seg.take().unwrap(), &to, CloudClipKind::Continuous, "UTC");
        let mut metas: Vec<Spooled> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .map(|e| serde_json::from_slice(&std::fs::read(e.path()).unwrap()).unwrap())
            .collect();
        metas.sort_by_key(|m| m.start_ms);
        let durations: Vec<u64> = metas.iter().map(|m| m.duration_ms).collect();
        assert_eq!(durations[..2], [60_000, 60_000], "{durations:?}");
        assert!((9_000..=10_000).contains(&durations[2]), "{durations:?}");
        // The first starts at its keyframe, about a second after it was
        // opened (the frames say t0 + 1 s); then each starts where the last
        // ended.
        let waited = metas[0].start_ms - start.timestamp_millis();
        assert!((900..=1000).contains(&waited), "{waited}");
        assert_eq!(metas[1].start_ms, metas[0].start_ms + 60_000);
        assert_eq!(metas[2].start_ms, metas[1].start_ms + 60_000);
        for m in &metas {
            let video = std::fs::read(dir.join(format!("{}.mp4", m.id))).unwrap();
            assert_eq!(camstead_media::mp4::duration_ticks(&video) / 90, m.duration_ms);
            assert_eq!(m.date, "2026-10-12");
            assert!(m.key().starts_with("r7/hub/cam/sub/2026-10-12/"));
        }
        assert!(
            !dir.read_dir()
                .unwrap()
                .flatten()
                .any(|e| e.path().extension().is_some_and(|x| x == "part"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_segment_without_video_is_dropped() {
        let dir = scratch();
        let to = SpoolTo {
            camera_id: "cam",
            stream: StreamId::Main,
            prefix: "r7/hub/cam/main/",
            spool: &dir,
        };
        let mut s = open_spooled(&dir, Utc::now(), true).unwrap();
        // Only frames before any keyframe.
        s.push(h264(1, false, Instant::now()), (1920, 1080));
        finish(s, &to, CloudClipKind::Event, "UTC");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn spooled_keys_follow_the_layout() {
        let m = Spooled {
            camera_id: "cam".into(),
            stream: StreamId::Sub,
            prefix: "r7/hub/cam/sub/".into(),
            kind: CloudClipKind::Continuous,
            start_ms: 1_791_828_000_000,
            duration_ms: 60_000,
            date: "2026-10-12".into(),
            id: "0192a8f0-0000-7000-8000-00000000d101".into(),
        };
        assert_eq!(
            m.key(),
            "r7/hub/cam/sub/2026-10-12/1791828000000_60000_c_0192a8f0-0000-7000-8000-00000000d101.mp4.sealed"
        );
        let place = ClipPlace::parse_id(&format!("r7~sub~2026-10-12~{}", m.name())).unwrap();
        assert_eq!(place.key("hub", "cam"), m.key());
    }
}
