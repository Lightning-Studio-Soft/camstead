//! One WebRTC session per Matter camera, shared by everyone who watches or
//! records it, ended a short while after the last one leaves (a camera
//! holds an encoder per session, and Matter's spec asks for at least
//! three at most).
//!
//! [`MatterFrames`] is the camera's frame source for the media engine (ADR
//! 0059): each connection the engine opens is one hold on the session;
//! main and sub share it (the session has one video stream). Its Opus
//! sound becomes G.711 A-law, which the engine takes.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_cloudkeys::sound::OpusToAlaw;
use camstead_core::api::StreamId;
use camstead_core::driver::{DriverError, StreamSource};
use camstead_core::frames::{FrameCodec, FrameError, FrameSource, MediaUnit, SoundCodec, SoundFormat};
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use tokio::sync::{broadcast, oneshot, watch};
use tokio::time::Instant;
use tracing::debug;

use crate::peer::{Call, Sample};

/// After a session that failed to start, how long before another.
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// Where a viewer starts: the session's last keyframe.
#[derive(Debug, Clone)]
pub struct Keyframe {
    pub data: Arc<[u8]>,
    pub ts90k: u64,
}

/// A viewer's (or a recording's) hold on the session.
pub struct Subscription {
    pub keyframe: Keyframe,
    pub samples: broadcast::Receiver<Sample>,
    pub ended: watch::Receiver<Option<String>>,
    _hold: Hold,
}

type Starter = Arc<dyn Fn() -> BoxFuture<'static, Result<Call, DriverError>> + Send + Sync>;
type Handles = (
    broadcast::Sender<Sample>,
    watch::Receiver<Option<Keyframe>>,
    watch::Receiver<Option<String>>,
);

/// A camera's live sessions.
#[derive(Clone)]
pub struct Live {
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
    tx: broadcast::Sender<Sample>,
    keyframe: watch::Receiver<Option<Keyframe>>,
    ended: watch::Receiver<Option<String>>,
    closed: watch::Receiver<bool>,
    _stop: oneshot::Sender<()>,
}

impl Live {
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

    /// Holds on the session now.
    pub fn users(&self) -> usize {
        self.inner.state.lock().expect("poisoned").users
    }

    /// Whether a session runs now.
    pub fn running(&self) -> bool {
        let s = self.inner.state.lock().expect("poisoned");
        s.current.as_ref().is_some_and(|r| r.ended.borrow().is_none())
    }

    /// Sessions started so far.
    pub fn sessions_started(&self) -> u64 {
        self.inner.state.lock().expect("poisoned").started
    }

    /// Ends the session now (the camera is being closed).
    pub fn stop(&self) {
        self.inner.state.lock().expect("poisoned").current = None;
    }

    /// Ends the session now and waits (`limit` at most) until the camera
    /// was told: before the hub leaves its fabric, which ends every session.
    pub async fn stop_and_wait(&self, limit: Duration) {
        let current = self.inner.state.lock().expect("poisoned").current.take();
        let Some(running) = current else { return };
        let mut closed = running.closed.clone();
        drop(running);
        let _ = tokio::time::timeout(limit, closed.wait_for(|c| *c)).await;
    }

    fn current(&self) -> Option<Handles> {
        let s = self.inner.state.lock().expect("poisoned");
        let r = s.current.as_ref().filter(|r| r.ended.borrow().is_none())?;
        Some((r.tx.clone(), r.keyframe.clone(), r.ended.clone()))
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
        let generation = {
            let mut s = self.inner.state.lock().expect("poisoned");
            s.generation += 1;
            s.started += 1;
            s.failed = None;
            s.current = Some(Running {
                generation: s.generation,
                tx: tx.clone(),
                keyframe: key_rx.clone(),
                ended: ended_rx.clone(),
                closed: call.closed.clone(),
                _stop: stop_tx,
            });
            s.generation
        };
        tokio::spawn(pump(self.clone(), generation, call, tx.clone(), key_tx, ended_tx, stop_rx));
        Ok((tx, key_rx, ended_rx))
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
                debug!(camera = %me.inner.label, "nobody watches; the camera's session ends");
            }
        });
    }

    /// Starts the camera's session, or joins the one running.
    pub async fn subscribe(&self) -> Result<Subscription, DriverError> {
        self.inner.state.lock().expect("poisoned").users += 1;
        let hold = Hold(self.clone());
        let (tx, mut keyframe, ended) = self.ensure_running().await?;
        let samples = tx.subscribe();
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
        .map_err(|_| DriverError::Offline("the camera sent no picture in time".into()))??;
        Ok(Subscription {
            keyframe: first,
            samples,
            ended,
            _hold: hold,
        })
    }
}

struct Hold(Live);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.release();
    }
}

async fn pump(
    live: Live,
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
                    if let Sample::Video { data, keyframe: true, ts90k } = &sample {
                        let _ = key_tx.send(Some(Keyframe { data: Arc::clone(data), ts90k: *ts90k }));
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

/// A camera's session as the media engine's frame source.
pub struct MatterFrames {
    live: Live,
}

impl MatterFrames {
    pub fn new(live: Live) -> Arc<Self> {
        Arc::new(Self { live })
    }

    /// The link `CameraDriver::stream_source` gives (`matter://host/main`):
    /// shown in logs, never dialled (the camera's own source wins).
    pub fn link(host: &str, stream: StreamId) -> StreamSource {
        StreamSource {
            url: format!("matter://{host}/{}", stream.as_str()),
            username: String::new(),
            password: String::new(),
        }
    }
}

/// A stream's state between units.
struct Units {
    sub: Subscription,
    first: Option<Keyframe>,
    from90k: u64,
    waiting_keyframe: bool,
    opus: Option<OpusToAlaw>,
}

fn video(data: &[u8], ts90k: u64) -> MediaUnit {
    MediaUnit::Video {
        codec: FrameCodec::H264,
        data: Bytes::copy_from_slice(data),
        ts90k,
    }
}

impl Units {
    async fn next(&mut self) -> Result<MediaUnit, FrameError> {
        if let Some(k) = self.first.take() {
            return Ok(video(&k.data, k.ts90k));
        }
        loop {
            if let Some(why) = self.sub.ended.borrow().clone() {
                return Err(FrameError::Failed(why));
            }
            tokio::select! {
                r = self.sub.samples.recv() => match r {
                    Ok(Sample::Video { data, keyframe, ts90k }) => {
                        if ts90k <= self.from90k || (self.waiting_keyframe && !keyframe) {
                            continue;
                        }
                        self.waiting_keyframe = false;
                        return Ok(video(&data, ts90k));
                    }
                    Ok(Sample::Audio { data, ts }) => {
                        // Opus counts at 48 kHz; the engine at 90 kHz.
                        let ts90k = ts.saturating_mul(15) / 8;
                        if ts90k < self.from90k {
                            continue;
                        }
                        if self.opus.is_none() {
                            self.opus = OpusToAlaw::new(2).ok();
                        }
                        if let Some(alaw) = self.opus.as_mut().and_then(|c| c.convert(&data)) {
                            let f = OpusToAlaw::format();
                            return Ok(MediaUnit::Audio {
                                format: SoundFormat { codec: SoundCodec::Pcma, rate: f.sample_rate, channels: f.channels, asc: Vec::new() },
                                data: alaw,
                                ts90k,
                            });
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        debug!(skipped = n, "a Matter stream fell behind; waiting for a keyframe");
                        self.waiting_keyframe = true;
                    }
                    Err(broadcast::error::RecvError::Closed) => return Err(FrameError::Failed("the camera's session ended".into())),
                },
                r = self.sub.ended.changed() => {
                    if r.is_err() {
                        return Err(FrameError::Failed("the camera's session ended".into()));
                    }
                }
            }
        }
    }
}

#[async_trait]
impl FrameSource for MatterFrames {
    fn scheme(&self) -> &str {
        "matter"
    }

    async fn open(
        &self,
        _stream: StreamId,
        _source: &StreamSource,
    ) -> Result<BoxStream<'static, Result<MediaUnit, FrameError>>, FrameError> {
        let sub = self.live.subscribe().await.map_err(|e| match e {
            DriverError::Unsupported(m) => FrameError::Unsupported(m),
            e => FrameError::Failed(e.to_string()),
        })?;
        let units = Units {
            first: Some(sub.keyframe.clone()),
            from90k: sub.keyframe.ts90k,
            sub,
            waiting_keyframe: false,
            opus: None,
        };
        Ok(Box::pin(futures::stream::unfold(Some(units), |u| async move {
            let mut u = u?;
            match u.next().await {
                Ok(unit) => Some((Ok(unit), Some(u))),
                Err(e) => Some((Err(e), None)),
            }
        })))
    }
}
