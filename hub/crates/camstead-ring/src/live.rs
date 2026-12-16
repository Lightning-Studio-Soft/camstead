//! One live session with Ring per camera, shared by everyone who watches
//! or records it, and ended a short while after the last one leaves (a
//! Ring session costs Ring and drains a battery camera).
//!
//! [`RingFeeds`] hands those sessions to the hub the way ADR 0060's cameras
//! do (`camstead_cloudkeys::FeedOpener`): H.264 access units and sound as
//! [`Unit`]s from the last keyframe on, which `camstead_cloudkeys::FeedFrames`
//! gives the media engine as the camera's frame source (ADR 0059): each
//! connection the engine opens is one hold on the session.
//!
//! The camera's speaker goes through the same session
//! ([`LiveVideo::talk`], [`crate::talk`]): a talker holds it like a viewer.
//!
//! **Nothing starts while video through Ring is off** for the camera
//! ([`LiveVideo::set_allowed`]): `subscribe` and `talk` refuse, and turning
//! it off ends a session in progress at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::sound::OpusToAlaw;
use camstead_cloudkeys::{AudioFormat, FeedError, FeedOpener, Unit, UnitSource, VideoCodec};
use camstead_core::api::StreamId;
use camstead_core::driver::{DriverError, MakerCloudError};
use futures::future::BoxFuture;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::peer::{Call, nal_units};
use crate::talk::{RingTalk, Talk};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    /// G.711 µ-law, 8 kHz.
    Pcmu,
    /// Opus, 48 kHz.
    Opus,
}

/// One sample of a live session.
#[derive(Debug, Clone)]
pub enum Sample {
    /// One H.264 access unit, Annex B. A keyframe carries its SPS and PPS
    /// first. `ts90k` counts from the session's first picture.
    Video { data: Arc<[u8]>, keyframe: bool, ts90k: u64 },
    /// One audio packet as Ring sent it; `ts` on the codec's clock, from
    /// the session's first sound.
    Audio { codec: AudioCodec, data: Arc<[u8]>, ts: u64 },
}

/// The last keyframe, its parameter sets, as a viewer starts from them.
#[derive(Debug, Clone)]
pub struct Keyframe {
    pub sample: Sample,
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

/// A viewer's (or a recording's) hold on the session.
pub struct Subscription {
    /// Where to start: the session's last keyframe.
    pub keyframe: Keyframe,
    pub samples: broadcast::Receiver<Sample>,
    /// Why the session ended, once it has.
    pub ended: watch::Receiver<Option<String>>,
    _hold: Hold,
}

/// A running session's samples, last keyframe, end and talk.
#[derive(Clone)]
struct Handles {
    tx: broadcast::Sender<Sample>,
    keyframe: watch::Receiver<Option<Keyframe>>,
    ended: watch::Receiver<Option<String>>,
    talk: mpsc::Sender<Talk>,
}

type Starter = Arc<dyn Fn() -> BoxFuture<'static, Result<Call, DriverError>> + Send + Sync>;

/// A camera's live sessions.
#[derive(Clone)]
pub struct LiveVideo {
    inner: Arc<Inner>,
}

struct Inner {
    label: String,
    start: Starter,
    allowed: AtomicBool,
    /// How long a session outlives its last viewer.
    linger: Duration,
    /// How long the first keyframe may take.
    first_frame: Duration,
    state: Mutex<State>,
    turn: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct State {
    users: usize,
    current: Option<Running>,
    /// A session that failed to start isn't tried again before this.
    failed: Option<(Instant, String)>,
    generation: u64,
    started: u64,
}

struct Running {
    generation: u64,
    handles: Handles,
    _stop: oneshot::Sender<()>,
}

/// After a failed start, how long before another.
const RETRY_AFTER: Duration = Duration::from_secs(10);

impl LiveVideo {
    pub fn new(
        label: impl Into<String>,
        linger: Duration,
        first_frame: Duration,
        start: impl Fn() -> BoxFuture<'static, Result<Call, DriverError>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                label: label.into(),
                start: Arc::new(start),
                allowed: AtomicBool::new(false),
                linger,
                first_frame,
                state: Mutex::new(State::default()),
                turn: tokio::sync::Mutex::new(()),
            }),
        }
    }

    /// Whether the owner lets this camera's video come through Ring.
    /// Turning it off ends the session in progress.
    pub fn set_allowed(&self, on: bool) {
        let was = self.inner.allowed.swap(on, Ordering::SeqCst);
        if was && !on {
            let mut s = self.inner.state.lock().expect("poisoned");
            if s.current.take().is_some() {
                info!(camera = %self.inner.label, "video through Ring turned off; the session ends");
            }
            s.failed = None;
        }
    }

    pub fn allowed(&self) -> bool {
        self.inner.allowed.load(Ordering::SeqCst)
    }

    /// Viewers and recordings holding the session now.
    pub fn users(&self) -> usize {
        self.inner.state.lock().expect("poisoned").users
    }

    /// Whether a session runs now.
    pub fn running(&self) -> bool {
        let s = self.inner.state.lock().expect("poisoned");
        s.current.as_ref().is_some_and(|r| r.handles.ended.borrow().is_none())
    }

    /// Sessions started so far.
    pub fn sessions_started(&self) -> u64 {
        self.inner.state.lock().expect("poisoned").started
    }

    fn current(&self) -> Option<Handles> {
        let s = self.inner.state.lock().expect("poisoned");
        let r = s.current.as_ref().filter(|r| r.handles.ended.borrow().is_none())?;
        Some(r.handles.clone())
    }

    async fn ensure_running(&self) -> Result<Handles, DriverError> {
        if let Some(h) = self.current() {
            return Ok(h);
        }
        let _turn = self.inner.turn.lock().await;
        if let Some(h) = self.current() {
            return Ok(h);
        }
        if let Some((until, why)) = self.inner.state.lock().expect("poisoned").failed.clone()
            && Instant::now() < until
        {
            return Err(DriverError::Offline(why));
        }
        if !self.allowed() {
            return Err(off());
        }
        info!(camera = %self.inner.label, "starting live view through Ring's cloud");
        let call = match (self.inner.start)().await {
            Ok(c) => c,
            Err(e) => {
                self.inner.state.lock().expect("poisoned").failed = Some((Instant::now() + RETRY_AFTER, e.to_string()));
                return Err(e);
            }
        };
        let (tx, _) = broadcast::channel(1024);
        let (key_tx, key_rx) = watch::channel(None);
        let (ended_tx, ended_rx) = watch::channel(None);
        let (stop_tx, stop_rx) = oneshot::channel();
        let handles = Handles {
            tx: tx.clone(),
            keyframe: key_rx,
            ended: ended_rx,
            talk: call.talk.clone(),
        };
        let generation = {
            let mut s = self.inner.state.lock().expect("poisoned");
            // Turned off while Ring's session was starting: it ends here
            // (checked under the lock `set_allowed` takes after its swap).
            if !self.allowed() {
                return Err(off());
            }
            s.generation += 1;
            s.started += 1;
            s.failed = None;
            s.current = Some(Running {
                generation: s.generation,
                handles: handles.clone(),
                _stop: stop_tx,
            });
            s.generation
        };
        tokio::spawn(pump(self.clone(), generation, call, tx, key_tx, ended_tx, stop_rx));
        Ok(handles)
    }

    fn release(&self) {
        let generation = {
            let mut s = self.inner.state.lock().expect("poisoned");
            s.users = s.users.saturating_sub(1);
            if s.users > 0 {
                return;
            }
            s.generation
        };
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(me.inner.linger).await;
            let mut s = me.inner.state.lock().expect("poisoned");
            if s.users == 0 && s.generation == generation && s.current.take().is_some() {
                debug!(camera = %me.inner.label, "nobody watches; Ring's session ends");
            }
        });
    }
}

pub(crate) fn off() -> DriverError {
    DriverError::Unsupported("video through Ring is off for this camera".into())
}

impl LiveVideo {
    /// Starts the camera's live session, or joins the one running; samples
    /// come until the subscription is dropped or [`Subscription::ended`]
    /// says why it stopped.
    pub async fn subscribe(&self) -> Result<Subscription, DriverError> {
        let (handles, keyframe, hold) = self.join().await?;
        Ok(Subscription {
            keyframe,
            samples: handles.tx.subscribe(),
            ended: handles.ended,
            _hold: hold,
        })
    }

    /// The camera's speaker through its session (two-way talk): starts the
    /// session or joins the one running, holds it while the talker lives,
    /// and switches Ring's speaker on (off again when the talker closes).
    pub async fn talk(&self) -> Result<RingTalk, DriverError> {
        let (handles, _, hold) = self.join().await?;
        handles
            .talk
            .send(Talk::Start)
            .await
            .map_err(|_| DriverError::Offline("Ring's session ended".into()))?;
        Ok(RingTalk::new(self.clone(), handles.talk, handles.ended, hold))
    }

    /// One more hold on the session, once it has a picture.
    async fn join(&self) -> Result<(Handles, Keyframe, Hold), DriverError> {
        if !self.allowed() {
            return Err(off());
        }
        self.inner.state.lock().expect("poisoned").users += 1;
        let hold = Hold(self.clone());
        let handles = self.ensure_running().await?;
        let mut keyframe = handles.keyframe.clone();
        let ended = handles.ended.clone();
        let first = tokio::time::timeout(self.inner.first_frame, async {
            loop {
                if let Some(k) = keyframe.borrow_and_update().clone() {
                    return Ok(k);
                }
                if let Some(why) = ended.borrow().clone() {
                    return Err(DriverError::Offline(why));
                }
                let mut e = ended.clone();
                tokio::select! {
                    r = keyframe.changed() => if r.is_err() { return Err(DriverError::Offline("the session ended".into())) },
                    _ = e.changed() => {}
                }
            }
        })
        .await
        .map_err(|_| DriverError::Offline("Ring sent no picture in time".into()))??;
        Ok((handles, first, hold))
    }
}

/// Holds the session while it lives.
pub(crate) struct Hold(LiveVideo);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// Moves the call's samples out to the subscribers; keeps the last
/// keyframe; ends when the call does or the session is dropped.
async fn pump(
    live: LiveVideo,
    generation: u64,
    mut call: Call,
    tx: broadcast::Sender<Sample>,
    key_tx: watch::Sender<Option<Keyframe>>,
    ended_tx: watch::Sender<Option<String>>,
    mut stop: oneshot::Receiver<()>,
) {
    let reason = loop {
        tokio::select! {
            _ = &mut stop => break "nobody watches".to_string(),
            s = call.samples.recv() => match s {
                Some(sample) => {
                    if let Sample::Video { data, keyframe: true, .. } = &sample {
                        let (mut sps, mut pps) = (Vec::new(), Vec::new());
                        for nal in nal_units(data) {
                            match nal.first().map(|b| b & 0x1f) {
                                Some(7) => sps = nal.to_vec(),
                                Some(8) => pps = nal.to_vec(),
                                _ => {}
                            }
                        }
                        let _ = key_tx.send(Some(Keyframe { sample: sample.clone(), sps, pps }));
                    }
                    let _ = tx.send(sample);
                }
                None => break call.ended.borrow().clone().unwrap_or_else(|| "the call ended".into()),
            },
        }
    };
    drop(call);
    let _ = ended_tx.send(Some(reason));
    let mut s = live.inner.state.lock().expect("poisoned");
    if s.current.as_ref().is_some_and(|r| r.generation == generation) {
        s.current = None;
    }
}

/// A camera's live sessions as ADR 0060's frame feed: each stream (main and
/// sub alike: Ring sends one) opens a hold on the camera's one session.
#[derive(Clone)]
pub struct RingFeeds(pub LiveVideo);

#[async_trait]
impl FeedOpener for RingFeeds {
    async fn open(&self, _stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let sub = self.0.subscribe().await.map_err(|e| match e {
            DriverError::AuthFailed => FeedError::Refused,
            DriverError::Unsupported(m) => FeedError::Unsupported(m),
            DriverError::MakerCloud {
                error: MakerCloudError::Unreachable(m),
                ..
            } => FeedError::CloudDown(m),
            e => FeedError::Camera(e.to_string()),
        })?;
        let from90k = match &sub.keyframe.sample {
            Sample::Video { ts90k, .. } => *ts90k,
            Sample::Audio { .. } => 0,
        };
        Ok(Box::new(RingUnits {
            first: Some(sub.keyframe.sample.clone()),
            sub,
            from90k,
            waiting_keyframe: false,
            opus: None,
        }))
    }
}

/// One stream's units: the session's last keyframe, then what comes after
/// it. Ring's Opus (when its server picks Opus) becomes G.711, which the
/// media engine takes.
struct RingUnits {
    first: Option<Sample>,
    sub: Subscription,
    from90k: u64,
    waiting_keyframe: bool,
    opus: Option<OpusToAlaw>,
}

fn video(data: &[u8], keyframe: bool, ts90k: u64) -> Unit {
    Unit::Video {
        codec: VideoCodec::H264,
        data: Bytes::copy_from_slice(data),
        keyframe,
        ts_ms: ts90k / 90,
    }
}

#[async_trait]
impl UnitSource for RingUnits {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        if let Some(Sample::Video { data, keyframe, ts90k }) = self.first.take() {
            return Ok(video(&data, keyframe, ts90k));
        }
        loop {
            let ended = self.sub.ended.borrow().clone();
            if let Some(why) = ended {
                return Err(FeedError::Camera(why));
            }
            tokio::select! {
                r = self.sub.samples.recv() => match r {
                    Ok(Sample::Video { data, keyframe, ts90k }) => {
                        if ts90k <= self.from90k || (self.waiting_keyframe && !keyframe) {
                            continue;
                        }
                        self.waiting_keyframe = false;
                        return Ok(video(&data, keyframe, ts90k));
                    }
                    Ok(Sample::Audio { codec: AudioCodec::Pcmu, data, ts }) => {
                        return Ok(Unit::Audio {
                            format: AudioFormat::g711(camstead_cloudkeys::AudioCodec::Pcmu, 8000, 1),
                            data: Bytes::copy_from_slice(&data),
                            ts_ms: ts / 8,
                        });
                    }
                    Ok(Sample::Audio { codec: AudioCodec::Opus, data, ts }) => {
                        if self.opus.is_none() {
                            self.opus = OpusToAlaw::new(2).ok();
                        }
                        if let Some(alaw) = self.opus.as_mut().and_then(|c| c.convert(&data)) {
                            return Ok(Unit::Audio { format: OpusToAlaw::format(), data: alaw, ts_ms: ts / 48 });
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        debug!(skipped = n, "a Ring stream fell behind; waiting for a keyframe");
                        self.waiting_keyframe = true;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        return Err(FeedError::Camera("Ring's session ended".into()));
                    }
                },
                r = self.sub.ended.changed() => {
                    if r.is_err() {
                        return Err(FeedError::Camera("Ring's session ended".into()));
                    }
                }
            }
        }
    }
}
