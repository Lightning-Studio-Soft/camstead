//! Xiaomi's miss over the older TUTK (ADR 0082), against the fake cloud
//! naming TUTK as the vendor with the camera's UID and a fake miss camera
//! on TUTK (sessions 16 and 25) on loopback: a key from Xiaomi on every
//! connect, the camera reached at its LAN address only, the login checked
//! against the cloud's signature, live frames and sound through the
//! camera's frame source, a key the camera doesn't take refused.

mod common;

use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use camstead_cloudkeys::VideoCodec;
use camstead_core::api::StreamId;
use camstead_core::driver::DriverFactory;
use camstead_media::SourceState;
use camstead_media::audio::AudioCodec as EngineAudio;
use camstead_tutk::legacy::Version;
use camstead_xiaomi::fake::{CameraConfig, FakeAccount, FakeCloud, FakeTutkCamera, Sound, device};
use camstead_xiaomi::{Endpoints, XiaomiFactory};
use common::*;

async fn tutk_world(version: Version, sound: Sound, secret: Option<&str>) -> (FakeCloud, FakeTutkCamera, XiaomiFactory) {
    let localhost: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let dev = device("100000002", "chuangmi.camera.ipc009", "127.0.0.1", "us");
    let private = dev.private;
    let cloud = FakeCloud::start(
        localhost,
        vec![FakeAccount {
            user: USER.into(),
            password: PASSWORD.into(),
            code: None,
        }],
        vec![dev],
    )
    .await
    .unwrap();
    cloud.state.vendor.store(1, Ordering::SeqCst);
    let camera = FakeTutkCamera::start(
        localhost,
        CameraConfig {
            codec: VideoCodec::H265,
            sound,
            tcp: false,
            private,
            sign_secret: secret.map_or_else(|| cloud.state.sign_secret.clone(), str::to_string),
        },
        version,
    )
    .await
    .unwrap();
    // No CS2 camera anywhere: only TUTK can work.
    let mut ep = Endpoints::at(&cloud.url, 9);
    ep.tutk_port = camera.addr().port();
    ep.timeout = Duration::from_secs(2);
    (cloud, camera, XiaomiFactory::with_endpoints(ep))
}

#[tokio::test]
async fn miss_over_tutk_sessions_16_and_25() {
    for version in [Version::S16, Version::S25] {
        let (cloud, camera, factory) = tutk_world(version, Sound::Pcma, None).await;
        let (driver, info) = factory.connect(&request(PASSWORD, opted_in())).await.unwrap();
        assert_eq!(info.model.as_deref(), Some("chuangmi.camera.ipc009"));
        assert!(info.capabilities.audio);
        assert!(camera.counts.logins.load(Ordering::SeqCst) >= 2, "both streams probed");
        plays(
            &driver,
            StreamId::Sub,
            camstead_media::VideoCodec::H265,
            Some((EngineAudio::Pcma, 8000)),
        )
        .await;
        assert_eq!(camera.counts.quality.load(Ordering::SeqCst), 1, "the sub stream is SD");
        plays(
            &driver,
            StreamId::Main,
            camstead_media::VideoCodec::H265,
            Some((EngineAudio::Pcma, 8000)),
        )
        .await;
        assert_eq!(camera.counts.quality.load(Ordering::SeqCst), 2, "the main stream is HD");
        assert!(cloud.keys() >= 4, "a key from Xiaomi on every connect");
        assert_eq!(camera.counts.refused.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn opus_becomes_alaw_over_tutk() {
    let (_cloud, _camera, factory) = tutk_world(Version::S25, Sound::Opus, None).await;
    let (driver, _) = factory.connect(&request(PASSWORD, opted_in())).await.unwrap();
    plays(
        &driver,
        StreamId::Sub,
        camstead_media::VideoCodec::H265,
        Some((EngineAudio::Pcma, 16_000)),
    )
    .await;
}

#[tokio::test]
async fn a_camera_that_takes_another_key_is_refused() {
    let (_cloud, camera, factory) = tutk_world(Version::S16, Sound::None, Some("another-secret")).await;
    let r = factory.connect(&request(PASSWORD, opted_in())).await;
    assert!(r.is_err(), "the probe fails");
    assert!(camera.counts.refused.load(Ordering::SeqCst) >= 1);
    // A camera that isn't there: the stream retries, nothing else is tried.
    camera.camera.power.set_off(true);
    let (cloud2, _c2, _f2) = tutk_world(Version::S16, Sound::None, None).await;
    let ep = {
        let mut e = Endpoints::at(&cloud2.url, 9);
        e.tutk_port = 9;
        e
    };
    let f = XiaomiFactory::with_endpoints(ep);
    let driver = f
        .restore(
            "127.0.0.1",
            USER,
            PASSWORD,
            &serde_json::json!({"makerCloud": true, "did": "100000002", "model": "chuangmi.camera.ipc009", "region": "us"}),
        )
        .unwrap();
    let source = source_of(&driver, StreamId::Sub);
    source.start();
    let state = wait_state(&source, 15, |s| matches!(s, SourceState::Retrying { .. })).await;
    assert!(matches!(state, SourceState::Retrying { .. }), "{state:?}");
    source.stop();
}
