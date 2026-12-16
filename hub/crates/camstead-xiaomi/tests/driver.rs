//! The Xiaomi driver against the fake Xiaomi cloud and a fake miss camera
//! (ADR 0060): the opt-in (off: nothing sent), the account's login (held
//! after a refusal, a code check), finding the camera, every connection's
//! key, live frames and sound through the camera's frame source into the
//! hub's own media source, over CS2's UDP and TCP, the cloud down and
//! back, and no secret in a log line.

mod common;

use std::time::Duration;

use camstead_cloudkeys::VideoCodec;
use camstead_core::api::StreamId;
use camstead_core::driver::{DriverError, DriverFactory, MakerCloudError};
use camstead_media::SourceState;
use camstead_media::audio::AudioCodec as EngineAudio;
use camstead_xiaomi::fake::{CameraConfig, FakeCamera, Outage, Sound};
use camstead_xiaomi::{Endpoints, MAKER, XiaomiFactory};
use common::*;
use serde_json::json;

#[tokio::test]
async fn off_by_default_nothing_is_sent() {
    let w = world(VideoCodec::H265, Sound::Opus, false, None).await;
    for options in [json!({}), json!({"makerCloud": false}), json!({"makerCloud": "yes"})] {
        let e = w.factory.connect(&request(PASSWORD, options)).await.err().unwrap();
        assert_eq!(e, DriverError::maker(MAKER, MakerCloudError::Off));
    }
    // A stored camera without the opt-in never connects either.
    let e = w
        .factory
        .restore(
            "127.0.0.1",
            USER,
            PASSWORD,
            &json!({"did": "100000001", "model": "m", "region": "de"}),
        )
        .err()
        .unwrap();
    assert_eq!(e, DriverError::maker(MAKER, MakerCloudError::Off));
    assert_eq!(w.cloud.requests(), 0, "not one request to Xiaomi");
    assert_eq!(w.camera.counts.logins.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn adds_a_camera_and_plays_it_with_its_sound() {
    let w = world(VideoCodec::H265, Sound::Opus, false, None).await;
    let (driver, info) = w.factory.connect(&request(PASSWORD, opted_in())).await.unwrap();
    assert_eq!(info.name, "Fake hall camera");
    assert_eq!(info.model.as_deref(), Some("chuangmi.camera.fake01"));
    assert_eq!(info.extra["makerCloud"], true);
    assert_eq!(info.extra["region"], "de");
    assert_eq!(info.extra["did"], "100000001");
    assert!(info.capabilities.audio);
    assert!(!info.capabilities.snapshot);
    assert_eq!(info.serial, None);
    for s in &info.streams {
        assert_eq!((s.codec.as_str(), s.width, s.height), ("h265", 320, 180));
    }
    // Two probes, each its own key: one per connection.
    assert_eq!(w.cloud.keys(), 2);
    assert_eq!(w.cloud.password_logins(), 1);
    assert!(driver.single_stream(None));
    plays(
        &driver,
        StreamId::Sub,
        camstead_media::VideoCodec::H265,
        Some((EngineAudio::Pcma, 16_000)),
    )
    .await;
    assert_eq!(w.cloud.keys(), 3, "a new key for the new connection");
    assert_eq!(w.camera.counts.quality.load(std::sync::atomic::Ordering::SeqCst), 1, "sub is SD");
    plays(
        &driver,
        StreamId::Main,
        camstead_media::VideoCodec::H265,
        Some((EngineAudio::Pcma, 16_000)),
    )
    .await;
    assert_eq!(w.camera.counts.quality.load(std::sync::atomic::Ordering::SeqCst), 2, "main is HD");
    // No local events: the account is checked, the health is the video's.
    assert!(matches!(driver.events().await.err(), Some(DriverError::Unsupported(_))));
    assert!(matches!(driver.snapshot(StreamId::Main).await, Err(DriverError::Unsupported(_))));
    assert_eq!(w.cloud.password_logins(), 1, "the session is kept");
    driver.close().await;
}

#[tokio::test]
async fn a_restored_camera_plays_over_tcp_with_g711() {
    let w = world(VideoCodec::H264, Sound::Pcma, true, None).await;
    let (_, info) = w.factory.connect(&request(PASSWORD, opted_in())).await.unwrap();
    // As after a restart: rebuilt from what was stored.
    let factory = XiaomiFactory::with_endpoints({
        let mut ep = Endpoints::at(&w.cloud.url, w.camera.addr.port());
        ep.timeout = Duration::from_secs(2);
        ep
    });
    let driver = factory.restore("127.0.0.1", USER, PASSWORD, &info.extra).unwrap();
    plays(
        &driver,
        StreamId::Sub,
        camstead_media::VideoCodec::H264,
        Some((EngineAudio::Pcma, 8_000)),
    )
    .await;
}

#[tokio::test]
async fn a_refused_login_is_sent_once() {
    let w = world(VideoCodec::H265, Sound::None, false, None).await;
    for _ in 0..3 {
        let e = w.factory.connect(&request("wrong-password", opted_in())).await.err().unwrap();
        assert_eq!(e, DriverError::AuthFailed);
    }
    assert_eq!(w.cloud.password_logins(), 1, "held after the first refusal");
    // The right password is tried at once.
    w.factory.connect(&request(PASSWORD, opted_in())).await.unwrap();
    assert_eq!(w.cloud.password_logins(), 2);
}

#[tokio::test]
async fn a_code_check_asks_for_the_code_then_takes_it() {
    let w = world(VideoCodec::H265, Sound::None, false, Some("482913")).await;
    let e = w.factory.connect(&request(PASSWORD, opted_in())).await.err().unwrap();
    assert_eq!(e, DriverError::maker(MAKER, MakerCloudError::CodeNeeded("q***@example.com".into())));
    let wrong = json!({"makerCloud": true, "makerCode": "000000"});
    let e = w.factory.connect(&request(PASSWORD, wrong)).await.err().unwrap();
    assert_eq!(e, DriverError::maker(MAKER, MakerCloudError::CodeNeeded("q***@example.com".into())));
    let right = json!({"makerCloud": true, "makerCode": " 482913 "});
    let (_, info) = w.factory.connect(&request(PASSWORD, right)).await.unwrap();
    assert_eq!(info.extra["did"], "100000001");
}

#[tokio::test]
async fn the_clouds_outage_is_a_short_error_and_recovers() {
    let w = world(VideoCodec::H265, Sound::Opus, false, None).await;
    for mode in [Outage::Error, Outage::Hang] {
        w.cloud.set_outage(mode);
        let started = std::time::Instant::now();
        let e = w.factory.connect(&request(PASSWORD, opted_in())).await.err().unwrap();
        assert!(
            matches!(
                &e,
                DriverError::MakerCloud {
                    error: MakerCloudError::Unreachable(_),
                    ..
                }
            ),
            "{mode:?}: {e:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(5), "{mode:?}: {:?}", started.elapsed());
    }
    // A stored camera while the cloud is down: the engine's source retries,
    // and plays once it's back.
    w.cloud.set_outage(Outage::Off);
    let (_, info) = w.factory.connect(&request(PASSWORD, opted_in())).await.unwrap();
    w.cloud.set_outage(Outage::Error);
    let factory = XiaomiFactory::with_endpoints(Endpoints::at(&w.cloud.url, w.camera.addr.port()));
    let driver = factory.restore("127.0.0.1", USER, PASSWORD, &info.extra).unwrap();
    assert!(matches!(driver.events().await.err(), Some(DriverError::Offline(_))));
    let source = source_of(&driver, StreamId::Sub);
    source.start();
    let state = wait_state(&source, 12, |s| matches!(s, SourceState::Retrying { .. })).await;
    assert!(
        matches!(&state, SourceState::Retrying { error, .. } if error.contains("didn't answer") && !error.contains("login refused")),
        "{state:?}"
    );
    w.cloud.set_outage(Outage::Off);
    let state = wait_state(&source, 30, |s| *s == SourceState::Streaming).await;
    assert_eq!(state, SourceState::Streaming);
    source.stop();
}

#[tokio::test]
async fn a_camera_not_in_the_account_or_not_cs2() {
    let w = world(VideoCodec::H265, Sound::None, false, None).await;
    let mut r = request(PASSWORD, opted_in());
    r.host = "127.0.0.9".into();
    let e = w.factory.connect(&r).await.err().unwrap();
    assert_eq!(e, DriverError::maker(MAKER, MakerCloudError::NotInAccount));
    // MTP isn't spoken (TUTK is since ADR 0082: tests/tutk.rs).
    w.cloud.state.vendor.store(6, std::sync::atomic::Ordering::SeqCst);
    let e = w.factory.connect(&request(PASSWORD, opted_in())).await.err().unwrap();
    assert!(matches!(&e, DriverError::Unsupported(m) if m.contains("MTP")), "{e:?}");
    let mut r = request(PASSWORD, opted_in());
    r.host = "camera.local".into();
    assert!(matches!(w.factory.connect(&r).await.err(), Some(DriverError::InvalidSetting(_))));
}

#[tokio::test]
async fn the_camera_takes_only_the_clouds_key() {
    let w = world(VideoCodec::H265, Sound::None, false, None).await;
    let (_, info) = w.factory.connect(&request(PASSWORD, opted_in())).await.unwrap();
    // A camera that checks with another secret (its key moved on).
    let other = FakeCamera::start(
        "127.0.0.1:0".parse().unwrap(),
        CameraConfig {
            codec: VideoCodec::H265,
            sound: Sound::None,
            tcp: false,
            private: rand::random(),
            sign_secret: "another-secret".into(),
        },
    )
    .await
    .unwrap();
    let factory = XiaomiFactory::with_endpoints(Endpoints::at(&w.cloud.url, other.addr.port()));
    let driver = factory.restore("127.0.0.1", USER, PASSWORD, &info.extra).unwrap();
    let source = source_of(&driver, StreamId::Sub);
    source.start();
    let state = wait_state(&source, 12, |s| matches!(s, SourceState::Retrying { .. })).await;
    assert!(matches!(state, SourceState::Retrying { .. }), "{state:?}");
    assert!(other.counts.refused.load(std::sync::atomic::Ordering::SeqCst) >= 1);
    source.stop();
}
