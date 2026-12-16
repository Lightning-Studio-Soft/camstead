//! Pan and tilt for one camera. A camera keeps turning until it's told to
//! stop, so the hub makes sure it always is:
//!
//! - commands reach the camera one at a time, in the order they arrive (a
//!   stop can't overtake the move it ends);
//! - a move nobody renews for [`AUTO_STOP`] is stopped, whatever happened to
//!   the phone or the network;
//! - a renewed move in the same direction only extends that deadline, so a
//!   held joystick doesn't flood the camera;
//! - a stop that fails is tried again, and where the camera reports its
//!   position the hub checks that it really stopped.

use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{PtzDirection, PtzRequest};
use camstead_core::driver::{CameraDriver, DriverError};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::{debug, info, warn};

/// A move nobody renews for this long is stopped (the app renews every
/// second while the joystick is held).
pub const AUTO_STOP: Duration = Duration::from_secs(2);
/// A failed stop is tried this many times, this far apart.
const STOP_ATTEMPTS: u32 = 3;
const STOP_RETRY: Duration = Duration::from_millis(300);
/// After that, the hub keeps trying on a timer, this many more rounds.
const STOP_ROUNDS: u32 = 10;
/// After a stop, the position is read again this much later; if it moved,
/// the camera is stopped again (at most [`VERIFY_ATTEMPTS`] times).
const SETTLE: Duration = Duration::from_millis(700);
const VERIFY_ATTEMPTS: u32 = 3;
/// The camera's motion detection sees its own panning: plain motion that
/// starts while it turns, or this soon after, isn't an event.
pub const MOTION_QUIET: Duration = Duration::from_secs(3);

type Reply = oneshot::Sender<Result<(), DriverError>>;

/// The handle the camera entry keeps; dropping it ends the task.
pub struct Ptz {
    tx: mpsc::UnboundedSender<(PtzRequest, Reply)>,
    /// Whether it's turning, and when it was last told anything.
    activity: Arc<std::sync::Mutex<(bool, Option<Instant>)>>,
}

impl Ptz {
    pub fn spawn(driver: Arc<dyn CameraDriver>, camera: String) -> (Self, JoinHandle<()>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let activity = Arc::new(std::sync::Mutex::new((false, None)));
        let task = tokio::spawn(run(driver, camera, rx, Arc::clone(&activity)));
        (Self { tx, activity }, task)
    }

    /// Turning now, or within [`MOTION_QUIET`] of its last command.
    pub fn turned_recently(&self) -> bool {
        let (moving, last) = *self.activity.lock().expect("poisoned");
        moving || last.is_some_and(|t| t.elapsed() < MOTION_QUIET)
    }

    /// Queue a command and wait until the camera took it.
    pub async fn send(&self, req: PtzRequest) -> Result<(), DriverError> {
        let (tx, rx) = oneshot::channel();
        self.tx.send((req, tx)).map_err(|_| DriverError::Offline("camera removed".into()))?;
        rx.await.map_err(|_| DriverError::Offline("camera removed".into()))?
    }
}

/// The position right after a stop, when to look again, and how many more
/// times to stop a camera that kept turning.
#[derive(Clone, Copy)]
struct Verify {
    before: (i64, i64),
    at: Instant,
    left: u32,
}

#[derive(Default)]
struct State {
    /// The direction the camera was last told to turn (until a stop).
    moving: Option<PtzDirection>,
    /// When to stop a move nobody renewed.
    deadline: Option<Instant>,
    /// After a stop: check it really stopped.
    verify: Option<Verify>,
    /// Failed stop rounds in a row (the camera may still be turning).
    stop_failures: u32,
}

async fn run(
    driver: Arc<dyn CameraDriver>,
    camera: String,
    mut rx: mpsc::UnboundedReceiver<(PtzRequest, Reply)>,
    activity: Arc<std::sync::Mutex<(bool, Option<Instant>)>>,
) {
    let mut st = State::default();
    loop {
        let wake = match (st.deadline, st.verify.map(|v| v.at)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // Commands first: a renewal queued behind a slow camera call must win
        // over a deadline that passed meanwhile.
        let cmd = tokio::select! {
            biased;
            cmd = rx.recv() => match cmd {
                Some(cmd) => Some(cmd),
                None => break,
            },
            () = sleep_until(wake) => None,
        };
        match cmd {
            Some((req, reply)) => {
                if matches!(req, PtzRequest::Move { .. }) {
                    // Turning from now on, even while the camera is slow to answer.
                    *activity.lock().expect("poisoned") = (true, Some(Instant::now()));
                }
                let result = apply(&*driver, &camera, &mut st, &req).await;
                let _ = reply.send(result);
            }
            None => timers(&*driver, &camera, &mut st).await,
        }
        *activity.lock().expect("poisoned") = (st.moving.is_some(), Some(Instant::now()));
    }
    // The camera was removed: never leave it turning.
    if st.moving.is_some() {
        let _ = driver.ptz(&PtzRequest::Stop).await;
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

async fn apply(driver: &dyn CameraDriver, camera: &str, st: &mut State, req: &PtzRequest) -> Result<(), DriverError> {
    match req {
        PtzRequest::Move { direction, .. } => {
            st.verify = None;
            st.deadline = Some(Instant::now() + AUTO_STOP);
            if st.moving == Some(*direction) {
                return Ok(()); // already turning that way: just renewed
            }
            let started = Instant::now();
            let result = driver.ptz(req).await;
            debug!(
                camera,
                ?direction,
                ms = started.elapsed().as_millis() as u64,
                ok = result.is_ok(),
                "ptz move"
            );
            // Counted from when the camera took it (a busy camera can take
            // seconds), so a held joystick's next renewal still arrives in time.
            st.deadline = Some(Instant::now() + AUTO_STOP);
            match &result {
                Ok(()) => st.moving = Some(*direction),
                // It may still have started turning: the deadline stays.
                Err(_) => st.moving = None,
            }
            result
        }
        PtzRequest::Stop => {
            st.deadline = None;
            st.stop_failures = 0;
            let result = stop(driver, camera, st).await;
            if result.is_err() {
                // Keep trying on the timer; the phone was told it failed.
                st.deadline = Some(Instant::now() + STOP_RETRY);
            }
            result
        }
        // Going somewhere the camera knows: it stops there by itself.
        PtzRequest::Preset { .. } | PtzRequest::Guard => {
            st.deadline = None;
            st.verify = None;
            st.moving = None;
            driver.ptz(req).await
        }
    }
}

/// Stop now (retrying a failure), then arrange to check it stopped.
async fn stop(driver: &dyn CameraDriver, camera: &str, st: &mut State) -> Result<(), DriverError> {
    let started = Instant::now();
    let mut last = Ok(());
    for attempt in 0..STOP_ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(STOP_RETRY).await;
        }
        last = driver.ptz(&PtzRequest::Stop).await;
        if last.is_ok() {
            break;
        }
    }
    if let Err(e) = &last {
        st.stop_failures += 1;
        warn!(camera, rounds = st.stop_failures, "ptz stop failed: {e}");
    }
    debug!(camera, ms = started.elapsed().as_millis() as u64, ok = last.is_ok(), "ptz stop");
    if last.is_ok() {
        st.stop_failures = 0;
        let was_moving = st.moving.take().is_some();
        st.verify = None;
        if was_moving && let Ok(Some(position)) = driver.ptz_position().await {
            st.verify = Some(Verify {
                before: position,
                at: Instant::now() + SETTLE,
                left: VERIFY_ATTEMPTS,
            });
        }
    }
    last
}

async fn timers(driver: &dyn CameraDriver, camera: &str, st: &mut State) {
    let now = Instant::now();
    if st.deadline.is_some_and(|d| d <= now) {
        st.deadline = None;
        if st.moving.is_some() {
            info!(camera, "ptz: no renewal for 2 s; stopping");
        }
        if stop(driver, camera, st).await.is_err() && st.stop_failures < STOP_ROUNDS {
            st.deadline = Some(Instant::now() + STOP_RETRY);
        }
        return;
    }
    let Some(Verify { before, at, left }) = st.verify else { return };
    if at > now {
        return;
    }
    st.verify = None;
    let Ok(Some(after)) = driver.ptz_position().await else { return };
    if before == after {
        return;
    }
    if left == 0 {
        warn!(camera, ?before, ?after, "ptz: still turning after repeated stops");
        return;
    }
    info!(camera, ?before, ?after, "ptz: still turning after a stop; stopping again");
    if driver.ptz(&PtzRequest::Stop).await.is_err() {
        st.deadline = Some(Instant::now() + STOP_RETRY);
    }
    st.verify = Some(Verify {
        before: after,
        at: Instant::now() + SETTLE,
        left: left - 1,
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use camstead_core::api::StreamId;
    use camstead_core::driver::{DriverEvent, StreamSource};
    use futures::stream::BoxStream;

    use super::*;

    /// Records what reached the camera; each call takes [`Fake::delay`];
    /// stops fail while [`Fake::failing_stops`] > 0; the position moves on
    /// while turning (and keeps going after [`Fake::ignore_stops`] stops).
    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<PtzRequest>>,
        delay: Mutex<Duration>,
        failing_stops: Mutex<u32>,
        ignore_stops: Mutex<u32>,
        turning: Mutex<bool>,
        pan: Mutex<i64>,
        positions: bool,
    }

    impl Fake {
        fn calls(&self) -> Vec<PtzRequest> {
            self.calls.lock().unwrap().clone()
        }
        fn stops(&self) -> usize {
            self.calls().iter().filter(|r| **r == PtzRequest::Stop).count()
        }
    }

    #[async_trait]
    impl CameraDriver for Fake {
        fn host(&self) -> &str {
            "fake"
        }
        fn stream_source(&self, _stream: StreamId) -> StreamSource {
            StreamSource {
                url: String::new(),
                username: String::new(),
                password: String::new(),
            }
        }
        async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
            Err(DriverError::Unsupported("snapshot".into()))
        }
        async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
            let delay = *self.delay.lock().unwrap();
            tokio::time::sleep(delay).await;
            self.calls.lock().unwrap().push(req.clone());
            match req {
                PtzRequest::Stop => {
                    let mut failing = self.failing_stops.lock().unwrap();
                    if *failing > 0 {
                        *failing -= 1;
                        return Err(DriverError::Offline("busy".into()));
                    }
                    let mut ignore = self.ignore_stops.lock().unwrap();
                    if *ignore > 0 {
                        *ignore -= 1;
                    } else {
                        *self.turning.lock().unwrap() = false;
                    }
                }
                PtzRequest::Move { .. } => *self.turning.lock().unwrap() = true,
                PtzRequest::Preset { .. } | PtzRequest::Guard => {}
            }
            Ok(())
        }
        async fn ptz_position(&self) -> Result<Option<(i64, i64)>, DriverError> {
            if !self.positions {
                return Ok(None);
            }
            let mut pan = self.pan.lock().unwrap();
            if *self.turning.lock().unwrap() {
                *pan += 100;
            }
            Ok(Some((*pan, 0)))
        }
        async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
            Ok(())
        }
        async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
            Err(DriverError::Unsupported("events".into()))
        }
        async fn close(&self) {}
    }

    fn left() -> PtzRequest {
        PtzRequest::Move {
            direction: PtzDirection::Left,
            speed: None,
        }
    }

    fn spawn(fake: &Arc<Fake>) -> Arc<Ptz> {
        Arc::new(Ptz::spawn(Arc::clone(fake) as Arc<dyn CameraDriver>, "test".into()).0)
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_never_overtakes_the_move_it_ends() {
        // A busy camera: each call takes 3 s. The phone sends the stop while
        // the move is still on its way.
        let fake = Arc::new(Fake::default());
        *fake.delay.lock().unwrap() = Duration::from_secs(3);
        let ptz = spawn(&fake);
        let mover = tokio::spawn({
            let ptz = Arc::clone(&ptz);
            async move { ptz.send(left()).await }
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        ptz.send(PtzRequest::Stop).await.unwrap();
        mover.await.unwrap().unwrap();
        assert_eq!(fake.calls(), vec![left(), PtzRequest::Stop]);
        assert!(!*fake.turning.lock().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn renewals_extend_the_move_and_silence_stops_it() {
        let fake = Arc::new(Fake::default());
        let ptz = spawn(&fake);
        ptz.send(left()).await.unwrap();
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            ptz.send(left()).await.unwrap();
        }
        assert_eq!(fake.calls(), vec![left()], "renewals don't reach the camera");
        tokio::time::sleep(AUTO_STOP + Duration::from_millis(100)).await;
        assert_eq!(fake.calls(), vec![left(), PtzRequest::Stop], "stopped 2 s after the last renewal");
    }

    #[tokio::test(start_paused = true)]
    async fn a_renewal_queued_behind_a_slow_move_keeps_it_going() {
        // The move takes 3 s (past the 2 s deadline); the joystick's renewal
        // waited in the queue meanwhile.
        let fake = Arc::new(Fake::default());
        *fake.delay.lock().unwrap() = Duration::from_secs(3);
        let ptz = spawn(&fake);
        let first = tokio::spawn({
            let ptz = Arc::clone(&ptz);
            async move { ptz.send(left()).await }
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
        ptz.send(left()).await.unwrap();
        first.await.unwrap().unwrap();
        assert_eq!(fake.stops(), 0, "held: no stop");
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_stop_is_tried_again() {
        let fake = Arc::new(Fake::default());
        let ptz = spawn(&fake);
        ptz.send(left()).await.unwrap();
        *fake.failing_stops.lock().unwrap() = 4; // one failed round of 3, then one more
        assert!(ptz.send(PtzRequest::Stop).await.is_err(), "the phone hears it failed");
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(!*fake.turning.lock().unwrap(), "the hub kept trying until it stopped");
        assert_eq!(fake.stops(), 5);
    }

    #[tokio::test(start_paused = true)]
    async fn a_camera_still_turning_after_a_stop_is_stopped_again() {
        let fake = Arc::new(Fake {
            positions: true,
            ..Fake::default()
        });
        let ptz = spawn(&fake);
        ptz.send(left()).await.unwrap();
        *fake.ignore_stops.lock().unwrap() = 1; // the camera ignores the first stop
        ptz.send(PtzRequest::Stop).await.unwrap();
        tokio::time::sleep(SETTLE * 3).await;
        assert!(!*fake.turning.lock().unwrap());
        assert_eq!(fake.stops(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stopped_camera_gets_no_extra_stops() {
        let fake = Arc::new(Fake {
            positions: true,
            ..Fake::default()
        });
        let ptz = spawn(&fake);
        ptz.send(left()).await.unwrap();
        ptz.send(PtzRequest::Stop).await.unwrap();
        tokio::time::sleep(AUTO_STOP * 3).await;
        assert_eq!(fake.calls(), vec![left(), PtzRequest::Stop]);
    }

    #[tokio::test(start_paused = true)]
    async fn removing_the_camera_stops_it() {
        let fake = Arc::new(Fake::default());
        let (ptz, task) = Ptz::spawn(Arc::clone(&fake) as Arc<dyn CameraDriver>, "test".into());
        ptz.send(left()).await.unwrap();
        drop(ptz);
        task.await.unwrap();
        assert_eq!(fake.calls(), vec![left(), PtzRequest::Stop]);
    }
}
