//! Streams nobody watches stop, whatever kind of camera they're from: an
//! on-demand camera (a battery camera, video through its maker's cloud, a
//! maker session) that also serves one stream at a time (`single_stream`)
//! stopped only its main stream, never its sub or a lone stream, so the
//! camera stayed awake and the session open after the last viewer
//! (2026-10-23: eufy's battery cameras, Wyze at home, a battery HomeKit
//! camera with one stream service).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::api::StreamId;
use camstead_core::driver::StreamSource;
use camstead_core::frames::{FrameCodec, FrameError, FrameSource, MediaUnit};
use camstead_media::{EngineConfig, MediaEngine, Source, SourceConfig, SourceKey, SourceState};
use futures::StreamExt;
use futures::stream::BoxStream;

const SPS: &[u8] = &[0x67, 0x42, 0xc0, 0x1e, 0xda, 0x02, 0x80, 0xbf, 0xe5, 0x84];
const PPS: &[u8] = &[0x68, 0xce, 0x3c, 0x80];
const IDR: &[u8] = &[0x65, 0x88, 0x84, 0x00, 0x33];

/// A keyframe every 100 ms for as long as it's open.
fn keyframe(ts90k: u64) -> MediaUnit {
    let mut data = Vec::new();
    for n in [SPS, PPS, IDR] {
        data.extend_from_slice(&[0, 0, 0, 1]);
        data.extend_from_slice(n);
    }
    MediaUnit::Video {
        codec: FrameCodec::H264,
        data: Bytes::from(data),
        ts90k,
    }
}

/// A camera's session: counts the connections opened and those ended.
#[derive(Default)]
struct Camera {
    opened: AtomicU32,
    ended: Arc<AtomicU32>,
}

impl Camera {
    fn open_now(&self) -> u32 {
        self.opened.load(Ordering::SeqCst) - self.ended.load(Ordering::SeqCst)
    }
}

struct Ended(Arc<AtomicU32>);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl FrameSource for Camera {
    fn scheme(&self) -> &str {
        "fake"
    }

    async fn open(
        &self,
        _stream: StreamId,
        _source: &StreamSource,
    ) -> Result<BoxStream<'static, Result<MediaUnit, FrameError>>, FrameError> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        let ended = Ended(Arc::clone(&self.ended));
        Ok(futures::stream::unfold((0u64, ended), |(i, ended)| async move {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Some((Ok(keyframe(i * 9000)), (i + 1, ended)))
        })
        .boxed())
    }
}

fn config(stream: StreamId) -> SourceConfig {
    SourceConfig {
        label: format!("cam/{}", stream.as_str()),
        url: "fake://127.0.0.1/stream".into(),
        username: String::new(),
        password: String::new(),
    }
}

async fn engine() -> MediaEngine {
    MediaEngine::start(EngineConfig {
        host_ips: vec!["127.0.0.1".parse().unwrap()],
        ..Default::default()
    })
    .await
    .unwrap()
}

/// What a viewer does to a stream (`webrtc`: acquire, then start), until
/// its frames come.
async fn watch(s: &Source) {
    s.acquire();
    s.start();
    let mut state = s.state();
    tokio::time::timeout(Duration::from_secs(5), state.wait_for(|st| *st == SourceState::Streaming))
        .await
        .expect("streaming")
        .unwrap();
}

/// Waits up to `limit` for the stream to stop.
async fn stops_within(s: &Source, limit: Duration) -> bool {
    let until = tokio::time::Instant::now() + limit;
    while tokio::time::Instant::now() < until {
        if !s.is_running() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    !s.is_running()
}

/// Registers an on-demand camera's streams (no warm one), as the hub does
/// for a battery camera or a maker's session.
fn on_demand(engine: &MediaEngine, cam: &Arc<Camera>, streams: &[StreamId], single: bool, quick: bool) {
    for &stream in streams {
        engine.set_source_with(
            SourceKey::new("cam", stream),
            config(stream),
            false,
            None,
            Some(Arc::clone(cam) as Arc<dyn FrameSource>),
        );
    }
    engine.set_single_stream("cam", single);
    engine.set_quick_stop("cam", quick);
}

/// The bug: Standard watched on a single-stream, on-demand camera kept
/// its session after the viewer left.
#[tokio::test]
async fn a_single_stream_on_demand_cameras_sub_stops_after_its_last_viewer() {
    let engine = engine().await;
    let cam = Arc::new(Camera::default());
    on_demand(&engine, &cam, &[StreamId::Main, StreamId::Sub], true, true);
    let sub = engine.source(&SourceKey::new("cam", StreamId::Sub)).unwrap();
    let main = engine.source(&SourceKey::new("cam", StreamId::Main)).unwrap();
    assert!(!sub.is_running() && !main.is_running(), "nothing warm");

    watch(&sub).await;
    // Watched: it stays.
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert!(sub.is_running());
    sub.release();
    // Quick stop (5 s), checked once a second.
    assert!(stops_within(&sub, Duration::from_secs(8)).await, "the sub stream kept running");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(cam.open_now(), 0, "the camera's session ended");
    assert!(!main.is_running(), "main never started");
}

/// HD on such a camera still stops at once, Standard isn't brought back
/// (it isn't warm), and Standard watched later stops after it too.
#[tokio::test]
async fn hd_stops_at_once_and_standard_stays_off() {
    let engine = engine().await;
    let cam = Arc::new(Camera::default());
    on_demand(&engine, &cam, &[StreamId::Main, StreamId::Sub], true, false);
    let sub = engine.source(&SourceKey::new("cam", StreamId::Sub)).unwrap();
    let main = engine.source(&SourceKey::new("cam", StreamId::Main)).unwrap();

    watch(&main).await;
    main.release();
    assert!(stops_within(&main, Duration::from_secs(3)).await, "HD stops at once");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!sub.is_running(), "an on-demand sub isn't resumed");
    assert_eq!(cam.open_now(), 0);
}

/// A single-stream camera with one stream only (eufy's: Standard) stops
/// it too, after the same wait.
#[tokio::test]
async fn a_lone_stream_stops_too() {
    let engine = engine().await;
    let cam = Arc::new(Camera::default());
    on_demand(&engine, &cam, &[StreamId::Sub], true, true);
    let sub = engine.source(&SourceKey::new("cam", StreamId::Sub)).unwrap();
    watch(&sub).await;
    sub.release();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(sub.is_running(), "not at once");
    assert!(stops_within(&sub, Duration::from_secs(5)).await, "the lone stream kept running");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(cam.open_now(), 0);
}

/// Unchanged: a single-stream camera's warm sub stays up with nobody
/// watching, pauses for HD and comes back after it.
#[tokio::test]
async fn a_warm_sub_stays_up_and_comes_back_after_hd() {
    let engine = engine().await;
    let cam = Arc::new(Camera::default());
    for (stream, warm) in [(StreamId::Main, false), (StreamId::Sub, true)] {
        engine.set_source_with(
            SourceKey::new("cam", stream),
            config(stream),
            warm,
            None,
            Some(Arc::clone(&cam) as Arc<dyn FrameSource>),
        );
    }
    engine.set_single_stream("cam", true);
    engine.set_quick_stop("cam", true);
    let sub = engine.source(&SourceKey::new("cam", StreamId::Sub)).unwrap();
    let main = engine.source(&SourceKey::new("cam", StreamId::Main)).unwrap();
    let mut state = sub.state();
    tokio::time::timeout(Duration::from_secs(5), state.wait_for(|st| *st == SourceState::Streaming))
        .await
        .unwrap()
        .unwrap();

    watch(&main).await;
    assert!(stops_within(&sub, Duration::from_secs(3)).await, "sub pauses for HD");
    main.release();
    assert!(stops_within(&main, Duration::from_secs(3)).await);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(sub.is_running(), "sub comes back");
    // Longer than an unwatched stream of a quick-stop camera lasts.
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert!(sub.is_running(), "a warm stream stays up");
    assert_eq!(cam.open_now(), 1);
}
