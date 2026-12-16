//! The Kasa driver against the fake Kasa camera (ADR 0079): the TP-Link
//! login sent once, sysinfo's model, the stream (chunked and plain) as
//! pictures and µ-law sound, one stream at a time, the pinned certificate.

use std::sync::atomic::Ordering;
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverError, DriverFactory};
use camstead_core::frames::{FrameCodec, MediaUnit, SoundCodec};
use camstead_kasa::fake::{FakeKasa, Options as FakeOptions};
use camstead_kasa::{KasaFactory, Options, Ports};
use futures::StreamExt;
use serde_json::json;

fn factory(fake: &FakeKasa) -> KasaFactory {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    KasaFactory::new(Options {
        ports: Ports {
            stream: fake.stream_port,
            info: fake.info_port,
        },
        request: Duration::from_secs(5),
        ..Options::default()
    })
}

fn req(password: &str) -> ConnectRequest {
    ConnectRequest {
        host: "127.0.0.1".into(),
        username: "owner@example.com".into(),
        password: password.into(),
        options: json!({}),
    }
}

#[tokio::test]
async fn a_wrong_password_is_sent_once() {
    let fake = FakeKasa::start(FakeOptions::default()).await;
    let f = factory(&fake);
    for _ in 0..3 {
        assert_eq!(f.connect(&req("wrong")).await.err(), Some(DriverError::AuthFailed));
    }
    assert_eq!(fake.stats.refused.load(Ordering::Relaxed), 1);
}

async fn plays(chunked: bool) {
    let fake = FakeKasa::start(FakeOptions {
        chunked,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let (cam, info) = f.connect(&req("fake-tp-link-password-0001")).await.unwrap();
    assert_eq!((info.name.as_str(), info.model.as_deref()), ("Nursery", Some("KC120(US)")));
    assert_eq!((info.streams[0].width, info.streams[0].height), (320, 180));
    assert!(info.capabilities.audio);
    assert!(!info.extra.to_string().contains("fake-tp-link"));
    assert_eq!(info.extra["pin"].as_str(), Some(fake.fingerprint.as_str()));
    assert!(cam.single_stream(None));
    let source = cam.frame_source().unwrap();
    let link = cam.stream_source(StreamId::Main);
    assert!(link.url.starts_with("kasa://") && link.password.is_empty());
    let mut units = source.open(StreamId::Main, &link).await.unwrap();
    let (mut video, mut sound) = (0, 0);
    for _ in 0..60 {
        match units.next().await {
            Some(Ok(MediaUnit::Video { codec, .. })) => {
                assert_eq!(codec, FrameCodec::H264);
                video += 1;
            }
            Some(Ok(MediaUnit::Audio { format, data, .. })) => {
                assert_eq!((format.codec, format.rate, data.len()), (SoundCodec::Pcmu, 8000, 320));
                sound += 1;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(video >= 15 && sound >= 15, "{video} pictures, {sound} sounds");
    // One stream at a time: a second is turned away while this one plays.
    assert!(source.open(StreamId::Sub, &link).await.is_err());
    assert!(fake.stats.busy.load(Ordering::Relaxed) >= 1);
}

#[tokio::test]
async fn the_stream_plays_with_chunks() {
    plays(true).await;
}

#[tokio::test]
async fn the_stream_plays_without_chunks() {
    plays(false).await;
}

#[tokio::test]
async fn a_restored_camera_holds_to_its_certificate() {
    let fake = FakeKasa::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (_, info) = f.connect(&req("fake-tp-link-password-0001")).await.unwrap();
    let mut wrong = info.extra.clone();
    wrong["pin"] = json!("00".repeat(32));
    let cam = f
        .restore("127.0.0.1", "owner@example.com", "fake-tp-link-password-0001", &wrong)
        .unwrap();
    let source = cam.frame_source().unwrap();
    assert!(source.open(StreamId::Main, &cam.stream_source(StreamId::Main)).await.is_err());
    let cam = f
        .restore("127.0.0.1", "owner@example.com", "fake-tp-link-password-0001", &info.extra)
        .unwrap();
    let mut units = cam
        .frame_source()
        .unwrap()
        .open(StreamId::Main, &cam.stream_source(StreamId::Main))
        .await
        .unwrap();
    assert!(matches!(units.next().await, Some(Ok(_))));
}
