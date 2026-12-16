//! The Blue Iris driver against the fake Blue Iris (ADR 0078) and
//! `camstead_rtsps`' fake camera as its RTSP server: the login's answer
//! (never the password), a wrong one sent once, the cameras as channels
//! (groups and cycles left out, a disabled one refused), the RTSP link and
//! login, a snapshot, motion and an AI alert as detections, an ended
//! session, PTZ presets, a real User-Agent on every request.

use std::collections::BTreeSet;
use std::time::Duration;

use camstead_blueiris::fake::{FakeBlueIris, Options};
use camstead_blueiris::{BlueIrisFactory, Timing};
use camstead_core::api::{Detection, PtzRequest, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_rtsps::fake::{Codec, FakeCamera};
use futures::StreamExt;
use serde_json::json;

const PASS: &str = "fake-blueiris-password-0001";

async fn setup() -> (FakeBlueIris, FakeCamera) {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let cam = FakeCamera::start(camstead_rtsps::fake::Options {
        plain: true,
        username: "camstead".into(),
        password: PASS.into(),
        streams: vec![("/door".into(), Codec::H264), ("/drive".into(), Codec::H265)],
        ..camstead_rtsps::fake::Options::default()
    })
    .await;
    (FakeBlueIris::start(Options::default()).await, cam)
}

fn factory(cam: &FakeCamera) -> BlueIrisFactory {
    BlueIrisFactory::new(camstead_blueiris::Options {
        timing: Timing {
            poll: Duration::from_millis(200),
            pulse: Duration::from_millis(400),
            ..Timing::default()
        },
        rtsp_port: Some(cam.port()),
        ..camstead_blueiris::Options::default()
    })
}

fn req(bi: &FakeBlueIris, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: bi.host(),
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
    let (bi, cam) = setup().await;
    let f = factory(&cam);
    for _ in 0..3 {
        assert_eq!(f.connect(&req(&bi, "wrong", None)).await.err(), Some(DriverError::AuthFailed));
    }
    let s = bi.stats();
    assert_eq!((s.refused, s.banned, s.bad_agents), (1, false, 0));
}

#[tokio::test]
async fn cameras_are_channels_and_play_with_the_user() {
    let (bi, cam) = setup().await;
    let f = factory(&cam);
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&bi, PASS, None)).await else {
        panic!("no channels");
    };
    let listed: Vec<(u8, &str, bool)> = device.channels.iter().map(|c| (c.channel, c.name.as_str(), c.online)).collect();
    assert_eq!(listed, [(0, "Front door", true), (1, "Driveway", true), (2, "Old garage", false)]);
    assert!(matches!(
        f.connect(&req(&bi, PASS, Some(2))).await.err(),
        Some(DriverError::Unsupported(_))
    ));
    let (driver, info) = f.connect(&req(&bi, PASS, Some(1))).await.unwrap();
    assert_eq!((info.name.as_str(), info.streams[0].codec.as_str()), ("Driveway", "h265"));
    assert!(!info.extra.to_string().contains(PASS));
    let src = driver.stream_source(StreamId::Main);
    assert_eq!(src.url, format!("rtsp://127.0.0.1:{}/drive", cam.port()));
    assert_eq!((src.username.as_str(), src.password.as_str()), ("camstead", PASS));
    assert!(driver.single_stream(None));
    assert!(driver.snapshot(StreamId::Main).await.unwrap().starts_with(&[0xff, 0xd8]));
    driver.ptz(&PtzRequest::Preset { preset: 3 }).await.unwrap();
    assert_eq!(bi.stats().ptz, [json!({ "camera": "drive", "button": 103 })]);
    assert_eq!(bi.stats().bad_agents, 0);
}

#[tokio::test]
async fn motion_and_alerts_become_detections() {
    let (bi, cam) = setup().await;
    bi.alert("door", "person:70%");
    let f = factory(&cam);
    let (driver, _) = f.connect(&req(&bi, PASS, Some(0))).await.unwrap();
    let mut events = driver.events().await.unwrap();
    // The old alert isn't news.
    assert!(tokio::time::timeout(Duration::from_millis(700), events.next()).await.is_err());
    bi.motion("door", true);
    assert_eq!(next_set(&mut events).await, [Detection::Motion].into());
    bi.motion("door", false);
    assert!(next_set(&mut events).await.is_empty());
    bi.alert("door", "person:87%,car:51%");
    assert_eq!(next_set(&mut events).await, [Detection::Person, Detection::Vehicle].into());
    assert!(next_set(&mut events).await.is_empty());
    // Another camera's isn't this one's; a session Blue Iris ended is
    // opened again, without a wrong try.
    bi.alert("drive", "dog:90%");
    bi.expire_sessions();
    bi.alert("door", "dog:66%");
    assert_eq!(next_set(&mut events).await, [Detection::Pet].into());
    assert_eq!(bi.stats().refused, 0);
}
