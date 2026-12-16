//! The Home Assistant driver against the fake Home Assistant (ADR 0075):
//! the token sent once and held, the cameras as channels, live video and
//! sound over its WebRTC, a snapshot, the sensors as detections, a camera
//! going unavailable, the WebSocket dropped, a restored camera.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{Detection, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_core::frames::MediaUnit;
use camstead_homeassistant::fake::{FakeHa, Options, Sound};
use camstead_homeassistant::{HaFactory, Timing};
use futures::StreamExt;
use serde_json::json;

fn factory() -> HaFactory {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    HaFactory::new(camstead_homeassistant::Options {
        timing: Timing {
            pulse: Duration::from_millis(500),
            linger: Duration::from_millis(200),
            ..Timing::default()
        },
        ..camstead_homeassistant::Options::default()
    })
}

fn req(fake: &FakeHa, token: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: fake.host(),
        username: "api-key".into(),
        password: token.into(),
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
async fn a_wrong_token_is_sent_once() {
    let fake = FakeHa::start(Options::default()).await;
    let f = factory();
    for _ in 0..3 {
        let e = f.connect(&req(&fake, "not-the-token", None)).await.err().unwrap();
        assert_eq!(e, DriverError::AuthFailed);
    }
    assert_eq!(fake.stats().refused, 1, "one login reached Home Assistant");
    assert_eq!(f.held(), 1);
    // The right token is tried at once.
    let e = f.connect(&req(&fake, &fake.token(), None)).await.err().unwrap();
    assert!(matches!(e, DriverError::ChooseChannel(_)), "{e:?}");
}

#[tokio::test]
async fn cameras_are_channels_and_one_plays_with_sound() {
    let fake = FakeHa::start(Options::default()).await;
    let f = factory();
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake, &fake.token(), None)).await else {
        panic!("no channels");
    };
    assert_eq!(device.name, "Fake Home");
    assert_eq!(device.model.as_deref(), Some("Home Assistant 2026.10.2"));
    let listed: Vec<(u8, &str, bool, Vec<Detection>)> = device
        .channels
        .iter()
        .map(|c| (c.channel, c.name.as_str(), c.online, c.capabilities.detections.clone()))
        .collect();
    assert_eq!(
        listed,
        [
            (
                0,
                "Front door",
                true,
                vec![Detection::Motion, Detection::Person, Detection::Visitor]
            ),
            (1, "Garden", true, vec![Detection::Motion]),
            (2, "Porch", false, vec![]),
        ]
    );
    // No WebRTC: refused, and nothing was offered.
    let e = f.connect(&req(&fake, &fake.token(), Some(2))).await.err().unwrap();
    assert!(matches!(e, DriverError::Unsupported(ref m) if m.contains("WebRTC")), "{e:?}");
    let (cam, info) = f.connect(&req(&fake, &fake.token(), Some(0))).await.unwrap();
    assert_eq!(
        (info.name.as_str(), info.model.as_deref()),
        ("Front door", Some("Reolink Video Doorbell PoE"))
    );
    assert_eq!(info.channel, Some(0));
    assert!(!info.extra.to_string().contains(&fake.token()), "the token isn't kept in extra");
    assert_eq!(info.extra["entity"], "camera.front_door");
    assert_eq!(cam.host(), fake.host());
    // Live: the frame source, as the media engine opens it.
    let source = cam.frame_source().expect("a frame source");
    let link = cam.stream_source(StreamId::Sub);
    assert!(link.url.starts_with("homeassistant://") && link.password.is_empty());
    let mut units = source.open(StreamId::Sub, &link).await.expect("open");
    let (mut video, mut keyframes, mut audio) = (0, 0, 0);
    let until = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < until {
        match tokio::time::timeout(Duration::from_secs(2), units.next()).await {
            Ok(Some(Ok(MediaUnit::Video { data, .. }))) => {
                video += 1;
                if camstead_cloudkeys::feed::is_keyframe(camstead_cloudkeys::VideoCodec::H264, &data) {
                    keyframes += 1;
                }
            }
            Ok(Some(Ok(MediaUnit::Audio { format, .. }))) => {
                assert_eq!(format.codec, camstead_core::frames::SoundCodec::Pcma);
                audio += 1;
            }
            other => panic!("the stream ended: {other:?}"),
        }
    }
    assert!(video >= 20 && keyframes >= 2, "{video} pictures, {keyframes} keyframes");
    assert!(audio >= 20, "{audio} sound frames (Opus to A-law)");
    // A second viewer shares the session.
    let mut main = source
        .open(StreamId::Main, &cam.stream_source(StreamId::Main))
        .await
        .expect("open main");
    assert!(matches!(main.next().await, Some(Ok(MediaUnit::Video { .. }))));
    assert_eq!(fake.stats().offers, 1, "one WebRTC session for both");
    drop((units, main));
    tokio::time::sleep(Duration::from_millis(800)).await;
    let s = fake.stats();
    assert_eq!(s.sessions_open, 0, "unsubscribing ended Home Assistant's session: {s:?}");
    // A snapshot through camera_proxy.
    let jpeg = cam.snapshot(StreamId::Main).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().refused, 0);
}

#[tokio::test]
async fn g711_passes_through() {
    let fake = FakeHa::start(Options {
        sound: Sound::Pcma,
        ..Options::default()
    })
    .await;
    let f = factory();
    let (cam, _) = f.connect(&req(&fake, &fake.token(), Some(1))).await.unwrap();
    let source = cam.frame_source().unwrap();
    let mut units = source.open(StreamId::Sub, &cam.stream_source(StreamId::Sub)).await.unwrap();
    let mut audio = 0;
    for _ in 0..80 {
        if let Some(Ok(MediaUnit::Audio { format, data, .. })) = units.next().await {
            assert_eq!((format.codec, format.rate), (camstead_core::frames::SoundCodec::Pcma, 8000));
            assert_eq!(data.len(), 160);
            audio += 1;
        }
    }
    assert!(audio > 10);
}

#[tokio::test]
async fn sensors_become_detections() {
    let fake = FakeHa::start(Options::default()).await;
    let f = factory();
    let (cam, _) = f.connect(&req(&fake, &fake.token(), Some(0))).await.unwrap();
    let mut events = cam.events().await.unwrap();
    fake.set_state("binary_sensor.front_door_person", "on");
    assert_eq!(next_set(&mut events).await, [Detection::Person].into());
    fake.ring("event.front_door_ding");
    assert_eq!(next_set(&mut events).await, [Detection::Person, Detection::Visitor].into());
    fake.set_state("binary_sensor.front_door_person", "off");
    // Off after more than the pulse: the person goes at once, the ring after its pulse.
    let mut last = next_set(&mut events).await;
    while !last.is_empty() {
        last = next_set(&mut events).await;
    }
    // Another camera's sensor isn't this one's.
    fake.set_state("binary_sensor.garden_motion", "on");
    assert!(tokio::time::timeout(Duration::from_millis(700), events.next()).await.is_err());
    // The camera going unavailable ends the stream; the hub subscribes again.
    fake.set_state("camera.front_door", "unavailable");
    assert!(tokio::time::timeout(Duration::from_secs(5), events.next()).await.unwrap().is_none());
    assert!(matches!(cam.events().await.err(), Some(DriverError::Offline(_))));
    fake.set_state("camera.front_door", "idle");
    let mut events = cam.events().await.unwrap();
    // The socket dropped: the stream ends, and a new one works.
    fake.drop_sockets();
    assert!(tokio::time::timeout(Duration::from_secs(5), events.next()).await.unwrap().is_none());
    let mut events = cam.events().await.unwrap();
    fake.set_state("binary_sensor.front_door_motion", "on");
    assert_eq!(next_set(&mut events).await, [Detection::Motion].into());
    assert_eq!(fake.stats().logins, 2);
}

#[tokio::test]
async fn a_restored_camera_uses_what_it_kept() {
    let fake = FakeHa::start(Options::default()).await;
    let f = factory();
    let (_, info) = f.connect(&req(&fake, &fake.token(), Some(1))).await.unwrap();
    let other = factory();
    let cam: Arc<dyn CameraDriver> = other.restore(&fake.host(), "api-key", &fake.token(), &info.extra).unwrap();
    let fresh = cam.refresh_info().await.unwrap().unwrap();
    assert_eq!((fresh.name.as_str(), fresh.channel), ("Garden", Some(1)));
    let mut events = cam.events().await.unwrap();
    fake.set_state("binary_sensor.garden_motion", "on");
    assert_eq!(next_set(&mut events).await, [Detection::Motion].into());
    // A token Home Assistant no longer takes: refused once, then held.
    fake.set_token("a-new-token");
    fake.drop_sockets();
    let cam = factory()
        .restore(&fake.host(), "api-key", "fake-ha-long-lived-token-0001", &info.extra)
        .unwrap();
    assert_eq!(cam.events().await.err(), Some(DriverError::AuthFailed));
    assert_eq!(cam.events().await.err(), Some(DriverError::AuthFailed));
    assert_eq!(fake.stats().refused, 1);
}

#[tokio::test]
async fn https_with_its_own_certificate_is_pinned() {
    let fake = FakeHa::start(Options {
        tls: true,
        ..Options::default()
    })
    .await;
    let f = factory();
    let (cam, info) = f.connect(&req(&fake, &fake.token(), Some(1))).await.unwrap();
    assert_eq!(info.extra["tls"], true);
    assert_eq!(info.extra["pin"].as_str(), fake.fingerprint.as_deref());
    assert!(cam.snapshot(StreamId::Main).await.is_ok());
    // Another certificate at the same address is refused.
    let mut wrong = info.extra.clone();
    wrong["pin"] = json!("00".repeat(32));
    let cam = factory().restore(&fake.host(), "api-key", &fake.token(), &wrong).unwrap();
    assert!(matches!(cam.snapshot(StreamId::Main).await, Err(DriverError::Offline(m)) if m.contains("certificate")));
    assert_eq!(fake.stats().refused, 0);
}
