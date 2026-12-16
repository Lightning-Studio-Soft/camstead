//! The Flussonic driver against the fake server (ADR 0092): the probe
//! without a login, a wrong login sent once, its streams as channels over
//! pages, a disabled one refused, MSE-LD's video (H.264 with AAC, H.265)
//! as frames, a dropped session, a preview, episodes as detections, and
//! nothing of the login in what a camera keeps.

use std::time::Duration;

use camstead_core::api::{Detection, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_core::frames::{FrameCodec, MediaUnit, SoundCodec};
use camstead_flussonic::api::Timing;
use camstead_flussonic::fake::{FakeFlussonic, Options as FakeOptions, PASSWORD, USER};
use camstead_flussonic::{FlussonicFactory, Options};
use futures::StreamExt;
use serde_json::json;

fn req(host: &str, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: host.into(),
        username: USER.into(),
        password: password.into(),
        options: json!({ "channel": channel }),
    }
}

fn factory() -> FlussonicFactory {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    FlussonicFactory::new(Options {
        timing: Timing {
            poll: Duration::from_secs(1),
            streams_fresh: Duration::from_millis(200),
            // An ended episode shows for `pulse` from its start: the
            // default 5 s left the end's 10 s wait little room under load.
            pulse: Duration::from_millis(300),
            ..Timing::default()
        },
        ..Options::default()
    })
}

#[tokio::test]
async fn a_wrong_login_is_sent_once() {
    let fake = FakeFlussonic::start(FakeOptions::default()).await;
    let f = factory();
    for _ in 0..3 {
        assert_eq!(
            f.connect(&req(&fake.host(), "wrong", None)).await.err(),
            Some(DriverError::AuthFailed)
        );
    }
    assert_eq!(fake.stats().refused, 1);
    assert_eq!(f.held(), 1);
}

#[tokio::test]
async fn its_streams_are_channels_and_play() {
    let fake = FakeFlussonic::start(FakeOptions::default()).await;
    let f = factory();
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake.host(), PASSWORD, None)).await else {
        panic!("no channels");
    };
    // Over two pages, by name.
    let names: Vec<(&str, bool)> = device.channels.iter().map(|c| (c.name.as_str(), c.online)).collect();
    assert_eq!(
        names,
        [("Front door", true), ("Garage", true), ("Back yard", false), ("Attic", false)]
    );
    assert!(matches!(
        f.connect(&req(&fake.host(), PASSWORD, Some(3))).await.err(),
        Some(DriverError::Unsupported(_))
    ));
    let (cam, info) = f.connect(&req(&fake.host(), PASSWORD, Some(0))).await.unwrap();
    assert_eq!((info.name.as_str(), info.channel), ("Front door", Some(0)));
    assert_eq!((info.streams[0].codec.as_str(), info.streams[0].width), ("h264", 320));
    assert!(info.capabilities.audio && info.capabilities.snapshot);
    assert_eq!(info.extra["stream"], "cam1");
    assert!(!info.extra.to_string().contains(PASSWORD));
    let source = cam.frame_source().unwrap();
    let link = cam.stream_source(StreamId::Main);
    assert!(link.password.is_empty());
    let mut units = source.open(StreamId::Main, &link).await.unwrap();
    let (mut video, mut sound) = (0, 0);
    while video < 25 || sound < 5 {
        match tokio::time::timeout(Duration::from_secs(5), units.next()).await {
            Ok(Some(Ok(MediaUnit::Video { codec, .. }))) => {
                assert_eq!(codec, FrameCodec::H264);
                video += 1;
            }
            Ok(Some(Ok(MediaUnit::Audio { format, .. }))) => {
                assert_eq!(format.codec, SoundCodec::Aac);
                sound += 1;
            }
            other => panic!("{other:?} after {video} pictures, {sound} sounds"),
        }
    }
    // The session dropped: the feed ends (the engine connects again).
    fake.drop_sessions();
    let mut ended = false;
    for _ in 0..50 {
        match tokio::time::timeout(Duration::from_secs(5), units.next()).await {
            Ok(Some(Ok(_))) => continue,
            _ => {
                ended = true;
                break;
            }
        }
    }
    assert!(ended);
    let jpeg = cam.snapshot(StreamId::Main).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    // Every session carried the login, nothing else of it.
    assert!(fake.stats().ws_auth.iter().all(|a| a.starts_with("Basic ")));
}

#[tokio::test]
async fn hevc_without_sound() {
    let fake = FakeFlussonic::start(FakeOptions::default()).await;
    let (cam, info) = factory().connect(&req(&fake.host(), PASSWORD, Some(1))).await.unwrap();
    assert_eq!((info.streams[0].codec.as_str(), info.capabilities.audio), ("h265", false));
    let source = cam.frame_source().unwrap();
    let mut units = source.open(StreamId::Main, &cam.stream_source(StreamId::Main)).await.unwrap();
    for _ in 0..10 {
        match tokio::time::timeout(Duration::from_secs(5), units.next()).await {
            Ok(Some(Ok(MediaUnit::Video { codec, .. }))) => assert_eq!(codec, FrameCodec::H265),
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn episodes_are_detections() {
    let fake = FakeFlussonic::start(FakeOptions::default()).await;
    // An episode from before isn't news.
    fake.motion("cam1", true, "motion");
    fake.motion("cam1", false, "motion");
    let (cam, _) = factory().connect(&req(&fake.host(), PASSWORD, Some(0))).await.unwrap();
    let mut events = cam.events().await.unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(1500), events.next()).await.is_err());
    fake.motion("cam1", true, "face");
    let got = tokio::time::timeout(Duration::from_secs(5), events.next()).await.unwrap().unwrap();
    assert_eq!(got, DriverEvent::Detections([Detection::Person].into()));
    // Another stream's episode isn't this one's.
    fake.motion("cam2", true, "motion");
    fake.motion("cam1", false, "face");
    let got = tokio::time::timeout(Duration::from_secs(10), events.next()).await.unwrap().unwrap();
    assert_eq!(got, DriverEvent::Detections(Default::default()));
}
