//! One maker session per camera, shared by its streams, for cameras whose
//! video comes through the maker's cloud (ADR 0061's rule; Arlo, ADR 0065,
//! and Blink, ADR 0066). A maker's live session costs the maker, wakes a
//! battery camera and counts against the account's limits, so every viewer
//! and recording of the camera (main and sub alike: the maker sends one
//! stream) holds the same one, and it ends a short while after the last
//! leaves.
//!
//! **Nothing starts while the owner hasn't said yes for the camera**
//! ([`SharedSession::set_allowed`]): [`FeedOpener::open`] refuses before the
//! starter is called, and turning it off ends a session in progress at once.
//!
//! The session is the camera's frame feed ([`FeedOpener`]): wrapped in
//! [`crate::FeedFrames`], the media engine opens one hold per connection of
//! a stream. Each hold starts at the session's last keyframe.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use camstead_core::api::StreamId;
use futures::future::BoxFuture;
use tokio::sync::{broadcast, oneshot, watch};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::feed::{FeedError, FeedOpener, Unit, UnitSource};

/// A maker's live stream, once started: its units, and how it's ended.
#[async_trait]
pub trait MakerStream: Send {
    /// The next unit; an error ends the session.
    async fn next(&mut self) -> Result<Unit, FeedError>;

    /// Tells the maker the session is over (Arlo's `stopStream`, Blink's
    /// command marked done) and closes the connection. Called once, however
    /// the session ended.
    async fn end(self: Box<Self>);
}

/// Starts the camera's session with the maker.
pub type Starter = Arc<dyn Fn() -> BoxFuture<'static, Result<Box<dyn MakerStream>, FeedError>> + Send + Sync>;

/// How long things may take.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How long a session outlives its last viewer.
    pub linger: Duration,
    /// How long the first keyframe may take after the start (a battery
    /// camera wakes first).
    pub first_frame: Duration,
    /// After a failed start, how long before another is asked of the maker.
    pub retry_after: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            linger: Duration::from_secs(10),
            first_frame: Duration::from_secs(20),
            retry_after: Duration::from_secs(10),
        }
    }
}

/// A camera's live sessions with its maker.
#[derive(Clone)]
pub struct SharedSession {
    inner: Arc<Inner>,
}

struct Inner {
    label: String,
    /// The maker's name, for the refusal while it's off.
    maker: String,
    start: Starter,
    allowed: AtomicBool,
    timing: Timing,
    state: Mutex<State>,
    turn: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct State {
    users: usize,
    current: Option<Running>,
    failed: Option<(Instant, FeedError)>,
    generation: u64,
    started: u64,
}

#[derive(Clone)]
struct Handles {
    tx: broadcast::Sender<Unit>,
    keyframe: watch::Receiver<Option<Unit>>,
    ended: watch::Receiver<Option<String>>,
}

struct Running {
    generation: u64,
    handles: Handles,
    _stop: oneshot::Sender<()>,
}

/// What a camera's feed answers while video through its maker is off.
pub fn off(maker: &str) -> FeedError {
    FeedError::Unsupported(format!("video through {maker} is off for this camera"))
}

impl SharedSession {
    /// `label`: the camera, for the log; `maker`: `Arlo`, `Blink`.
    pub fn new(
        label: impl Into<String>,
        maker: impl Into<String>,
        timing: Timing,
        start: impl Fn() -> BoxFuture<'static, Result<Box<dyn MakerStream>, FeedError>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                label: label.into(),
                maker: maker.into(),
                start: Arc::new(start),
                allowed: AtomicBool::new(false),
                timing,
                state: Mutex::new(State::default()),
                turn: tokio::sync::Mutex::new(()),
            }),
        }
    }

    /// Whether the owner lets this camera's video come through its maker.
    /// Turning it off ends the session in progress.
    pub fn set_allowed(&self, on: bool) {
        let was = self.inner.allowed.swap(on, Ordering::SeqCst);
        if was && !on {
            let mut s = self.inner.state.lock().expect("poisoned");
            if s.current.take().is_some() {
                info!(camera = %self.inner.label, "video through {} turned off; the session ends", self.inner.maker);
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
        self.current().is_some()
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

    async fn ensure_running(&self) -> Result<Handles, FeedError> {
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
            return Err(why);
        }
        if !self.allowed() {
            return Err(off(&self.inner.maker));
        }
        info!(camera = %self.inner.label, "starting live view through {}'s cloud", self.inner.maker);
        let stream = match (self.inner.start)().await {
            Ok(s) => s,
            Err(e) => {
                self.inner.state.lock().expect("poisoned").failed = Some((Instant::now() + self.inner.timing.retry_after, e.clone()));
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
            // Turned off while the maker's session was starting: it ends here
            // (checked under the lock `set_allowed` takes after its swap).
            if self.allowed() {
                s.generation += 1;
                s.started += 1;
                s.failed = None;
                s.current = Some(Running {
                    generation: s.generation,
                    handles: handles.clone(),
                    _stop: stop_tx,
                });
                Some(s.generation)
            } else {
                None
            }
        };
        let Some(generation) = generation else {
            stream.end().await;
            return Err(off(&self.inner.maker));
        };
        tokio::spawn(pump(self.clone(), generation, stream, tx, key_tx, ended_tx, stop_rx));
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
            tokio::time::sleep(me.inner.timing.linger).await;
            let mut s = me.inner.state.lock().expect("poisoned");
            if s.users == 0 && s.generation == generation && s.current.take().is_some() {
                debug!(camera = %me.inner.label, "nobody watches; {}'s session ends", me.inner.maker);
            }
        });
    }

    /// One more hold on the session, once it has a picture: where to start.
    async fn join(&self) -> Result<(Handles, Unit, Hold), FeedError> {
        if !self.allowed() {
            return Err(off(&self.inner.maker));
        }
        self.inner.state.lock().expect("poisoned").users += 1;
        let hold = Hold(self.clone());
        let handles = self.ensure_running().await?;
        let mut keyframe = handles.keyframe.clone();
        let ended = handles.ended.clone();
        let first = tokio::time::timeout(self.inner.timing.first_frame, async {
            loop {
                if let Some(k) = keyframe.borrow_and_update().clone() {
                    return Ok(k);
                }
                if let Some(why) = ended.borrow().clone() {
                    return Err(FeedError::Camera(why));
                }
                let mut e = ended.clone();
                tokio::select! {
                    r = keyframe.changed() => if r.is_err() { return Err(FeedError::Camera("the session ended".into())) },
                    _ = e.changed() => {}
                }
            }
        })
        .await
        .map_err(|_| FeedError::Camera(format!("{} sent no picture in time", self.inner.maker)))??;
        Ok((handles, first, hold))
    }
}

/// Holds the session while it lives.
struct Hold(SharedSession);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// Moves the maker's units out to the holders; keeps the last keyframe;
/// ends when the maker's stream does or the session is dropped, and tells
/// the maker.
async fn pump(
    session: SharedSession,
    generation: u64,
    mut stream: Box<dyn MakerStream>,
    tx: broadcast::Sender<Unit>,
    key_tx: watch::Sender<Option<Unit>>,
    ended_tx: watch::Sender<Option<String>>,
    mut stop: oneshot::Receiver<()>,
) {
    let reason = loop {
        tokio::select! {
            _ = &mut stop => break "nobody watches".to_string(),
            u = stream.next() => match u {
                Ok(unit) => {
                    if let Unit::Video { keyframe: true, .. } = &unit {
                        let _ = key_tx.send(Some(unit.clone()));
                    }
                    let _ = tx.send(unit);
                }
                Err(e) => break e.to_string(),
            },
        }
    };
    debug!(camera = %session.inner.label, "{}'s session ends: {reason}", session.inner.maker);
    let _ = ended_tx.send(Some(reason));
    {
        let mut s = session.inner.state.lock().expect("poisoned");
        if s.current.as_ref().is_some_and(|r| r.generation == generation) {
            s.current = None;
        }
    }
    stream.end().await;
}

#[async_trait]
impl FeedOpener for SharedSession {
    async fn open(&self, _stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError> {
        let (handles, first, hold) = self.join().await?;
        let from_ms = match &first {
            Unit::Video { ts_ms, .. } => *ts_ms,
            Unit::Audio { .. } => 0,
        };
        Ok(Box::new(Units {
            first: Some(first),
            rx: handles.tx.subscribe(),
            ended: handles.ended,
            from_ms,
            waiting_keyframe: false,
            _hold: hold,
        }))
    }
}

/// One hold's units: the session's last keyframe, then what comes after.
struct Units {
    first: Option<Unit>,
    rx: broadcast::Receiver<Unit>,
    ended: watch::Receiver<Option<String>>,
    from_ms: u64,
    waiting_keyframe: bool,
    _hold: Hold,
}

#[async_trait]
impl UnitSource for Units {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        if let Some(u) = self.first.take() {
            return Ok(u);
        }
        loop {
            if let Some(why) = self.ended.borrow().clone() {
                return Err(FeedError::Camera(why));
            }
            tokio::select! {
                r = self.rx.recv() => match r {
                    Ok(unit) => {
                        let (ts, keyframe) = match &unit {
                            Unit::Video { ts_ms, keyframe, .. } => (*ts_ms, *keyframe),
                            Unit::Audio { ts_ms, .. } => (*ts_ms, false),
                        };
                        let video = matches!(unit, Unit::Video { .. });
                        if ts < self.from_ms || (video && ts == self.from_ms) {
                            continue;
                        }
                        if self.waiting_keyframe {
                            if !keyframe {
                                continue;
                            }
                            self.waiting_keyframe = false;
                        }
                        return Ok(unit);
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        debug!(skipped = n, "a maker's stream fell behind; waiting for a keyframe");
                        self.waiting_keyframe = true;
                    }
                    Err(broadcast::error::RecvError::Closed) => return Err(FeedError::Camera("the session ended".into())),
                },
                r = self.ended.changed() => {
                    if r.is_err() {
                        return Err(FeedError::Camera("the session ended".into()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::VideoCodec;
    use bytes::Bytes;
    use std::sync::atomic::AtomicU32;

    /// A maker stream of a keyframe every 10 pictures, 10 a second.
    struct Pattern {
        n: u64,
        ended: Arc<AtomicU32>,
    }

    #[async_trait]
    impl MakerStream for Pattern {
        async fn next(&mut self) -> Result<Unit, FeedError> {
            tokio::time::sleep(Duration::from_millis(100)).await;
            self.n += 1;
            let keyframe = self.n % 10 == 1;
            Ok(Unit::Video {
                codec: VideoCodec::H264,
                data: Bytes::from_static(&[0, 0, 0, 1, 0x65]),
                keyframe,
                ts_ms: self.n * 100,
            })
        }

        async fn end(self: Box<Self>) {
            self.ended.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn session(started: Arc<AtomicU32>, ended: Arc<AtomicU32>) -> SharedSession {
        let timing = Timing {
            linger: Duration::from_secs(2),
            first_frame: Duration::from_secs(5),
            retry_after: Duration::from_secs(10),
        };
        SharedSession::new("cam", "Maker", timing, move || {
            started.fetch_add(1, Ordering::SeqCst);
            let ended = Arc::clone(&ended);
            Box::pin(async move { Ok(Box::new(Pattern { n: 0, ended }) as Box<dyn MakerStream>) })
        })
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_starts_until_allowed_then_one_session_for_every_holder() {
        let (started, ended) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let s = session(Arc::clone(&started), Arc::clone(&ended));
        let e = s.open(StreamId::Main).await.err().unwrap();
        assert_eq!(e, off("Maker"));
        assert_eq!(started.load(Ordering::SeqCst), 0, "nothing asked of the maker");
        s.set_allowed(true);
        let mut main = s.open(StreamId::Main).await.unwrap();
        let mut sub = s.open(StreamId::Sub).await.unwrap();
        assert_eq!(started.load(Ordering::SeqCst), 1, "main and sub share it");
        for src in [&mut main, &mut sub] {
            let Unit::Video { keyframe, .. } = src.next().await.unwrap() else {
                panic!()
            };
            assert!(keyframe, "each hold starts at a keyframe");
        }
        let Unit::Video { ts_ms, .. } = main.next().await.unwrap() else {
            panic!()
        };
        assert!(ts_ms > 100);
        assert_eq!(s.users(), 2);
        drop(main);
        drop(sub);
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(!s.running(), "ended after the linger");
        tokio::task::yield_now().await;
        assert_eq!(ended.load(Ordering::SeqCst), 1, "the maker told");
    }

    #[tokio::test(start_paused = true)]
    async fn off_again_ends_it_at_once() {
        let (started, ended) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let s = session(Arc::clone(&started), Arc::clone(&ended));
        s.set_allowed(true);
        let mut main = s.open(StreamId::Main).await.unwrap();
        main.next().await.unwrap();
        s.set_allowed(false);
        let mut ok = 0;
        while main.next().await.is_ok() {
            ok += 1;
            assert!(ok < 5, "the session went on");
        }
        tokio::task::yield_now().await;
        assert_eq!(ended.load(Ordering::SeqCst), 1);
        assert_eq!(s.open(StreamId::Main).await.err(), Some(off("Maker")));
        assert_eq!(started.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_start_waits_before_the_next() {
        let calls = Arc::new(AtomicU32::new(0));
        let c = Arc::clone(&calls);
        let s = SharedSession::new("cam", "Maker", Timing::default(), move || {
            c.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Err(FeedError::CloudDown("503".into())) })
        });
        s.set_allowed(true);
        assert!(s.open(StreamId::Main).await.is_err());
        assert!(s.open(StreamId::Main).await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 1, "held after a failure");
        tokio::time::sleep(Timing::default().retry_after + Duration::from_millis(10)).await;
        assert!(s.open(StreamId::Main).await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
