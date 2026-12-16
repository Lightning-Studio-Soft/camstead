//! One live stream from Home Assistant per camera, shared by everyone who
//! watches or records it (main and sub alike: Home Assistant sends one),
//! and closed a short while after the last one leaves. The same shape as
//! Google Nest's (`camstead-nest`'s `live.rs`), without its opt-in: Home
//! Assistant is the owner's own server on the home network.
//!
//! [`HaFeeds`] hands the stream to the hub as ADR 0060's feeds
//! (`camstead_cloudkeys::FeedOpener`): access units and sound from the
//! last keyframe on, which `camstead_cloudkeys::FeedFrames` gives the media
//! engine as the camera's frame source (ADR 0059). Opus becomes G.711
//! A-law; G.711 goes as it came.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::sound::OpusToAlaw;
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, FeedOpener, Unit, UnitSource, VideoCodec};
use camstead_core::api::StreamId;
use camstead_core::driver::DriverError;
use futures::future::BoxFuture;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::Instant;
use tracing::{debug, info};

/// What a stream's sound is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Opus { channels: u8 },
    Pcma,
    Pcmu,
}

/// One sample of a live stream.
#[derive(Debug, Clone)]
pub enum Sample {
    /// One access unit, Annex B; a keyframe carries its parameter sets
    /// first. `ts90k` counts from the stream's first picture.
    Video {
        codec: VideoCodec,
        data: Arc<[u8]>,
        keyframe: bool,
        ts90k: u64,
    },
    /// One sound packet as it came; `ts_ms` from the stream's first sound.
    Audio { sound: Sound, data: Arc<[u8]>, ts_ms: u64 },
}

/// A stream in progress: its samples until it ends. Dropping it closes the
/// WebRTC session.
pub struct Call {
    pub samples: mpsc::Receiver<Sample>,
    pub ended: watch::Receiver<Option<String>>,
    pub stop: oneshot::Sender<()>,
}

/// A viewer's (or a recording's) hold on the stream.
pub struct Subscription {
    pub keyframe: Sample,
    pub samples: broadcast::Receiver<Sample>,
    pub ended: watch::Receiver<Option<String>>,
    _hold: Hold,
}

#[derive(Clone)]
struct Handles {
    tx: broadcast::Sender<Sample>,
    keyframe: watch::Receiver<Option<Sample>>,
    ended: watch::Receiver<Option<String>>,
}

type Starter = Arc<dyn Fn() -> BoxFuture<'static, Result<Call, DriverError>> + Send + Sync>;

/// A camera's live stream.
#[derive(Clone)]
pub struct LiveVideo {
    inner: Arc<Inner>,
}

struct Inner {
    label: String,
    start: Starter,
    linger: Duration,
    first_frame: Duration,
    state: Mutex<State>,
    turn: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct State {
    users: usize,
    current: Option<Running>,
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
const RETRY_AFTER: Duration = Duration::from_secs(5);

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
                linger,
                first_frame,
                state: Mutex::new(State::default()),
                turn: tokio::sync::Mutex::new(()),
            }),
        }
    }

    pub fn users(&self) -> usize {
        self.inner.state.lock().expect("poisoned").users
    }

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
        info!(camera = %self.inner.label, "starting live view through Home Assistant");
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
                debug!(camera = %me.inner.label, "nobody watches; the WebRTC session closes");
            }
        });
    }

    /// Starts the camera's live stream, or joins the one running.
    pub async fn subscribe(&self) -> Result<Subscription, DriverError> {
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
        .map_err(|_| DriverError::Offline("Home Assistant sent no picture in time".into()))??;
        Ok(Subscription {
            keyframe: first,
            samples: handles.tx.subscribe(),
            ended: handles.ended,
            _hold: hold,
        })
    }
}

struct Hold(LiveVideo);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.release();
    }
}

async fn pump(
    live: LiveVideo,
    generation: u64,
    mut call: Call,
    tx: broadcast::Sender<Sample>,
    key_tx: watch::Sender<Option<Sample>>,
    ended_tx: watch::Sender<Option<String>>,
    mut stop: oneshot::Receiver<()>,
) {
    let reason = loop {
        tokio::select! {
            _ = &mut stop => break "nobody watches".to_string(),
            s = call.samples.recv() => match s {
                Some(sample) => {
                    if let Sample::Video { keyframe: true, .. } = &sample {
                        let _ = key_tx.send(Some(sample.clone()));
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

/// A camera's live stream as ADR 0060's frame feed.
#[derive(Clone)]
pub struct HaFeeds(pub LiveVideo);

#[async_trait]
impl FeedOpener for HaFeeds {
    async fn open(&self, _stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let sub = self.0.subscribe().await.map_err(|e| match e {
            DriverError::AuthFailed => FeedError::Refused,
            DriverError::Unsupported(m) => FeedError::Unsupported(m),
            e => FeedError::Camera(e.to_string()),
        })?;
        let from90k = match &sub.keyframe {
            Sample::Video { ts90k, .. } => *ts90k,
            Sample::Audio { .. } => 0,
        };
        Ok(Box::new(HaUnits {
            first: Some(sub.keyframe.clone()),
            sub,
            from90k,
            waiting_keyframe: false,
            opus: None,
        }))
    }
}

struct HaUnits {
    first: Option<Sample>,
    sub: Subscription,
    from90k: u64,
    waiting_keyframe: bool,
    opus: Option<OpusToAlaw>,
}

fn video(codec: VideoCodec, data: &[u8], keyframe: bool, ts90k: u64) -> Unit {
    Unit::Video {
        codec,
        data: Bytes::copy_from_slice(data),
        keyframe,
        ts_ms: ts90k / 90,
    }
}

#[async_trait]
impl UnitSource for HaUnits {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        if let Some(Sample::Video {
            codec,
            data,
            keyframe,
            ts90k,
        }) = self.first.take()
        {
            return Ok(video(codec, &data, keyframe, ts90k));
        }
        loop {
            let ended = self.sub.ended.borrow().clone();
            if let Some(why) = ended {
                return Err(FeedError::Camera(why));
            }
            tokio::select! {
                r = self.sub.samples.recv() => match r {
                    Ok(Sample::Video { codec, data, keyframe, ts90k }) => {
                        if ts90k <= self.from90k || (self.waiting_keyframe && !keyframe) {
                            continue;
                        }
                        self.waiting_keyframe = false;
                        return Ok(video(codec, &data, keyframe, ts90k));
                    }
                    Ok(Sample::Audio { sound: Sound::Pcma, data, ts_ms }) => {
                        return Ok(Unit::Audio { format: AudioFormat::g711(AudioCodec::Pcma, 8000, 1), data: Bytes::copy_from_slice(&data), ts_ms });
                    }
                    Ok(Sample::Audio { sound: Sound::Pcmu, data, ts_ms }) => {
                        return Ok(Unit::Audio { format: AudioFormat::g711(AudioCodec::Pcmu, 8000, 1), data: Bytes::copy_from_slice(&data), ts_ms });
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
                        debug!(skipped = n, "a Home Assistant stream fell behind; waiting for a keyframe");
                        self.waiting_keyframe = true;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        return Err(FeedError::Camera("Home Assistant's stream ended".into()));
                    }
                },
                r = self.sub.ended.changed() => {
                    if r.is_err() {
                        return Err(FeedError::Camera("Home Assistant's stream ended".into()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_stream_for_every_viewer_closed_after_the_last() {
        let (sample_tx, sample_rx) = mpsc::channel(16);
        let slot = Arc::new(Mutex::new(Some(sample_rx)));
        let live = LiveVideo::new("t", Duration::from_millis(30), Duration::from_secs(2), move || {
            let rx = slot.lock().unwrap().take();
            Box::pin(async move {
                let (_ended_tx, ended) = watch::channel(None);
                let (stop, _stop_rx) = oneshot::channel();
                Ok(Call {
                    samples: rx.ok_or_else(|| DriverError::Other("once".into()))?,
                    ended,
                    stop,
                })
            })
        });
        let key = Sample::Video {
            codec: VideoCodec::H264,
            data: Arc::from(&[0u8, 0, 0, 1, 0x65][..]),
            keyframe: true,
            ts90k: 0,
        };
        sample_tx.send(key).await.unwrap();
        let a = live.subscribe().await.unwrap();
        let b = live.subscribe().await.unwrap();
        assert_eq!((live.streams_started(), live.users()), (1, 2));
        assert!(matches!(a.keyframe, Sample::Video { keyframe: true, .. }));
        drop((a, b));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!live.running(), "closed after the last viewer");
    }
}
