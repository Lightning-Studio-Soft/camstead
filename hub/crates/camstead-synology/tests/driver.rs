//! The Synology driver against the fake Surveillance Station (ADR 0076) and
//! `camstead_rtsps`' fake camera as its RTSP server: a wrong password sent
//! once, the cameras as channels, a disabled one refused, live video read
//! at a fresh live view path at the address the owner typed, a snapshot,
//! motion recordings as detections, a session that ended, a restored
//! camera, nothing secret in `extra`.

use std::collections::BTreeSet;
use std::time::Duration;

use camstead_core::api::{Detection, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_core::frames::MediaUnit;
use camstead_rtsps::fake::{Codec, FakeCamera};
use camstead_synology::fake::{FakeSynology, Options};
use camstead_synology::{SynologyFactory, Timing};
use futures::StreamExt;
use serde_json::json;

const KEY: &str = "fa11fa11fa11fa11fa11fa11fa11fa11";

async fn setup() -> (FakeSynology, FakeCamera) {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let cam = FakeCamera::start(camstead_rtsps::fake::Options {
        plain: true,
        username: "camstead".into(),
        password: KEY.into(),
        streams: vec![("/Sms=1.unicast".into(), Codec::H264), ("/Sms=4.unicast".into(), Codec::H265)],
        ..camstead_rtsps::fake::Options::default()
    })
    .await;
    let nas = FakeSynology::start(Options {
        rtsp_port: cam.port(),
        fixed_key: Some(KEY.into()),
        ..Options::default()
    })
    .await;
    (nas, cam)
}

fn factory() -> SynologyFactory {
    SynologyFactory::new(camstead_synology::Options {
        timing: Timing {
            poll: Duration::from_millis(200),
            pulse: Duration::from_millis(400),
            ..Timing::default()
        },
        ..camstead_synology::Options::default()
    })
}

fn req(nas: &FakeSynology, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: nas.host(),
        username: "camstead".into(),
        password: password.into(),
        options: json!({ "channel": channel }),
    }
}

async fn next_set(events: &mut futures::stream::BoxStream<'static, DriverEvent>) -> BTreeSet<Detection> {
    match tokio::time::timeout(Duration::from_secs(5), events.next()).await {
        Ok(Some(DriverEvent::Detections(d))) => d,
        other => panic!("no detections: {other:?}"),
    }
}

#[tokio::test]
async fn a_wrong_password_is_sent_once() {
    let (nas, _cam) = setup().await;
    let f = factory();
    for _ in 0..3 {
        assert_eq!(f.connect(&req(&nas, "wrong", None)).await.err(), Some(DriverError::AuthFailed));
    }
    assert_eq!(nas.stats().refused, 1);
    assert!(matches!(
        f.connect(&req(&nas, "fake-dsm-password-0001", None)).await.err(),
        Some(DriverError::ChooseChannel(_))
    ));
}

#[tokio::test]
async fn cameras_are_channels_and_one_plays() {
    let (nas, cam) = setup().await;
    let f = factory();
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&nas, "fake-dsm-password-0001", None)).await else {
        panic!("no channels");
    };
    let listed: Vec<(u8, &str, bool, Option<&str>)> = device
        .channels
        .iter()
        .map(|c| (c.channel, c.name.as_str(), c.online, c.model.as_deref()))
        .collect();
    assert_eq!(
        listed,
        [
            (0, "Driveway", true, Some("Hikvision DS-2CD2143G2-I")),
            (1, "Garden", true, Some("Reolink RLC-810A")),
            (2, "Old shed", false, Some("Foscam FI9805W")),
        ]
    );
    assert!(matches!(
        f.connect(&req(&nas, "fake-dsm-password-0001", Some(2))).await.err(),
        Some(DriverError::Unsupported(_))
    ));
    let (driver, info) = f.connect(&req(&nas, "fake-dsm-password-0001", Some(1))).await.unwrap();
    assert_eq!((info.name.as_str(), info.streams[0].codec.as_str()), ("Garden", "h265"));
    assert!(!info.extra.to_string().contains(KEY) && !info.extra.to_string().contains("password"));
    assert!(driver.single_stream(None));
    // Live: a fresh path, at 127.0.0.1 (the path named 192.0.2.10).
    let paths = nas.stats().live_paths;
    let source = driver.frame_source().unwrap();
    let mut units = source.open(StreamId::Main, &driver.stream_source(StreamId::Main)).await.unwrap();
    let mut pictures = 0;
    for _ in 0..20 {
        if let Some(Ok(MediaUnit::Video { codec, .. })) = units.next().await {
            assert_eq!(codec, camstead_core::frames::FrameCodec::H265);
            pictures += 1;
        }
    }
    assert!(pictures >= 10);
    assert_eq!(nas.stats().live_paths, paths + 1, "a live view path asked for at the connect");
    assert!(cam.seen().describes >= 2);
    let jpeg = driver.snapshot(StreamId::Main).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
}

#[tokio::test]
async fn motion_recordings_become_detections() {
    let (nas, _cam) = setup().await;
    nas.motion(1, true);
    nas.motion(1, false);
    let f = factory();
    let (driver, _) = f.connect(&req(&nas, "fake-dsm-password-0001", Some(0))).await.unwrap();
    let mut events = driver.events().await.unwrap();
    // The old recording isn't news; a new one is.
    tokio::time::sleep(Duration::from_millis(500)).await;
    nas.motion(1, true);
    assert_eq!(next_set(&mut events).await, [Detection::Motion].into());
    nas.motion(1, false);
    assert!(next_set(&mut events).await.is_empty());
    // Another camera's isn't this one's.
    nas.motion(4, true);
    assert!(tokio::time::timeout(Duration::from_millis(800), events.next()).await.is_err());
    // A session that ended: logged in again, no new try of a wrong password.
    let logins = nas.stats().logins;
    nas.expire_sessions();
    nas.motion(1, true);
    assert_eq!(next_set(&mut events).await, [Detection::Motion].into());
    assert_eq!(nas.stats().logins, logins + 1);
    assert_eq!(nas.stats().refused, 0);
}

#[tokio::test]
async fn a_restored_camera_uses_what_it_kept() {
    let (nas, _cam) = setup().await;
    let (_, info) = factory().connect(&req(&nas, "fake-dsm-password-0001", Some(0))).await.unwrap();
    let driver = factory()
        .restore(&nas.host(), "camstead", "fake-dsm-password-0001", &info.extra)
        .unwrap();
    let fresh = driver.refresh_info().await.unwrap().unwrap();
    assert_eq!((fresh.name.as_str(), fresh.channel), ("Driveway", Some(0)));
    let source = driver.frame_source().unwrap();
    let mut units = source.open(StreamId::Sub, &driver.stream_source(StreamId::Sub)).await.unwrap();
    assert!(matches!(units.next().await, Some(Ok(_))));
}

#[tokio::test]
async fn https_with_the_nas_s_own_certificate() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let nas = FakeSynology::start(Options {
        tls: true,
        fixed_key: Some(KEY.into()),
        ..Options::default()
    })
    .await;
    let Err(DriverError::ChooseChannel(_)) = factory().connect(&req(&nas, "fake-dsm-password-0001", None)).await else {
        panic!("over HTTPS");
    };
}
