//! The Frigate driver against the fake Frigate (ADR 0077) and
//! `camstead_rtsps`' fake camera as go2rtc's restream: a wrong password
//! sent once, the cameras as channels (one without a restream, one off),
//! live main and sub streams with go2rtc's login, a snapshot, objects and
//! motion from the WebSocket, a token Frigate stopped taking, the open
//! port without a login, nothing secret in `extra`.

use std::collections::BTreeSet;
use std::time::Duration;

use camstead_core::api::{Detection, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_core::frames::MediaUnit;
use camstead_frigate::fake::{FakeFrigate, Options};
use camstead_frigate::{FrigateFactory, Timing};
use camstead_rtsps::fake::{Codec, FakeCamera};
use futures::StreamExt;
use serde_json::json;

async fn setup(open: bool) -> (FakeFrigate, FakeCamera) {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let cam = FakeCamera::start(camstead_rtsps::fake::Options {
        plain: true,
        username: "go2rtc".into(),
        password: "fake-go2rtc-rtsp-0001".into(),
        streams: vec![
            ("/front_door".into(), Codec::H264),
            ("/front_door_sub".into(), Codec::H264),
            ("/yard".into(), Codec::H265),
        ],
        ..camstead_rtsps::fake::Options::default()
    })
    .await;
    let frigate = FakeFrigate::start(Options {
        rtsp_port: cam.port(),
        open,
        ..Options::default()
    })
    .await;
    (frigate, cam)
}

fn factory() -> FrigateFactory {
    FrigateFactory::new(camstead_frigate::Options {
        timing: Timing {
            pulse: Duration::from_millis(400),
            ..Timing::default()
        },
        ..camstead_frigate::Options::default()
    })
}

fn req(f: &FakeFrigate, user: &str, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: f.host(),
        username: user.into(),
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

const PASS: &str = "fake-frigate-password-0001";

#[tokio::test]
async fn a_wrong_password_is_sent_once() {
    let (f, _cam) = setup(false).await;
    let fac = factory();
    for _ in 0..3 {
        assert_eq!(
            fac.connect(&req(&f, "viewer", "wrong", None)).await.err(),
            Some(DriverError::AuthFailed)
        );
    }
    assert_eq!(f.stats().refused, 1);
    // No password where Frigate asks for one: nothing sent, a login asked for.
    assert_eq!(fac.connect(&req(&f, "viewer", "", None)).await.err(), Some(DriverError::AuthFailed));
    assert_eq!(f.stats().refused, 1);
}

#[tokio::test]
async fn cameras_are_channels_and_both_streams_play() {
    let (f, cam) = setup(false).await;
    let fac = factory();
    let Err(DriverError::ChooseChannel(device)) = fac.connect(&req(&f, "viewer", PASS, None)).await else {
        panic!("no channels");
    };
    assert_eq!(device.model.as_deref(), Some("Frigate 0.18.2-fake"));
    let listed: Vec<(u8, &str, bool)> = device.channels.iter().map(|c| (c.channel, c.name.as_str(), c.online)).collect();
    assert_eq!(
        listed,
        [
            (0, "Attic", false),
            (1, "Front door", true),
            (2, "Garage", false),
            (3, "Yard", true)
        ]
    );
    assert!(
        matches!(fac.connect(&req(&f, "viewer", PASS, Some(2))).await.err(), Some(DriverError::Unsupported(m)) if m.contains("restream"))
    );
    assert!(matches!(
        fac.connect(&req(&f, "viewer", PASS, Some(0))).await.err(),
        Some(DriverError::Unsupported(_))
    ));
    let (driver, info) = fac.connect(&req(&f, "viewer", PASS, Some(1))).await.unwrap();
    assert_eq!(info.name, "Front door");
    assert_eq!(
        info.capabilities.detections,
        [Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Pet]
    );
    let extra = info.extra.to_string();
    assert!(
        !extra.contains(PASS) && !extra.contains("fake-go2rtc") && !extra.contains("eyJ"),
        "{extra}"
    );
    let source = driver.frame_source().unwrap();
    for stream in [StreamId::Main, StreamId::Sub] {
        let mut units = source.open(stream, &driver.stream_source(stream)).await.unwrap();
        let mut pictures = 0;
        for _ in 0..15 {
            if let Some(Ok(MediaUnit::Video { .. })) = units.next().await {
                pictures += 1;
            }
        }
        assert!(pictures >= 10, "{stream:?}");
    }
    let paths: Vec<String> = cam.seen().requests.iter().filter(|r| r.starts_with("PLAY")).cloned().collect();
    assert!(
        paths.iter().any(|p| p.contains("/front_door_sub")) && paths.iter().any(|p| p.contains("/front_door ")),
        "{paths:?}"
    );
    assert!(driver.snapshot(StreamId::Main).await.unwrap().starts_with(&[0xff, 0xd8]));
}

#[tokio::test]
async fn objects_and_motion_from_the_websocket() {
    let (f, _cam) = setup(false).await;
    let fac = factory();
    let (driver, _) = fac.connect(&req(&f, "viewer", PASS, Some(1))).await.unwrap();
    let mut events = driver.events().await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    f.event("front_door", "person", "new");
    assert_eq!(next_set(&mut events).await, [Detection::Person].into());
    f.motion("front_door", true);
    assert_eq!(next_set(&mut events).await, [Detection::Motion, Detection::Person].into());
    f.event("front_door", "person", "end");
    f.motion("front_door", false);
    let mut last = next_set(&mut events).await;
    while !last.is_empty() {
        last = next_set(&mut events).await;
    }
    // Another camera's isn't this one's; one feed for both cameras.
    let (yard, _) = fac.connect(&req(&f, "viewer", PASS, Some(3))).await.unwrap();
    let mut yard_events = yard.events().await.unwrap();
    f.event("yard", "car", "new");
    assert_eq!(next_set(&mut yard_events).await, [Detection::Vehicle].into());
    assert!(tokio::time::timeout(Duration::from_millis(600), events.next()).await.is_err());
    assert_eq!(f.stats().socket_opens, 1);
    // Frigate stops taking the token: logged in again, no wrong try.
    f.revoke_tokens();
    f.drop_sockets();
    assert!(tokio::time::timeout(Duration::from_secs(5), events.next()).await.unwrap().is_none());
    let mut events = driver.events().await.unwrap();
    f.event("front_door", "dog", "new");
    assert_eq!(next_set(&mut events).await, [Detection::Pet].into());
    assert_eq!((f.stats().refused, f.stats().logins), (0, 2));
}

#[tokio::test]
async fn the_open_port_needs_no_login() {
    let (f, _cam) = setup(true).await;
    let (driver, _) = factory().connect(&req(&f, "viewer", "", Some(3))).await.unwrap();
    let mut units = driver
        .frame_source()
        .unwrap()
        .open(StreamId::Sub, &driver.stream_source(StreamId::Sub))
        .await
        .unwrap();
    assert!(matches!(
        units.next().await,
        Some(Ok(MediaUnit::Video {
            codec: camstead_core::frames::FrameCodec::H265,
            ..
        }))
    ));
    assert_eq!(f.stats().logins, 0);
}
