//! The GoPro driver against the fake camera (ADR 0091): the status check
//! without a login, the webcam's stream over UDP as frames, kept awake and
//! stopped after, the preview where there's no webcam (H.265 on HERO13),
//! presence as the events stream, and only the calls it names.

use std::sync::atomic::Ordering;
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverError, DriverFactory};
use camstead_core::frames::{FrameCodec, MediaUnit};
use camstead_gopro::fake::{FakeGopro, Options as FakeOptions};
use camstead_gopro::{GoproFactory, Options};
use futures::StreamExt;
use serde_json::json;

fn req(host: &str) -> ConnectRequest {
    ConnectRequest {
        host: host.into(),
        username: String::new(),
        password: String::new(),
        options: json!({}),
    }
}

/// Each test its own UDP port, so tests running at once never meet.
fn factory(udp_port: u16) -> GoproFactory {
    GoproFactory::new(Options {
        udp_port,
        presence: Duration::from_millis(200),
        session: camstead_cloudkeys::session::Timing {
            linger: Duration::from_millis(100),
            ..camstead_cloudkeys::session::Timing::default()
        },
        ..Options::default()
    })
}

fn only_named_calls(fake: &FakeGopro) {
    for p in fake.paths() {
        assert!(camstead_gopro::api::USED.contains(&p.as_str()), "the driver asked {p}");
    }
}

async fn frames(cam: &std::sync::Arc<dyn camstead_core::driver::CameraDriver>, want: FrameCodec, n: usize) {
    let source = cam.frame_source().unwrap();
    let link = cam.stream_source(StreamId::Main);
    let mut units = source.open(StreamId::Main, &link).await.unwrap();
    let mut seen = 0;
    while seen < n {
        match tokio::time::timeout(Duration::from_secs(5), units.next()).await {
            Ok(Some(Ok(MediaUnit::Video { codec, .. }))) => {
                assert_eq!(codec, want);
                seen += 1;
            }
            Ok(Some(Ok(MediaUnit::Audio { .. }))) => panic!("a GoPro sends no sound here"),
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn a_gopro_on_usb_plays_its_webcam() {
    let fake = FakeGopro::start(FakeOptions::default()).await;
    let f = factory(20090);
    let (cam, info) = f.connect(&req(&fake.host())).await.unwrap();
    assert_eq!((info.name.as_str(), info.model.as_deref()), ("HERO12 Black", Some("HERO12 Black")));
    assert_eq!(info.extra["mode"], "webcam");
    assert_eq!(
        (info.streams[0].codec.as_str(), info.streams[0].width, info.streams[0].height),
        ("h264", 320, 180)
    );
    assert!(!info.capabilities.audio && !info.capabilities.snapshot);
    assert!(!cam.single_stream(None) && cam.on_demand());
    // The look's stream was stopped once its picture came.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!fake.streaming());
    // 4 s of it: kept awake (every 3 s), stopped once dropped.
    frames(&cam, FrameCodec::H264, 40).await;
    assert!(fake.stats.keep_alives.load(Ordering::SeqCst) >= 1);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!fake.streaming(), "the stream is stopped when nobody reads it");
    assert_eq!(fake.stats.sent_to.lock().unwrap().unwrap().port(), 20090);
    only_named_calls(&fake);
}

#[tokio::test]
async fn without_a_webcam_the_preview_plays() {
    let fake = FakeGopro::start(FakeOptions {
        model: None,
        webcam: false,
        hevc_preview: true,
    })
    .await;
    let (cam, info) = factory(20091).connect(&req(&fake.host())).await.unwrap();
    assert_eq!(info.extra["mode"], "preview");
    assert_eq!((info.name.as_str(), info.streams[0].codec.as_str()), ("GoPro", "h265"));
    frames(&cam, FrameCodec::H265, 15).await;
    assert!(fake.paths().iter().any(|p| p == "/gopro/camera/stream/start"));
    only_named_calls(&fake);
}

#[tokio::test]
async fn something_else_is_not_a_gopro() {
    // A port nothing answers on, and one that answers HTTP but not GoPro's.
    let f = factory(20092);
    assert!(matches!(f.connect(&req("127.0.0.1:1")).await.err(), Some(DriverError::Offline(_))));
    let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = other.local_addr().unwrap().port();
    tokio::spawn(async move {
        let app = axum::Router::new();
        let _ = axum::serve(other, app).await;
    });
    assert!(matches!(
        f.connect(&req(&format!("127.0.0.1:{port}"))).await.err(),
        Some(DriverError::Unsupported(_))
    ));
}

#[tokio::test]
async fn its_presence_is_the_events_stream() {
    let fake = FakeGopro::start(FakeOptions::default()).await;
    let f = factory(20093);
    let (cam, _) = f.connect(&req(&fake.host())).await.unwrap();
    let mut events = cam.events().await.unwrap();
    // Open while the camera answers: nothing comes.
    assert!(tokio::time::timeout(Duration::from_millis(700), events.next()).await.is_err());
    // A restored camera at an address nothing answers: its events refuse.
    let gone = f.restore("127.0.0.1:1", "", "", &json!({ "mode": "webcam" })).unwrap();
    assert!(gone.events().await.is_err());
    only_named_calls(&fake);
}
