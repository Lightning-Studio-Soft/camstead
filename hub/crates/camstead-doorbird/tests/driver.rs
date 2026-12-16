//! The DoorBird driver against the fake DoorBird (ADR 0080) and
//! `camstead_rtsps`' fake camera as its RTSP: the login sent once, the
//! API's own lock said apart, the best RTSP path, the API's sound merged
//! with RTSP's video, presses and motion, talk, a second between
//! requests, and never a call outside the few it makes.

use std::collections::BTreeSet;
use std::time::Duration;

use camstead_core::api::{Detection, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_core::frames::{FrameCodec, MediaUnit, SoundCodec};
use camstead_doorbird::fake::{FakeDoorbird, JPEG, Options as FakeOptions};
use camstead_doorbird::{DoorbirdFactory, Options, Ports, Timing};
use camstead_rtsps::fake::{Codec, FakeCamera};
use futures::StreamExt;
use serde_json::json;

const USER: &str = "abcdef0001";
const PASS: &str = "fake-doorbird-password-0001";

async fn setup(opts: FakeOptions) -> (FakeDoorbird, FakeCamera) {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let cam = FakeCamera::start(camstead_rtsps::fake::Options {
        plain: true,
        username: USER.into(),
        password: PASS.into(),
        streams: vec![
            ("/mpeg/720p/media.amp".into(), Codec::H264),
            ("/mpeg/media.amp".into(), Codec::H264),
        ],
        audio: false,
        ..camstead_rtsps::fake::Options::default()
    })
    .await;
    (FakeDoorbird::start(opts).await, cam)
}

fn factory(door: &FakeDoorbird, cam: &FakeCamera) -> DoorbirdFactory {
    DoorbirdFactory::new(Options {
        ports: Ports {
            http: door.port(),
            // Nothing there: HTTPS is tried first, then plain HTTP at home.
            https: 1,
            rtsp: cam.port(),
        },
        timing: Timing {
            pace: Duration::from_millis(150),
            pulse: Duration::from_millis(400),
            ..Timing::default()
        },
        ..Options::default()
    })
}

fn req(password: &str) -> ConnectRequest {
    ConnectRequest {
        host: "127.0.0.1".into(),
        username: USER.into(),
        password: password.into(),
        options: json!({}),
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
    let (door, cam) = setup(FakeOptions::default()).await;
    let f = factory(&door, &cam);
    for _ in 0..3 {
        assert_eq!(f.connect(&req("wrong")).await.err(), Some(DriverError::AuthFailed));
    }
    assert_eq!(door.stats().refused, 1);
    assert_eq!(f.held(), 1);
}

#[tokio::test]
async fn the_apis_own_lock_is_said_apart() {
    let (door, cam) = setup(FakeOptions {
        lock_after: 1,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&door, &cam);
    assert_eq!(f.connect(&req("wrong")).await.err(), Some(DriverError::AuthFailed));
    assert_eq!(f.connect(&req(PASS)).await.err(), Some(DriverError::LockedOut(Some(60))));
    // The probe without a login is answered 423 too.
    assert_eq!(door.stats().refused, 1);
    assert!(door.stats().locked >= 1);
}

#[tokio::test]
async fn adds_with_its_best_stream_and_sound() {
    let (door, cam) = setup(FakeOptions::default()).await;
    let f = factory(&door, &cam);
    let (driver, info) = f.connect(&req(PASS)).await.unwrap();
    assert_eq!(info.model.as_deref(), Some("DoorBird D1101V"));
    assert_eq!(info.firmware.as_deref(), Some("000136 build 55870439"));
    assert_eq!(info.serial.as_deref(), Some("1CCAE3FA0001"));
    assert_eq!(info.extra["main"], "/mpeg/720p/media.amp");
    assert_eq!(info.extra["sub"], "/mpeg/media.amp");
    assert_eq!(info.extra["sound"], true);
    assert_eq!(info.extra["tls"], false);
    assert!(!info.extra.to_string().contains(PASS));
    assert!(info.capabilities.audio && info.capabilities.talk && info.capabilities.snapshot);
    assert_eq!(info.capabilities.detections, vec![Detection::Visitor, Detection::Motion]);
    assert_eq!(driver.snapshot(StreamId::Main).await.unwrap().as_ref(), JPEG);
    let s = door.stats();
    assert!(s.others.is_empty(), "{:?}", s.others);
    assert!(s.min_gap_ms.unwrap() >= 120, "{:?}", s.min_gap_ms);
    // The 1080p path was asked first and isn't there.
    assert!(cam.seen().requests.iter().any(|r| r.contains("/mpeg/1080p/media.amp")));
}

#[tokio::test]
async fn the_feed_has_its_video_and_the_apis_sound() {
    let (door, cam) = setup(FakeOptions::default()).await;
    let f = factory(&door, &cam);
    let (driver, _) = f.connect(&req(PASS)).await.unwrap();
    let source = driver.frame_source().unwrap();
    let link = driver.stream_source(StreamId::Sub);
    assert!(link.password.is_empty());
    let mut units = source.open(StreamId::Sub, &link).await.unwrap();
    let (mut video, mut sound) = (0, 0);
    for _ in 0..80 {
        match tokio::time::timeout(Duration::from_secs(5), units.next()).await {
            Ok(Some(Ok(MediaUnit::Video { codec, .. }))) => {
                assert_eq!(codec, FrameCodec::H264);
                video += 1;
            }
            Ok(Some(Ok(MediaUnit::Audio { format, .. }))) => {
                assert_eq!((format.codec, format.rate), (SoundCodec::Pcmu, 8000));
                sound += 1;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(video >= 10 && sound >= 30, "{video} pictures, {sound} sounds");
    assert!(door.stats().sounds >= 2, "one at the add, one for the feed");
}

#[tokio::test]
async fn presses_ring_and_motion_shows() {
    let (door, cam) = setup(FakeOptions::default()).await;
    let f = factory(&door, &cam);
    let (driver, _) = f.connect(&req(PASS)).await.unwrap();
    let mut events = driver.events().await.unwrap();
    door.ring();
    assert_eq!(next_set(&mut events).await, BTreeSet::from([Detection::Visitor]));
    // The press shows for the pulse, then clears.
    assert_eq!(next_set(&mut events).await, BTreeSet::new());
    door.set_motion(true);
    assert_eq!(next_set(&mut events).await, BTreeSet::from([Detection::Motion]));
    door.set_motion(false);
    assert_eq!(next_set(&mut events).await, BTreeSet::new());
    assert_eq!(door.stats().monitors, 1);
    assert!(door.stats().others.is_empty());
}

#[tokio::test]
async fn talk_reaches_the_speaker() {
    let (door, cam) = setup(FakeOptions::default()).await;
    let f = factory(&door, &cam);
    let (driver, _) = f.connect(&req(PASS)).await.unwrap();
    let mut talk = driver.open_talk().await.unwrap();
    assert_eq!(talk.sample_rate(), 8000);
    let mut n = 0u64;
    for _ in 0..50 {
        let piece: Vec<i16> = (0..160)
            .map(|_| {
                n += 1;
                (8000.0 * (2.0 * std::f64::consts::PI * 600.0 * n as f64 / 8000.0).sin()) as i16
            })
            .collect();
        talk.send_pcm(&piece).await.unwrap();
    }
    talk.close().await;
    for _ in 0..50 {
        if door.stats().talk_bytes >= 8000 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let s = door.stats();
    assert_eq!(s.talks, 1);
    assert!(s.talk_bytes >= 8000, "{}", s.talk_bytes);
    assert!((s.talk_hz - 600.0).abs() < 30.0, "{}", s.talk_hz);
    assert!(s.others.is_empty());
}
