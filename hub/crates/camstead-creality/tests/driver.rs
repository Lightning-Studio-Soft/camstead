//! The Creality driver against the fake K2 (ADR 0093): the page's check
//! without a login, one WebRTC session (a video-only complete offer, the
//! quirky answer fixed) shared by main and sub, H.264 frames, presence as
//! the events stream, something else refused.

use std::sync::atomic::Ordering;
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverError, DriverFactory};
use camstead_core::frames::{FrameCodec, MediaUnit};
use camstead_creality::fake::FakeCreality;
use camstead_creality::{CrealityFactory, Options};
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

fn factory() -> CrealityFactory {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    CrealityFactory::new(Options {
        presence: Duration::from_millis(200),
        ..Options::default()
    })
}

#[tokio::test]
async fn a_k2_plays_its_camera_over_webrtc() {
    let fake = FakeCreality::start().await;
    let (cam, info) = factory().connect(&req(&fake.host())).await.unwrap();
    assert_eq!(
        (info.model.as_deref(), info.streams[0].codec.as_str()),
        (Some("Creality K2"), "h264")
    );
    assert_eq!((info.streams[0].width, info.streams[0].height), (320, 180));
    assert!(!info.capabilities.audio && cam.single_stream(None));
    assert_eq!(fake.stats.offers_with_audio.load(Ordering::SeqCst), 0, "a video-only offer");
    let source = cam.frame_source().unwrap();
    // Main and sub hold one session.
    let mut main = source.open(StreamId::Main, &cam.stream_source(StreamId::Main)).await.unwrap();
    let mut sub = source.open(StreamId::Sub, &cam.stream_source(StreamId::Sub)).await.unwrap();
    for units in [&mut main, &mut sub] {
        let mut seen = 0;
        while seen < 15 {
            match tokio::time::timeout(Duration::from_secs(8), units.next()).await {
                Ok(Some(Ok(MediaUnit::Video { codec, .. }))) => {
                    assert_eq!(codec, FrameCodec::H264);
                    seen += 1;
                }
                other => panic!("{other:?}"),
            }
        }
    }
    // The look's session goes on for both streams (it lingers after its
    // last hold): one call.
    assert_eq!(fake.stats.calls.load(Ordering::SeqCst), 1);
    let mut events = cam.events().await.unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(600), events.next()).await.is_err());
}

#[tokio::test]
async fn something_else_is_not_a_k2() {
    let f = factory();
    assert!(matches!(f.connect(&req("127.0.0.1:1")).await.err(), Some(DriverError::Offline(_))));
    let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = other.local_addr().unwrap().port();
    tokio::spawn(async move {
        let app = axum::Router::new().route("/", axum::routing::get(|| async { "a printer's other page" }));
        let _ = axum::serve(other, app).await;
    });
    assert!(matches!(
        f.connect(&req(&format!("127.0.0.1:{port}"))).await.err(),
        Some(DriverError::Unsupported(_))
    ));
}
