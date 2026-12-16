//! One live stream from Google per camera, shared by everyone who watches
//! or records it, and stopped a short while after the last one leaves
//! (Google counts every stream, and a battery camera drains while one
//! runs). The same shape as Ring's (ADR 0061); here without talk, which
//! the SDM API doesn't have.
//!
//! [`NestFeeds`] hands those streams to the hub the way ADR 0060's cameras
//! do (`camstead_cloudkeys::FeedOpener`): H.264 access units and sound as
//! units from the last keyframe on, which `camstead_cloudkeys::FeedFrames`
//! gives the media engine as the camera's frame source (ADR 0059).
//!
//! **Nothing starts while video through Google is off** for the camera
//! ([`LiveVideo::set_allowed`]): `subscribe` refuses, and turning it off
//! ends a stream in progress at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::sound::OpusToAlaw;
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, FeedOpener, Unit, UnitSource, VideoCodec};
use camstead_core::api::StreamId;
use camstead_core::driver::{DriverError, MakerCloudError};
use futures::future::BoxFuture;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::Instant;
use tracing::{debug, info};

/// What a stream's sound is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sound {
    /// Opus at 48 kHz (WebRTC cameras).
    Opus { channels: u8 },
    /// AAC-LC, raw access units (RTSP cameras), with its AudioSpecificConfig.
    Aac { rate: u32, channels: u8, asc: Arc<[u8]> },
}

/// One sample of a live stream.
#[derive(Debug, Clone)]
pub enum Sample {
    /// One H.264 access unit, Annex B. A keyframe carries its SPS and PPS
    /// first. `ts90k` counts from the stream's first picture.
    Video { data: Arc<[u8]>, keyframe: bool, ts90k: u64 },
    /// One sound packet as Google sent it; `ts` in milliseconds from the
    /// stream's first sound.
    Audio { sound: Sound, data: Arc<[u8]>, ts_ms: u64 },
}

/// A stream in progress: its samples until it ends. Dropping it stops it
/// (Google's stream is stopped).
pub struct Call {
    pub samples: mpsc::Receiver<Sample>,
    /// Why it ended, once it has.
    pub ended: watch::Receiver<Option<String>>,
    pub stop: oneshot::Sender<()>,
}

/// The last keyframe and its parameter sets, as a viewer starts from them.
#[derive(Debug, Clone)]
pub struct Keyframe {
    pub sample: Sample,
}

/// A viewer's (or a recording's) hold on the stream.
pub struct Subscription {
    /// Where to start: the stream's last keyframe.
    pub keyframe: Keyframe,
    pub samples: broadcast::Receiver<Sample>,
    /// Why the stream ended, once it has.
    pub ended: watch::Receiver<Option<String>>,
    _hold: Hold,
}

#[derive(Clone)]
struct Handles {
    tx: broadcast::Sender<Sample>,
    keyframe: watch::Receiver<Option<Keyframe>>,
    ended: watch::Receiver<Option<String>>,
}

type Starter = Arc<dyn Fn() -> BoxFuture<'static, Result<Call, DriverError>> + Send + Sync>;

/// A camera's live streams.
#[derive(Clone)]
pub struct LiveVideo {
    inner: Arc<Inner>,
}

struct Inner {
    label: String,
    start: Starter,
    allowed: AtomicBool,
    /// How long a stream outlives its last viewer.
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
    /// A stream that failed to start isn't tried again before this.
    failed: Option<(Instant, String)>,
    generation: u64,
    started: u64,
}

struct Running {
    generation: u64,
    handles: Handles,
    _stop: oneshot::Sender<()>,
}

/// After a failed start, how long before another (Google's quota is per
/// minute: a camera that keeps failing mustn't spend it).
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

    /// Whether the owner lets this camera's video come through Google.
    /// Turning it off ends the stream in progress.
    pub fn set_allowed(&self, on: bool) {
        let was = self.inner.allowed.swap(on, Ordering::SeqCst);
        if was && !on {
            let mut s = self.inner.state.lock().expect("poisoned");
            if s.current.take().is_some() {
                info!(camera = %self.inner.label, "video through Google turned off; the stream stops");
            }
            s.failed = None;
        }
    }

    pub fn allowed(&self) -> bool {
        self.inner.allowed.load(Ordering::SeqCst)
    }

    /// Viewers and recordings holding the stream now.
    pub fn users(&self) -> usize {
        self.inner.state.lock().expect("poisoned").users
    }

    /// Whether a stream runs now.
    pub fn running(&self) -> bool {
        let s = self.inner.state.lock().expect("poisoned");
        s.current.as_ref().is_some_and(|r| r.handles.ended.borrow().is_none())
    }

    /// Streams started so far.
    pub fn streams_started(&self) -> u64 {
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
        info!(camera = %self.inner.label, "starting live view through Google's cloud");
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
        };
        let generation = {
            let mut s = self.inner.state.lock().expect("poisoned");
            // Turned off while Google's stream was starting: it stops here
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
                debug!(camera = %me.inner.label, "nobody watches; Google's stream stops");
            }
        });
    }

    /// Starts the camera's live stream, or joins the one running; samples
    /// come until the subscription is dropped or [`Subscription::ended`]
    /// says why it stopped.
    pub async fn subscribe(&self) -> Result<Subscription, DriverError> {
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
                    r = keyframe.changed() => if r.is_err() { return Err(DriverError::Offline("the stream ended".into())) },
                    _ = e.changed() => {}
                }
            }
        })
        .await
        .map_err(|_| DriverError::Offline("Google sent no picture in time".into()))??;
        Ok(Subscription {
            keyframe: first,
            samples: handles.tx.subscribe(),
            ended: handles.ended,
            _hold: hold,
        })
    }
}

pub(crate) fn off() -> DriverError {
    DriverError::Unsupported("video through Google is off for this camera".into())
}

/// Holds the stream while it lives.
struct Hold(LiveVideo);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// Moves the call's samples out to the subscribers; keeps the last
/// keyframe; ends when the call does or the stream is dropped.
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
                    if let Sample::Video { keyframe: true, .. } = &sample {
                        let _ = key_tx.send(Some(Keyframe { sample: sample.clone() }));
                    }
                    let _ = tx.send(sample);
                }
                None => break call.ended.borrow().clone().unwrap_or_else(|| "the stream ended".into()),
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

/// A camera's live streams as ADR 0060's frame feed: each stream (main and
/// sub alike: Google sends one) opens a hold on the camera's one stream.
#[derive(Clone)]
pub struct NestFeeds(pub LiveVideo);

#[async_trait]
impl FeedOpener for NestFeeds {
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
        Ok(Box::new(NestUnits {
            first: Some(sub.keyframe.sample.clone()),
            sub,
            from90k,
            waiting_keyframe: false,
            opus: None,
        }))
    }
}

/// One stream's units: the stream's last keyframe, then what comes after
/// it. Opus (WebRTC cameras) becomes G.711, which the media engine takes;
/// AAC (RTSP cameras) goes as it came.
struct NestUnits {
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
impl UnitSource for NestUnits {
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
                    Ok(Sample::Audio { sound: Sound::Aac { rate, channels, asc }, data, ts_ms }) => {
                        let format = AudioFormat { codec: AudioCodec::Aac, sample_rate: rate, channels, asc: asc.to_vec() };
                        return Ok(Unit::Audio { format, data: Bytes::copy_from_slice(&data), ts_ms });
                    }
                    Ok(Sample::Audio { sound: Sound::Opus { channels }, data, ts_ms }) => {
                        if self.opus.is_none() {
                            self.opus = OpusToAlaw::new(channels).ok();
                        }
                        if let Some(alaw) = self.opus.as_mut().and_then(|c| c.convert(&data)) {
                            return Ok(Unit::Audio { format: OpusToAlaw::format(), data: alaw, ts_ms });
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        debug!(skipped = n, "a Nest stream fell behind; waiting for a keyframe");
                        self.waiting_keyframe = true;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        return Err(FeedError::Camera("Google's stream ended".into()));
                    }
                },
                r = self.sub.ended.changed() => {
                    if r.is_err() {
                        return Err(FeedError::Camera("Google's stream ended".into()));
                    }
                }
            }
        }
    }
}

/// The NAL units of an Annex B access unit (start codes removed).
pub fn nal_units(au: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= au.len() {
        if au[i] == 0 && au[i + 1] == 0 && au[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&s| {
            let mut e = s - 3;
            while e > 0 && au[e - 1] == 0 {
                e -= 1;
            }
            e
        })
        .chain(std::iter::once(au.len()))
        .collect();
    starts.into_iter().zip(ends).filter(|(s, e)| s < e).map(move |(s, e)| &au[s..e])
}

/// Keeps a stream's SPS and PPS and puts them before a keyframe that came
/// without them: whether an access unit is one a decoder can start from.
#[derive(Default)]
pub struct Params {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

impl Params {
    /// The access unit, with the stream's SPS and PPS before an IDR that
    /// came without them; and whether it's a keyframe.
    pub fn with_params(&mut self, au: &Arc<[u8]>) -> (Arc<[u8]>, bool) {
        let mut idr = false;
        let mut has_sps = false;
        let mut has_pps = false;
        for nal in nal_units(au) {
            match nal.first().map(|b| b & 0x1f) {
                Some(5) => idr = true,
                Some(7) => {
                    has_sps = true;
                    self.sps = Some(nal.to_vec());
                }
                Some(8) => {
                    has_pps = true;
                    self.pps = Some(nal.to_vec());
                }
                _ => {}
            }
        }
        if !idr || (has_sps && has_pps) {
            return (Arc::clone(au), idr && has_sps && has_pps);
        }
        let (Some(sps), Some(pps)) = (&self.sps, &self.pps) else {
            return (Arc::clone(au), false);
        };
        let mut out = Vec::with_capacity(au.len() + sps.len() + pps.len() + 8);
        for p in [sps, pps] {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(p);
        }
        out.extend_from_slice(au);
        (out.into(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nal_units_split_on_both_start_codes() {
        let au = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 9, 9];
        let nals: Vec<&[u8]> = nal_units(&au).collect();
        assert_eq!(nals, [&[0x67, 1, 2][..], &[0x68, 3][..], &[0x65, 9, 9][..]]);
    }

    #[test]
    fn a_keyframe_without_its_parameter_sets_gets_them() {
        let mut p = Params::default();
        let first: Arc<[u8]> = vec![0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3].into();
        assert!(p.with_params(&first).1);
        let bare: Arc<[u8]> = vec![0, 0, 0, 1, 0x65, 4].into();
        let (with, key) = p.with_params(&bare);
        assert!(key);
        let kinds: Vec<u8> = nal_units(&with).map(|n| n[0] & 0x1f).collect();
        assert_eq!(kinds, [7, 8, 5]);
        let delta: Arc<[u8]> = vec![0, 0, 0, 1, 0x41, 5].into();
        assert!(!p.with_params(&delta).1);
    }

    #[tokio::test]
    async fn nothing_starts_while_off() {
        let live = LiveVideo::new("t", Duration::from_millis(10), Duration::from_secs(1), || {
            Box::pin(async { Err(DriverError::Other("never".into())) })
        });
        assert!(matches!(live.subscribe().await, Err(DriverError::Unsupported(_))));
        assert_eq!((live.streams_started(), live.users()), (0, 0));
    }
}
