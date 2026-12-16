//! One stream from one camera, shared by every viewer and the recorder.
//! Reconnects on its own; keeps the last GOP.
//!
//! Most streams are RTSP (retina, our own depacketizers). A link whose
//! scheme a driver's [`FrameSource`] serves (`tapo://`, ADR 0059), or a
//! camera whose driver hands its own (ADR 0060), goes through that source
//! instead: it hands over access units and sound, which take the same path
//! from there (parameter sets, keyframes, the GOP cache, Opus for live
//! view, the camera's own frames for clips), with the same retries and the
//! same hold after a refused login.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use camstead_core::api::StreamId;
use camstead_core::driver::StreamSource;
use camstead_core::frames::{FrameCodec, FrameError, FrameSource, MediaUnit, SoundCodec, SoundFormat};
use futures::StreamExt;
use retina::client::{
    Credentials, PacketItem, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport,
};
use retina::codec::{ParametersRef, VideoParametersCodec};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::audio::{AacFrame, AudioConfig, AudioFrame, AudioIngest};
use crate::frame::{VideoCodec, VideoFrame};
use crate::gop::GopCache;
use crate::h264::{AvcConfig, Depacketizer};

const DESCRIBE_TIMEOUT: Duration = Duration::from_secs(10);
/// A frame source's open: a login, and for some a maker's keys fetched and
/// a camera woken first (ADR 0059, 0060).
const FRAME_OPEN_TIMEOUT: Duration = Duration::from_secs(20);
/// No frame for this long means the stream stalled (camera wedged or Wi-Fi gone).
const STALL_TIMEOUT: Duration = Duration::from_secs(8);
/// Audio arriving without video: the connection is alive and the camera
/// paused its video (the E1 Pro does for 7–10 s under load, then catches
/// up by itself). Reconnecting sooner throws that away and costs it a new
/// session.
const VIDEO_STALL_TIMEOUT: Duration = Duration::from_secs(15);
/// How often a source logs the rate its camera sends at (debug).
const RATE_EVERY: Duration = Duration::from_secs(5);
/// A cached GOP whose newest frame is older than this is stale (the camera
/// stalled): new viewers wait for the next keyframe.
const GOP_MAX_AGE: Duration = Duration::from_secs(2);
/// A session that streamed this long resets the backoff.
const HEALTHY_AFTER: Duration = Duration::from_secs(30);
/// After privacy mode the camera answers RTSP with 404 for a few seconds while
/// it wakes; retry every second for this many attempts instead of backing off.
const WAKE_FAST_ATTEMPTS: u32 = 10;

#[derive(Clone)]
pub struct SourceConfig {
    /// For logs only, e.g. "living-room/sub".
    pub label: String,
    /// `rtsp://host[:port]/path` (or `rtsps://`, ADR 0055), without
    /// credentials.
    pub url: String,
    pub username: String,
    pub password: String,
}

impl fmt::Debug for SourceConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceConfig")
            .field("label", &self.label)
            .field("url", &self.url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceState {
    Idle,
    Connecting,
    Streaming,
    /// Waiting before the next attempt.
    Retrying {
        attempt: u32,
        error: String,
    },
}

/// What a viewer needs to know about the stream, from its SPS.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamParams {
    pub codec: VideoCodec,
    /// H.264's `profile-level-id` (e.g. 0x640033); 0 for H.265.
    pub profile_level_id: u32,
    /// H.265's `general_profile_idc` (1 Main, 2 Main 10), tier and level
    /// (30 × the level); 0 for H.264.
    pub h265_profile: u8,
    pub h265_tier: u8,
    pub h265_level: u8,
    /// The picture size and frame rate the SPS says (0 / `None` when it
    /// can't be read).
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
}

impl StreamParams {
    fn h264(sps: &[u8], profile_level_id: u32) -> Self {
        let (width, height) = crate::sps::dimensions(sps).unwrap_or((0, 0));
        Self {
            codec: VideoCodec::H264,
            profile_level_id,
            h265_profile: 0,
            h265_tier: 0,
            h265_level: 0,
            width,
            height,
            fps: None,
        }
    }

    fn h265(sps: &crate::h265::HevcSps) -> Self {
        Self {
            codec: VideoCodec::H265,
            profile_level_id: 0,
            h265_profile: sps.profile_idc,
            h265_tier: sps.tier,
            h265_level: sps.level_idc,
            width: sps.width,
            height: sps.height,
            fps: sps.fps,
        }
    }
}

/// Our own depacketizer for the stream's codec (retina's demuxer is too
/// strict for some cameras' parameter sets, see `h264.rs`).
enum Depack {
    H264(Depacketizer),
    H265(crate::h265::Depacketizer),
}

impl Depack {
    /// Each finished access unit: (Annex B, keyframe).
    fn push(&mut self, payload: &[u8], ts: u32, mark: bool, loss: bool) -> Vec<(Vec<u8>, bool)> {
        match self {
            Self::H264(d) => d.push(payload, ts, mark, loss).into_iter().map(|a| (a.data, a.keyframe)).collect(),
            Self::H265(d) => d.push(payload, ts, mark, loss).into_iter().map(|a| (a.data, a.keyframe)).collect(),
        }
    }

    fn codec(&self) -> VideoCodec {
        match self {
            Self::H264(_) => VideoCodec::H264,
            Self::H265(_) => VideoCodec::H265,
        }
    }

    /// The parameters the current SPS gives, when it changed since `last`.
    fn params(&self, last: Option<&[u8]>) -> Option<(Vec<u8>, StreamParams)> {
        match self {
            Self::H264(d) => {
                let sps = d.sps()?;
                (Some(sps) != last).then(|| (sps.to_vec(), StreamParams::h264(sps, d.profile_level_id().unwrap_or(0))))
            }
            Self::H265(d) => {
                let sps = d.sps()?;
                if Some(sps) == last {
                    return None;
                }
                crate::h265::parse_sps(sps).map(|s| (sps.to_vec(), StreamParams::h265(&s)))
            }
        }
    }
}

struct Inner {
    cfg: Mutex<SourceConfig>,
    tx: broadcast::Sender<Arc<VideoFrame>>,
    audio_tx: broadcast::Sender<Arc<AudioFrame>>,
    /// The camera's own AAC or G.711, as it came (the hub's clips mux it as-is).
    aac_tx: broadcast::Sender<Arc<AacFrame>>,
    audio_config: Mutex<Option<AudioConfig>>,
    /// RTSP sessions so far (each connection is one).
    sessions: AtomicU32,
    gop: Mutex<GopCache>,
    state: watch::Sender<SourceState>,
    params: Mutex<Option<StreamParams>>,
    /// The codec its last connection sent (kept while it's stopped: what
    /// a viewer will get when it starts again).
    codec: Mutex<Option<VideoCodec>>,
    seq: AtomicU64,
    users: AtomicUsize,
    task: Mutex<Option<JoinHandle<()>>>,
    frames_total: AtomicU64,
    /// Video bytes received (access units), for the measured bit rate.
    video_bytes: AtomicU64,
    private: AtomicBool,
    /// Just left privacy mode: retry quickly until the first frame.
    waking: AtomicBool,
    /// Bumped by [`Source::retry_now`]: a stream that isn't delivering
    /// tries again at once instead of at the end of its backoff.
    retry: watch::Sender<u64>,
    /// An `rtsps://` stream's certificate (ADR 0055): the camera's, shared
    /// by its streams; one of its own, trusted on first use, when nobody
    /// gave one.
    tls_pin: Mutex<Option<Arc<camstead_rtsps::Pin>>>,
    /// The camera's PLAY couldn't line its sound up with its video (no
    /// RTP-Info start for every track): the stream goes on without sound
    /// until it's reconfigured, rather than without its picture (ADR 0050).
    sound_off: AtomicBool,
    /// PLAYs refused for that in a row: sound goes off at the third, since
    /// a restreamer may leave a start out now and then (mediamtx over TCP
    /// just after a track's packets, 2026-10-23).
    unaligned: AtomicU32,
    /// The protocol a stream that isn't RTSP goes through, and which of the
    /// camera's streams this is (ADR 0059).
    frames: Mutex<Option<(Arc<dyn FrameSource>, StreamId)>>,
}

/// Cheap to clone; all clones share one camera connection.
#[derive(Clone)]
pub struct Source {
    inner: Arc<Inner>,
}

impl Source {
    pub fn new(cfg: SourceConfig) -> Self {
        let (tx, _) = broadcast::channel(256);
        let (audio_tx, _) = broadcast::channel(256);
        let (aac_tx, _) = broadcast::channel(256);
        let (state, _) = watch::channel(SourceState::Idle);
        Source {
            inner: Arc::new(Inner {
                cfg: Mutex::new(cfg),
                tx,
                audio_tx,
                aac_tx,
                audio_config: Mutex::new(None),
                sessions: AtomicU32::new(0),
                gop: Mutex::new(GopCache::new(600)),
                state,
                params: Mutex::new(None),
                codec: Mutex::new(None),
                seq: AtomicU64::new(0),
                users: AtomicUsize::new(0),
                task: Mutex::new(None),
                frames_total: AtomicU64::new(0),
                video_bytes: AtomicU64::new(0),
                private: AtomicBool::new(false),
                waking: AtomicBool::new(false),
                retry: watch::channel(0).0,
                tls_pin: Mutex::new(None),
                sound_off: AtomicBool::new(false),
                unaligned: AtomicU32::new(0),
                frames: Mutex::new(None),
            }),
        }
    }

    /// The protocol this source, the camera's `stream`, goes through when
    /// it isn't RTSP (ADR 0059; takes effect at the next connection).
    /// `None`: RTSP.
    pub fn set_frame_source(&self, stream: StreamId, frames: Option<Arc<dyn FrameSource>>) {
        *self.inner.frames.lock().expect("poisoned") = frames.map(|f| (f, stream));
    }

    /// Whether the link goes through a driver's own protocol.
    pub fn has_frame_source(&self) -> bool {
        self.inner.frames.lock().expect("poisoned").is_some()
    }

    /// The certificate an `rtsps://` stream's camera must show (ADR 0055;
    /// takes effect at the next connection). `None`: the first one seen.
    pub fn set_tls_pin(&self, pin: Option<Arc<camstead_rtsps::Pin>>) {
        *self.inner.tls_pin.lock().expect("poisoned") = pin;
    }

    /// What an `rtsps://` stream checks its camera's certificate with.
    pub fn tls_pin(&self) -> Option<Arc<camstead_rtsps::Pin>> {
        self.inner.tls_pin.lock().expect("poisoned").clone()
    }

    /// The network changed (the phone is back on Wi-Fi, ADR 0048): a
    /// stream that isn't delivering tries again now, from its first
    /// backoff step. A connection still being made starts over, since it
    /// went out the old way and could only wait for its timeout. A stream
    /// that delivers is left alone, and so is one that isn't running. True
    /// when this source was trying.
    pub fn retry_now(&self) -> bool {
        if matches!(*self.inner.state.borrow(), SourceState::Streaming | SourceState::Idle) {
            return false;
        }
        self.inner.retry.send_modify(|n| *n = n.wrapping_add(1));
        true
    }

    pub fn label(&self) -> String {
        self.inner.cfg.lock().expect("poisoned").label.clone()
    }

    /// The address it pulls from (never with credentials).
    pub fn url(&self) -> String {
        self.inner.cfg.lock().expect("poisoned").url.clone()
    }

    /// Replace the URL/credentials (e.g. after the camera's password changed); restarts if running.
    pub fn reconfigure(&self, cfg: SourceConfig) {
        *self.inner.cfg.lock().expect("poisoned") = cfg;
        self.inner.sound_off.store(false, Ordering::SeqCst);
        self.inner.unaligned.store(0, Ordering::SeqCst);
        if self.is_running() {
            self.stop();
            self.start();
        }
    }

    /// Start pulling the stream if it isn't already (never while private).
    pub fn start(&self) {
        let mut task = self.inner.task.lock().expect("poisoned");
        // Checked under the task lock, so a start can't race set_private(true).
        if self.inner.private.load(Ordering::SeqCst) || task.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let inner = Arc::clone(&self.inner);
        *task = Some(tokio::spawn(async move { run(inner).await }));
    }

    /// Privacy mode: disconnect, drop the cached frames and refuse to start
    /// until switched off. Switching off doesn't start the stream by itself.
    pub fn set_private(&self, private: bool) {
        {
            let _task = self.inner.task.lock().expect("poisoned");
            let was = self.inner.private.swap(private, Ordering::SeqCst);
            // Only a real change: the camera's own push repeats an "off".
            if private || was {
                self.inner.waking.store(!private, Ordering::SeqCst);
            }
        }
        if private {
            self.stop();
        }
    }

    pub fn is_private(&self) -> bool {
        self.inner.private.load(Ordering::SeqCst)
    }

    pub(crate) fn same_source(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    pub fn stop(&self) {
        if let Some(t) = self.inner.task.lock().expect("poisoned").take() {
            t.abort();
        }
        self.inner.gop.lock().expect("poisoned").clear();
        *self.inner.audio_config.lock().expect("poisoned") = None;
        *self.inner.params.lock().expect("poisoned") = None;
        self.inner.state.send_replace(SourceState::Idle);
    }

    pub fn is_running(&self) -> bool {
        self.inner.task.lock().expect("poisoned").as_ref().is_some_and(|t| !t.is_finished())
    }

    pub fn state(&self) -> watch::Receiver<SourceState> {
        self.inner.state.subscribe()
    }

    pub fn params(&self) -> Option<StreamParams> {
        self.inner.params.lock().expect("poisoned").clone()
    }

    /// The video codec the camera sent on this stream's last connection
    /// (`None` before it ever connected): H.264 or H.265 (ADR 0049).
    pub fn codec(&self) -> Option<VideoCodec> {
        *self.inner.codec.lock().expect("poisoned")
    }

    /// Tests: as if the stream had connected with `codec`.
    #[doc(hidden)]
    pub fn set_codec(&self, codec: Option<VideoCodec>) {
        *self.inner.codec.lock().expect("poisoned") = codec;
    }

    pub fn frames_total(&self) -> u64 {
        self.inner.frames_total.load(Ordering::Relaxed)
    }

    /// Video bytes received since the source was made (every connection):
    /// sampled over time, the stream's real bit rate.
    pub fn video_bytes(&self) -> u64 {
        self.inner.video_bytes.load(Ordering::Relaxed)
    }

    pub fn audio_config(&self) -> Option<AudioConfig> {
        self.inner.audio_config.lock().expect("poisoned").clone()
    }

    /// Tests: a stream's sound as its SDP would give it (set by the
    /// connection otherwise).
    #[doc(hidden)]
    pub fn set_audio_config(&self, config: Option<AudioConfig>) {
        *self.inner.audio_config.lock().expect("poisoned") = config;
    }

    pub fn subscribe_audio(&self) -> broadcast::Receiver<Arc<AudioFrame>> {
        self.inner.audio_tx.subscribe()
    }

    /// The camera's sound as it arrives, for clips that keep it as-is:
    /// AAC-LC access units, or G.711 cut into frames of
    /// [`crate::audio::AAC_FRAME_SAMPLES`] samples (none without either).
    pub fn subscribe_aac(&self) -> broadcast::Receiver<Arc<AacFrame>> {
        self.inner.aac_tx.subscribe()
    }

    /// The cached GOP plus a receiver for every later frame, with no gap and
    /// no overlap between the two.
    pub fn subscribe(&self) -> (Vec<Arc<VideoFrame>>, broadcast::Receiver<Arc<VideoFrame>>) {
        let gop = self.inner.gop.lock().expect("poisoned");
        let rx = self.inner.tx.subscribe();
        (gop.fresh_frames(GOP_MAX_AGE), rx)
    }

    /// Current cached GOP (for re-sending after a viewer's keyframe request).
    pub fn gop(&self) -> Vec<Arc<VideoFrame>> {
        self.inner.gop.lock().expect("poisoned").fresh_frames(GOP_MAX_AGE)
    }

    /// Viewer bookkeeping, used for idle shutdown.
    pub fn acquire(&self) -> usize {
        self.inner.users.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn release(&self) -> usize {
        self.inner.users.fetch_sub(1, Ordering::SeqCst).saturating_sub(1)
    }

    pub fn users(&self) -> usize {
        self.inner.users.load(Ordering::SeqCst)
    }
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(match attempt {
        0 | 1 => 1,
        2 => 2,
        3 => 5,
        _ => 10,
    })
}

/// The wait after a refused login: a camera counts each as a failed try, and
/// locks the client out after a few (Hikvision 5 in 30 minutes; Dahua's
/// example 3, its HTTP login counting too). One every 30 minutes from here.
const AUTH_HOLD: Duration = Duration::from_secs(30 * 60);

/// A network change doesn't fix a password: within this long after a refusal
/// a retry is ignored. New credentials ([`Source::reconfigure`]) start over
/// at once, since they restart the loop.
const AUTH_MIN_GAP: Duration = Duration::from_secs(60);

/// Marks a refused login in a try's error, from retina's status code.
const LOGIN_REFUSED: &str = "login refused";

/// Marks a frame source's "not a camera I speak" (ADR 0059): waited out
/// like a refusal, since a retry soon won't change it.
const NOT_SUPPORTED: &str = "not supported";

fn rtsp_error(step: &str, e: &retina::Error) -> String {
    if e.status_code() == Some(401) {
        format!("{step}: {LOGIN_REFUSED}: {e}")
    } else {
        format!("{step}: {e}")
    }
}

/// An error without the source's password in it. Some links carry the
/// login in their path (Xiongmai's `/user=…&password=…`, ADR 0052 and
/// 0057), and retina's errors can quote a link (a track's control URL):
/// the password, as typed or percent-encoded, becomes `***`. One under
/// three characters is left: replacing it would garble the message more
/// than it hides.
fn scrub(error: String, password: &str) -> String {
    if password.chars().count() < 3 {
        return error;
    }
    let mut encoded = String::new();
    for b in password.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(b));
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    let out = error.replace(password, "***");
    if encoded == password { out } else { out.replace(&encoded, "***") }
}

/// The camera refused the login (an RTSP 401).
fn auth_refused(error: &str) -> bool {
    error.contains(LOGIN_REFUSED)
}

/// Why a try's error is waited out for [`AUTH_HOLD`] rather than the
/// backoff: a refused login, or a camera the frame source doesn't speak.
fn held_for(error: &str) -> Option<&'static str> {
    if auth_refused(error) {
        Some(LOGIN_REFUSED)
    } else if error.starts_with(NOT_SUPPORTED) {
        Some(NOT_SUPPORTED)
    } else {
        None
    }
}

/// retina refused a PLAY whose RTP-Info leaves out a track's start
/// (`rtptime`), which it needs to line sound up with video: a camera, or a
/// restreamer, with sound it can't place. Before G.711 sound (ADR 0050)
/// such cameras' sound was never set up and they streamed video.
fn sound_unaligned(error: &str) -> bool {
    error.contains("rtptime")
}

/// Unplaceable PLAYs in a row before the stream goes on without sound.
const UNALIGNED_TRIES: u32 = 3;

impl Inner {
    /// One more PLAY refused for sound it can't place: `true` when that
    /// turns the sound off (the third in a row).
    fn note_unaligned(&self) -> bool {
        let n = self.unaligned.fetch_add(1, Ordering::SeqCst) + 1;
        if n >= UNALIGNED_TRIES {
            self.sound_off.store(true, Ordering::SeqCst);
        }
        n == UNALIGNED_TRIES
    }
}

async fn run(inner: Arc<Inner>) {
    retry_loop(inner, |inner, discontinuity| async move {
        let frames = inner.frames.lock().expect("poisoned").clone();
        match frames {
            Some((source, stream)) => frames_once(&inner, &source, stream, discontinuity).await,
            None => stream_once(&inner, discontinuity).await,
        }
    })
    .await;
}

/// How the source connects, for its log lines: `rtsp`, or a frame source's
/// scheme.
fn via(inner: &Inner) -> String {
    inner
        .frames
        .lock()
        .expect("poisoned")
        .as_ref()
        .map_or_else(|| "rtsp".to_string(), |(f, _)| f.scheme().to_string())
}

/// Connects with `attempt_once` again and again, waiting [`backoff`]
/// between tries; [`Source::retry_now`] ends a wait, or a try that hasn't
/// delivered a frame yet, and starts the backoff over.
async fn retry_loop<F, Fut>(inner: Arc<Inner>, mut attempt_once: F)
where
    F: FnMut(Arc<Inner>, bool) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let mut attempt = 0u32;
    let mut discontinuity = false;
    let mut retry = inner.retry.subscribe();
    loop {
        inner.state.send_replace(SourceState::Connecting);
        let started = Instant::now();
        retry.borrow_and_update();
        let (result, cut_short) = tokio::select! {
            r = attempt_once(Arc::clone(&inner), discontinuity) => (r, false),
            () = retry_before_streaming(&inner, &mut retry) => (Err("the network changed".to_string()), true),
        };
        let (label, password) = {
            let cfg = inner.cfg.lock().expect("poisoned");
            (cfg.label.clone(), cfg.password.clone())
        };
        let error = match result {
            Ok(()) => "stream ended".to_string(),
            Err(e) => scrub(e, &password),
        };
        if started.elapsed() > HEALTHY_AFTER {
            attempt = 0;
        }
        attempt += 1;
        discontinuity = true;
        inner.gop.lock().expect("poisoned").clear();
        let via = via(&inner);
        if let Some(why) = held_for(&error) {
            let hold = AUTH_HOLD;
            warn!(source = %label, "{via}: {why}; next try in {} min", hold.as_secs() / 60);
            inner.state.send_replace(SourceState::Retrying { attempt, error });
            tokio::time::sleep(AUTH_MIN_GAP.min(hold)).await;
            if hold > AUTH_MIN_GAP {
                retry.borrow_and_update();
                tokio::select! {
                    () = tokio::time::sleep(hold - AUTH_MIN_GAP) => {}
                    _ = retry.changed() => {}
                }
            }
            continue;
        }
        warn!(source = %label, attempt, "{via}: {error}; retrying");
        inner.state.send_replace(SourceState::Retrying { attempt, error });
        // Asked for during this try, or during the wait: the next try goes
        // now.
        let now = cut_short || retry.has_changed().unwrap_or(false) || {
            let fast = inner.waking.load(Ordering::SeqCst) && attempt <= WAKE_FAST_ATTEMPTS;
            let wait = if fast { Duration::from_secs(1) } else { backoff(attempt) };
            tokio::select! {
                () = tokio::time::sleep(wait) => false,
                changed = retry.changed() => changed.is_ok(),
            }
        };
        if now {
            info!(source = %label, "{via}: trying again now (asked to: the network changed, or a certificate was accepted)");
            attempt = 0;
        }
    }
}

/// Resolves once [`Source::retry_now`] is asked while the stream isn't
/// delivering (a try still connecting); never while it streams.
async fn retry_before_streaming(inner: &Inner, retry: &mut watch::Receiver<u64>) {
    loop {
        if retry.changed().await.is_err() {
            return std::future::pending().await;
        }
        if !matches!(*inner.state.borrow(), SourceState::Streaming) {
            return;
        }
    }
}

async fn stream_once(inner: &Arc<Inner>, discontinuity: bool) -> Result<(), String> {
    let cfg = inner.cfg.lock().expect("poisoned").clone();
    // Audio and video of one session count from the same start.
    let session_no = inner.sessions.fetch_add(1, Ordering::Relaxed) + 1;
    let url = url::Url::parse(&cfg.url).map_err(|e| format!("bad url: {e}"))?;
    // RTSPS (ADR 0055): TLS to the camera here, retina on a loopback bridge.
    // A refused login inside comes back as retina's 401, held as any other.
    let (url, _bridge) = if camstead_rtsps::is_rtsps(&cfg.url) {
        let pin = Arc::clone(
            inner
                .tls_pin
                .lock()
                .expect("poisoned")
                .get_or_insert_with(|| Arc::new(camstead_rtsps::Pin::new(None))),
        );
        let bridge = camstead_rtsps::open(&url, &cfg.username, &cfg.password, &pin)
            .await
            .map_err(|e| format!("tls: {e}"))?;
        (bridge.url().clone(), Some(bridge))
    } else {
        (url, None)
    };
    let opts = SessionOptions::default()
        .creds(Some(Credentials {
            username: cfg.username.clone(),
            password: cfg.password.clone(),
        }))
        .user_agent("camstead-hub".to_string())
        .session_group(Arc::new(SessionGroup::default()));

    let mut session = tokio::time::timeout(DESCRIBE_TIMEOUT, Session::describe(url, opts))
        .await
        .map_err(|_| "describe timed out".to_string())?
        .map_err(|e| rtsp_error("describe", &e))?;

    let (video, codec) = session
        .streams()
        .iter()
        .enumerate()
        .find_map(|(i, s)| {
            let codec = (s.media() == "video").then(|| VideoCodec::from_name(s.encoding_name())).flatten()?;
            Some((i, codec))
        })
        .ok_or_else(|| "no H.264 or H.265 video in the stream".to_string())?;
    // AAC-LC or G.711 (ADR 0050); other sound is left out.
    let audio = session.streams().iter().enumerate().find_map(|(i, stream)| {
        if stream.media() != "audio" {
            return None;
        }
        let aac_config = match stream.parameters() {
            Some(ParametersRef::Audio(a)) => Some(a.extra_data()),
            _ => None,
        };
        let channels = stream.channels().map(|c| c.get());
        AudioConfig::from_sdp(stream.encoding_name(), stream.clock_rate_hz(), channels, aac_config).map(|config| (i, config))
    });
    let audio = audio.filter(|_| !inner.sound_off.load(Ordering::SeqCst));

    // Seed the parameter sets from the SDP when retina could read them;
    // in-band ones win later.
    let mut depack = match codec {
        VideoCodec::H264 => {
            let mut d = Depacketizer::new();
            if let Some(ParametersRef::Video(v)) = session.streams()[video].parameters()
                && let Some(avc) = AvcConfig::parse(v.extra_data())
                && let (Some(sps), Some(pps)) = (avc.sps.first(), avc.pps.first())
            {
                d.set_parameters(sps.clone(), pps.clone());
            }
            Depack::H264(d)
        }
        VideoCodec::H265 => {
            let mut d = crate::h265::Depacketizer::new();
            if let Some(ParametersRef::Video(v)) = session.streams()[video].parameters()
                && let VideoParametersCodec::H265 { vps, sps, pps } = v.codec_params()
            {
                d.set_parameters(vps.to_vec(), sps.to_vec(), pps.to_vec());
            }
            Depack::H265(d)
        }
    };
    *inner.codec.lock().expect("poisoned") = Some(codec);
    debug!(source = %cfg.label, codec = codec.as_str(), "video codec");

    tokio::time::timeout(
        DESCRIBE_TIMEOUT,
        session.setup(
            video,
            SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default())),
        ),
    )
    .await
    .map_err(|_| "setup timed out".to_string())?
    .map_err(|e| rtsp_error("setup", &e))?;
    let mut audio = if let Some((index, config)) = audio {
        match tokio::time::timeout(
            DESCRIBE_TIMEOUT,
            session.setup(
                index,
                SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default())),
            ),
        )
        .await
        {
            Ok(Ok(())) => {
                info!(source = %cfg.label, audio = %config, "sound");
                Some((index, AudioIngest::new(config, session_no)))
            }
            _ => {
                warn!(source = %cfg.label, "audio setup unavailable; video continues");
                None
            }
        }
    } else {
        None
    };
    *inner.audio_config.lock().expect("poisoned") = audio.as_ref().map(|(_, ingest)| ingest.config().clone());
    let mut session = match tokio::time::timeout(DESCRIBE_TIMEOUT, session.play(PlayOptions::default())).await {
        Err(_) => return Err("play timed out".to_string()),
        Ok(Err(e)) => {
            let error = rtsp_error("play", &e);
            if audio.is_some() && sound_unaligned(&error) && inner.note_unaligned() {
                warn!(source = %cfg.label, "the camera's PLAY doesn't say where each track starts: video without sound");
            }
            return Err(error);
        }
        Ok(Ok(session)) => {
            inner.unaligned.store(0, Ordering::SeqCst);
            session
        }
    };

    let mut out = Delivery::new(cfg.label.clone(), session_no, discontinuity);
    let mut last_video = Instant::now();
    let mut rate = Rate::new("rtsp in");
    loop {
        let item = match tokio::time::timeout(STALL_TIMEOUT, session.next()).await {
            Err(_) => return Err("no frames for 8 s".into()),
            Ok(None) => return Ok(()),
            Ok(Some(Err(e))) => return Err(format!("rtsp: {e}")),
            Ok(Some(Ok(item))) => item,
        };
        let PacketItem::Rtp(pkt) = item else { continue };
        if last_video.elapsed() > VIDEO_STALL_TIMEOUT {
            return Err("no video frames for 15 s".into());
        }
        if let Some((index, ingest)) = &mut audio
            && pkt.stream_id() == *index
        {
            out.audio(
                inner,
                ingest,
                pkt.payload(),
                pkt.timestamp().elapsed().max(0) as u64,
                pkt.loss() > 0,
            );
            continue;
        }
        if pkt.stream_id() != video {
            continue;
        }
        last_video = Instant::now();
        rate.count(&cfg.label, pkt.payload().len());
        let ts = pkt.timestamp().elapsed().max(0) as u64;
        let units = depack.push(pkt.payload(), ts as u32, pkt.mark(), pkt.loss() > 0);
        out.video(inner, &depack, units, ts);
    }
}

/// What the camera manages to send: a choking camera (its uplink, its CPU)
/// shows as a falling rate and growing gaps before it stops (debug log).
struct Rate {
    what: &'static str,
    bytes: u64,
    since: Instant,
    gap: Duration,
    last: Option<Instant>,
}

impl Rate {
    fn new(what: &'static str) -> Self {
        Self {
            what,
            bytes: 0,
            since: Instant::now(),
            gap: Duration::ZERO,
            last: None,
        }
    }

    fn count(&mut self, label: &str, bytes: usize) {
        self.bytes += bytes as u64;
        self.gap = self.gap.max(self.last.map(|t| t.elapsed()).unwrap_or_default());
        self.last = Some(Instant::now());
        if self.since.elapsed() >= RATE_EVERY {
            debug!(
                source = %label,
                kbps = self.bytes * 8 / self.since.elapsed().as_millis().max(1) as u64,
                max_gap_ms = self.gap.as_millis() as u64,
                "{}", self.what
            );
            self.bytes = 0;
            self.gap = Duration::ZERO;
            self.since = Instant::now();
        }
    }
}

/// One connection's way out: finished pictures into the GOP cache and to
/// every subscriber, sound to live view and clips. The same for RTSP and
/// for frame sources.
struct Delivery {
    label: String,
    session: u32,
    discontinuity: bool,
    streaming: bool,
    last_sps: Option<Vec<u8>>,
    audio_errors: u64,
}

impl Delivery {
    fn new(label: String, session: u32, discontinuity: bool) -> Self {
        Self {
            label,
            session,
            discontinuity,
            streaming: false,
            last_sps: None,
            audio_errors: 0,
        }
    }

    /// Access units the depacketizer finished, at `ts` (90 kHz from the
    /// connection's start).
    fn video(&mut self, inner: &Inner, depack: &Depack, units: Vec<(Vec<u8>, bool)>, ts: u64) {
        if let Some((sps, params)) = depack.params(self.last_sps.as_deref()) {
            debug!(source = %self.label, codec = params.codec.as_str(), width = params.width, height = params.height, fps = ?params.fps, "stream parameters");
            self.last_sps = Some(sps);
            *inner.params.lock().expect("poisoned") = Some(params);
        }
        for (data, keyframe) in units {
            if !self.streaming {
                self.streaming = true;
                info!(source = %self.label, "streaming");
                inner.waking.store(false, Ordering::SeqCst);
                inner.state.send_replace(SourceState::Streaming);
            }
            let vf = Arc::new(VideoFrame {
                seq: inner.seq.fetch_add(1, Ordering::Relaxed),
                data: Arc::from(data.into_boxed_slice()),
                keyframe,
                ts90k: ts,
                received: Instant::now(),
                discontinuity: self.discontinuity,
                session: self.session,
                codec: depack.codec(),
            });
            self.discontinuity = false;
            inner.frames_total.fetch_add(1, Ordering::Relaxed);
            inner.video_bytes.fetch_add(vf.data.len() as u64, Ordering::Relaxed);
            // Push to the GOP and broadcast under one lock so subscribe() sees no gap.
            let mut gop = inner.gop.lock().expect("poisoned");
            gop.push(Arc::clone(&vf));
            let _ = inner.tx.send(vf);
        }
    }

    /// One packet of sound at `ts` (its own clock, from the connection's
    /// start). Clips get the camera's own frames (cheap: no decode); live
    /// view gets Opus, decoded only while someone listens.
    fn audio(&mut self, inner: &Inner, ingest: &mut AudioIngest, payload: &[u8], ts: u64, lost: bool) {
        let out = ingest.packet(
            payload,
            ts,
            lost,
            inner.audio_tx.receiver_count() > 0,
            inner.aac_tx.receiver_count() > 0,
        );
        for frame in out.clips {
            let _ = inner.aac_tx.send(Arc::new(frame));
        }
        for frame in out.live {
            let _ = inner.audio_tx.send(Arc::new(frame));
        }
        for _ in 0..out.errors {
            self.audio_errors += 1;
            if self.audio_errors.is_power_of_two() {
                warn!(source = %self.label, count = self.audio_errors, "audio decode unavailable");
            }
        }
    }
}

/// A frame source's failure as the retry loop reads it: a refused login
/// (or a lockout), or a camera it doesn't speak, carries the tag that holds
/// the next try for 30 minutes.
fn frame_error(e: FrameError) -> String {
    match e {
        FrameError::Refused(why) => format!("{LOGIN_REFUSED}: {why}"),
        e @ FrameError::LockedOut(_) => format!("{LOGIN_REFUSED}: {e}"),
        FrameError::Unsupported(why) => format!("{NOT_SUPPORTED}: {why}"),
        FrameError::Failed(why) => why,
    }
}

/// The engine's codec for a frame source's.
fn video_codec(codec: FrameCodec) -> VideoCodec {
    match codec {
        FrameCodec::H264 => VideoCodec::H264,
        FrameCodec::H265 => VideoCodec::H265,
    }
}

/// The engine's sound for a frame source's format (`None`: not taken).
fn sound_config(format: &SoundFormat) -> Option<AudioConfig> {
    match format.codec {
        SoundCodec::Pcma => AudioConfig::g711(crate::audio::AudioCodec::Pcma, format.rate, format.channels),
        SoundCodec::Pcmu => AudioConfig::g711(crate::audio::AudioCodec::Pcmu, format.rate, format.channels),
        SoundCodec::Aac => AudioConfig::parse(&format.asc),
    }
}

/// One AAC access unit as an RTP AAC-hbr payload (RFC 3640: one AU-header
/// of 13 bits of size and 3 of index), the form the audio ingest takes.
fn aac_hbr(unit: &[u8]) -> Option<Vec<u8>> {
    let size = u16::try_from(unit.len()).ok().filter(|n| *n > 0 && *n < 1 << 13)?;
    let mut out = Vec::with_capacity(unit.len() + 4);
    out.extend_from_slice(&16u16.to_be_bytes());
    out.extend_from_slice(&(size << 3).to_be_bytes());
    out.extend_from_slice(unit);
    Some(out)
}

/// The NAL units of an Annex B access unit (start codes and trailing zero
/// bytes left out).
pub(crate) fn annexb_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut nals = Vec::with_capacity(starts.len());
    for (n, &start) in starts.iter().enumerate() {
        let mut end = starts.get(n + 1).map_or(data.len(), |next| next - 3);
        while end > start && data[end - 1] == 0 {
            end -= 1;
        }
        if end > start {
            nals.push(&data[start..end]);
        }
    }
    nals
}

/// One connection through a driver's own protocol (ADR 0059): its units go
/// through our depacketizers one NAL unit at a time, as single-NAL RTP
/// payloads would, so parameter sets, keyframes and repairs are RTSP's.
/// Pictures and sound count from the connection's first unit.
async fn frames_once(inner: &Arc<Inner>, frames: &Arc<dyn FrameSource>, stream: StreamId, discontinuity: bool) -> Result<(), String> {
    let cfg = inner.cfg.lock().expect("poisoned").clone();
    let session_no = inner.sessions.fetch_add(1, Ordering::Relaxed) + 1;
    let source = StreamSource {
        url: cfg.url.clone(),
        username: cfg.username.clone(),
        password: cfg.password.clone(),
    };
    let mut units = tokio::time::timeout(FRAME_OPEN_TIMEOUT, frames.open(stream, &source))
        .await
        .map_err(|_| format!("{}: the camera didn't answer in time", frames.scheme()))?
        .map_err(frame_error)?;
    *inner.audio_config.lock().expect("poisoned") = None;
    let mut out = Delivery::new(cfg.label.clone(), session_no, discontinuity);
    let mut depack: Option<Depack> = None;
    let mut audio: Option<AudioIngest> = None;
    let mut origin: Option<u64> = None;
    // Where the next sound should start: a stamp a few milliseconds off
    // (90 kHz stamps rounded by the camera) is taken as on time, so clips
    // don't get a gap or a restart for it.
    let mut audio_next: Option<u64> = None;
    let mut last_video = Instant::now();
    let mut rate = Rate::new("frames in");
    loop {
        let unit = match tokio::time::timeout(STALL_TIMEOUT, units.next()).await {
            Err(_) => return Err("no frames for 8 s".into()),
            Ok(None) => return Ok(()),
            Ok(Some(Err(e))) => return Err(frame_error(e)),
            Ok(Some(Ok(unit))) => unit,
        };
        if last_video.elapsed() > VIDEO_STALL_TIMEOUT {
            return Err("no video frames for 15 s".into());
        }
        match unit {
            MediaUnit::Audio { format, data, ts90k } => {
                if inner.sound_off.load(Ordering::SeqCst) {
                    continue;
                }
                let Some(config) = sound_config(&format) else {
                    continue;
                };
                if audio.as_ref().is_none_or(|a| *a.config() != config) {
                    info!(source = %cfg.label, audio = %config, "sound");
                    *inner.audio_config.lock().expect("poisoned") = Some(config.clone());
                    audio = Some(AudioIngest::new(config, session_no));
                    audio_next = None;
                }
                let Some(ingest) = audio.as_mut() else { continue };
                let start = *origin.get_or_insert(ts90k);
                let mut ts = ts90k.saturating_sub(start) * u64::from(format.rate) / 90_000;
                if let Some(next) = audio_next
                    && ts.abs_diff(next) <= u64::from(format.rate) / 100
                {
                    ts = next;
                }
                let samples = match format.codec {
                    SoundCodec::Aac => u64::from(crate::audio::AAC_FRAME_SAMPLES),
                    _ => (data.len() / usize::from(format.channels.max(1))) as u64,
                };
                audio_next = Some(ts + samples);
                match format.codec {
                    SoundCodec::Aac => {
                        if let Some(payload) = aac_hbr(&data) {
                            out.audio(inner, ingest, &payload, ts, false);
                        }
                    }
                    SoundCodec::Pcma | SoundCodec::Pcmu => out.audio(inner, ingest, &data, ts, false),
                }
            }
            MediaUnit::Video { codec, data, ts90k } => {
                let codec = video_codec(codec);
                if depack.as_ref().is_none_or(|d| d.codec() != codec) {
                    debug!(source = %cfg.label, codec = codec.as_str(), "video codec");
                    *inner.codec.lock().expect("poisoned") = Some(codec);
                    depack = Some(match codec {
                        VideoCodec::H264 => Depack::H264(Depacketizer::new()),
                        VideoCodec::H265 => Depack::H265(crate::h265::Depacketizer::new()),
                    });
                }
                let Some(d) = depack.as_mut() else { continue };
                last_video = Instant::now();
                rate.count(&cfg.label, data.len());
                let start = *origin.get_or_insert(ts90k);
                let ts = ts90k.saturating_sub(start);
                let nals = annexb_nals(&data);
                let last = nals.len().saturating_sub(1);
                let mut finished = Vec::new();
                for (i, nal) in nals.into_iter().enumerate() {
                    finished.extend(d.push(nal, ts as u32, i == last, false));
                }
                out.video(inner, d, finished, ts);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Source {
        Source::new(SourceConfig {
            label: "test/sub".into(),
            // Nothing listens on port 9: a started source just keeps retrying.
            url: "rtsp://127.0.0.1:9/sub".into(),
            username: "u".into(),
            password: "p".into(),
        })
    }

    #[test]
    fn a_password_in_a_link_never_reaches_the_log() {
        let e = "describe: Expected rtptime on PLAY, missing on stream 0 (\"rtsp://10.0.0.5:554/user=admin&password=Xm%2Fpw%20one&channel=1&stream=0.sdp/trackID=0\")";
        let s = scrub(e.to_string(), "Xm/pw one");
        assert!(!s.contains("Xm%2Fpw") && s.contains("password=***&channel=1"), "{s}");
        assert_eq!(scrub("cut (Xm/pw one)".into(), "Xm/pw one"), "cut (***)");
        assert_eq!(scrub("10.0.0.5:554".into(), "5"), "10.0.0.5:554", "too short to look for");
    }

    fn frame(seq: u64, keyframe: bool) -> Arc<VideoFrame> {
        Arc::new(VideoFrame {
            seq,
            data: Arc::from(vec![0u8; 4].into_boxed_slice()),
            keyframe,
            ts90k: seq * 9000,
            received: Instant::now(),
            discontinuity: false,
            session: 0,
            codec: crate::frame::VideoCodec::H264,
        })
    }

    #[tokio::test]
    async fn private_source_drops_cached_frames_and_stays_stopped() {
        let s = source();
        s.start();
        assert!(s.is_running());
        s.inner.gop.lock().unwrap().push(frame(0, true));
        s.inner.gop.lock().unwrap().push(frame(1, false));
        assert_eq!(s.gop().len(), 2);

        s.set_private(true);
        assert!(s.is_private() && !s.is_running());
        assert!(s.gop().is_empty(), "no frame from before privacy mode may be served");
        assert_eq!(*s.state().borrow(), SourceState::Idle);
        s.start();
        assert!(!s.is_running(), "a viewer or recorder can't restart a private source");

        s.set_private(false);
        assert!(!s.is_running(), "switching off doesn't start by itself");
        assert!(s.inner.waking.load(Ordering::SeqCst), "waking retries fast");
        s.set_private(false);
        assert!(s.inner.waking.load(Ordering::SeqCst), "a repeated off keeps waking");
        s.start();
        assert!(s.is_running());
        s.stop();
    }

    /// Every try fails at once; counts them.
    fn refusing(tries: &Arc<AtomicU32>) -> impl FnMut(Arc<Inner>, bool) -> std::future::Ready<Result<(), String>> + use<> {
        let tries = Arc::clone(tries);
        move |_, _| {
            tries.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Err("connection refused".to_string()))
        }
    }

    /// The phone's Wi-Fi came back (ADR 0048): the next try goes now, not
    /// at the end of a 10 s wait, and the backoff starts over. The clock is
    /// tokio's, paused: it moves only when every task waits.
    #[tokio::test(start_paused = true)]
    async fn a_retry_skips_the_backoff_and_starts_it_over() {
        let s = source();
        let tries = Arc::new(AtomicU32::new(0));
        let task = tokio::spawn(retry_loop(Arc::clone(&s.inner), refusing(&tries)));
        // Tries at 0, 1, 3 and 8 s (waits of 1, 2 and 5 s), then 10 s.
        tokio::time::sleep(Duration::from_millis(8_500)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 4);
        assert!(matches!(*s.state().borrow(), SourceState::Retrying { attempt: 4, .. }));
        tokio::time::sleep(Duration::from_secs(9)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 4, "still waiting out the 10 s");

        assert!(s.retry_now());
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 5, "tried again at once");
        // From the first step again: 1 s to the next try, not 10.
        tokio::time::sleep(Duration::from_millis(1_100)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 6);
        task.abort();
    }

    /// A try that went out the old way (cellular, a Wi-Fi that's gone)
    /// would wait for its timeout: a retry starts it over. A stream that
    /// delivers is never cut.
    #[tokio::test(start_paused = true)]
    async fn a_retry_restarts_a_hanging_try_but_never_a_stream() {
        let s = source();
        let tries = Arc::new(AtomicU32::new(0));
        let t = Arc::clone(&tries);
        let task = tokio::spawn(retry_loop(Arc::clone(&s.inner), move |inner, _| {
            let n = t.fetch_add(1, Ordering::SeqCst) + 1;
            async move {
                // The first try hangs; the second one streams.
                if n >= 2 {
                    inner.state.send_replace(SourceState::Streaming);
                }
                std::future::pending::<Result<(), String>>().await
            }
        }));
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 1);
        assert_eq!(*s.state().borrow(), SourceState::Connecting);

        assert!(s.retry_now());
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 2, "the hanging try started over");
        assert_eq!(*s.state().borrow(), SourceState::Streaming);

        assert!(!s.retry_now(), "a stream that delivers is left alone");
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 2);
        task.abort();
    }

    /// Every try is refused as retina words it (an RTSP 401).
    fn unauthorized(tries: &Arc<AtomicU32>) -> impl FnMut(Arc<Inner>, bool) -> std::future::Ready<Result<(), String>> + use<> {
        let tries = Arc::clone(tries);
        move |_, _| {
            tries.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Err("describe: login refused: 401 Unauthorized".to_string()))
        }
    }

    /// A refused login is tried again every 30 minutes, never at the network
    /// pace: cameras lock the client out after a few (Hikvision 5 in 30
    /// minutes, Dahua's example 3). A network change in the first minute
    /// changes nothing.
    #[tokio::test(start_paused = true)]
    async fn a_refused_login_waits_half_an_hour() {
        let s = source();
        let tries = Arc::new(AtomicU32::new(0));
        let task = tokio::spawn(retry_loop(Arc::clone(&s.inner), unauthorized(&tries)));
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 1);
        assert!(s.retry_now());
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 1, "a network change doesn't fix a password");
        tokio::time::sleep(Duration::from_secs(28 * 60)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 1, "still waiting");
        tokio::time::sleep(Duration::from_secs(2 * 60)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 2, "tried again after 30 minutes");
        tokio::time::sleep(Duration::from_secs(2 * 60 * 60)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 6, "one every 30 minutes");
        task.abort();
    }

    /// Past the first minute, a retry (the owner's, or the network's) ends
    /// the wait.
    #[tokio::test(start_paused = true)]
    async fn a_retry_after_the_first_minute_ends_the_wait() {
        let s = source();
        let tries = Arc::new(AtomicU32::new(0));
        let task = tokio::spawn(retry_loop(Arc::clone(&s.inner), unauthorized(&tries)));
        tokio::time::sleep(Duration::from_secs(90)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 1);
        assert!(s.retry_now());
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(tries.load(Ordering::SeqCst), 2);
        task.abort();
    }

    #[test]
    fn a_refusal_is_told_from_other_errors() {
        assert!(auth_refused("describe: login refused: 401 Unauthorized"));
        // Only the tag counts: a 404 or a text that names a 401 is no refusal.
        assert!(!auth_refused("describe: 404 Not Found"));
        assert!(!auth_refused("describe: Received Unauthorized after trying digest auth"));
        assert!(!auth_refused("describe timed out"));
        assert!(!auth_refused("describe: connection refused"));
    }

    #[test]
    fn a_stopped_source_isnt_retried() {
        let s = source();
        assert!(!s.retry_now(), "never started");
    }

    /// A PLAY retina refuses for a missing track start (seen from mediamtx
    /// on a path with a query, as the Dahua driver's, and now and then over
    /// TCP): from the third in a row the stream goes without sound, until
    /// the source is reconfigured (ADR 0050).
    #[test]
    fn sound_that_cant_be_lined_up_is_left_out_until_reconfigured() {
        let play = "play: 200 response to PLAY CSeq=4: Expected rtptime on PLAY with mode Default, missing on stream 0";
        assert!(sound_unaligned(play));
        assert!(!sound_unaligned("play: 454 Session Not Found"));
        assert!(!sound_unaligned(&format!("describe: {LOGIN_REFUSED}: 401")));
        let s = source();
        // Twice may be a restreamer's moment (mediamtx over TCP): the third
        // in a row turns sound off.
        assert!(!s.inner.note_unaligned() && !s.inner.note_unaligned());
        assert!(!s.inner.sound_off.load(Ordering::SeqCst));
        assert!(s.inner.note_unaligned());
        assert!(s.inner.sound_off.load(Ordering::SeqCst));
        let cfg = s.inner.cfg.lock().unwrap().clone();
        s.reconfigure(cfg);
        assert!(!s.inner.sound_off.load(Ordering::SeqCst), "a new URL or login tries sound again");
        assert_eq!(s.inner.unaligned.load(Ordering::SeqCst), 0);
    }
}
