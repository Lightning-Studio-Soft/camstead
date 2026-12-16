//! The bubble driver against the fake device (ADR 0081): the login sent
//! once, a recorder's inputs as channels, a camera's main (H.265) and sub
//! (H.264) streams with A-law sound, the ports tried when none is typed,
//! and "too many viewers" said apart.

use std::sync::atomic::Ordering;
use std::time::Duration;

use camstead_bubble::fake::{FakeBubble, Options as FakeOptions};
use camstead_bubble::{BubbleFactory, Options};
use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverError, DriverFactory};
use camstead_core::frames::{FrameCodec, MediaUnit, SoundCodec};
use futures::StreamExt;
use serde_json::json;

const PASS: &str = "fake-bubble-0001";

fn req(host: &str, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: host.into(),
        username: String::new(),
        password: password.into(),
        options: json!({ "channel": channel }),
    }
}

#[tokio::test]
async fn a_wrong_password_is_sent_once() {
    let fake = FakeBubble::start(FakeOptions::default()).await;
    let f = BubbleFactory::default();
    for _ in 0..3 {
        assert_eq!(
            f.connect(&req(&fake.host(), "wrong", None)).await.err(),
            Some(DriverError::AuthFailed)
        );
    }
    assert_eq!(fake.stats.refused.load(Ordering::SeqCst), 1);
    assert_eq!(f.held(), 1);
}

#[tokio::test]
async fn a_recorders_inputs_are_channels() {
    let fake = FakeBubble::start(FakeOptions::default()).await;
    let f = BubbleFactory::default();
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake.host(), PASS, None)).await else {
        panic!("no channels");
    };
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Channel 1", "Channel 2", "Channel 3", "Channel 4"]);
    let (_, info) = f.connect(&req(&fake.host(), PASS, Some(2))).await.unwrap();
    assert_eq!((info.name.as_str(), info.channel), ("Channel 3", Some(2)));
    assert!(info.capabilities.audio);
    assert_eq!((info.streams[0].width, info.streams[0].height), (320, 180));
    assert_eq!(info.extra["channel"], 2);
    assert!(!info.extra.to_string().contains(PASS));
    assert!(fake.opened().contains(&(2, 0)));
    assert!(matches!(
        f.connect(&req(&fake.host(), PASS, Some(9))).await.err(),
        Some(DriverError::Unsupported(_))
    ));
}

#[tokio::test]
async fn a_cameras_streams_play_with_sound() {
    let fake = FakeBubble::start(FakeOptions {
        inputs: 1,
        h265_main: true,
        padded: false,
        ..FakeOptions::default()
    })
    .await;
    // No port typed: 80 isn't there, the next is.
    let f = BubbleFactory::new(Options {
        ports: vec![1, fake.addr.port()],
        ..Options::default()
    });
    let (cam, info) = f.connect(&req("127.0.0.1", PASS, None)).await.unwrap();
    assert_eq!(info.channel, None);
    assert_eq!(info.extra["port"], fake.addr.port());
    assert_eq!((info.streams[0].codec.as_str(), info.streams[1].codec.as_str()), ("h265", "h264"));
    assert!(!cam.single_stream(None));
    let source = cam.frame_source().unwrap();
    for (stream, want) in [(StreamId::Main, FrameCodec::H265), (StreamId::Sub, FrameCodec::H264)] {
        let link = cam.stream_source(stream);
        assert!(link.password.is_empty());
        let mut units = source.open(stream, &link).await.unwrap();
        let (mut video, mut sound) = (0, 0);
        for _ in 0..40 {
            match tokio::time::timeout(Duration::from_secs(5), units.next()).await {
                Ok(Some(Ok(MediaUnit::Video { codec, .. }))) => {
                    assert_eq!(codec, want);
                    video += 1;
                }
                Ok(Some(Ok(MediaUnit::Audio { format, .. }))) => {
                    assert_eq!((format.codec, format.rate), (SoundCodec::Pcma, 8000));
                    sound += 1;
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(video >= 10 && sound >= 10, "{video} pictures, {sound} sounds");
    }
    assert!(fake.opened().contains(&(0, 1)));
}

#[tokio::test]
async fn too_many_viewers_is_said_apart() {
    let fake = FakeBubble::start(FakeOptions {
        inputs: 1,
        max_viewers: 1,
        ..FakeOptions::default()
    })
    .await;
    let f = BubbleFactory::default();
    let (cam, _) = f.connect(&req(&fake.host(), PASS, None)).await.unwrap();
    let source = cam.frame_source().unwrap();
    let mut first = source.open(StreamId::Main, &cam.stream_source(StreamId::Main)).await.unwrap();
    assert!(matches!(first.next().await, Some(Ok(_))));
    let second = source.open(StreamId::Sub, &cam.stream_source(StreamId::Sub)).await;
    assert!(second.is_err());
    assert!(fake.stats.too_many.load(Ordering::SeqCst) >= 1);
    // Not a refused login: nothing held.
    assert_eq!(f.held(), 0);
}

// ESeeCloud's newer stream (ADR 0090): `/livestream/11` and `/12` with
// Basic auth, the description, `$` packets of RTP, the picture.

#[tokio::test]
async fn the_newer_stream_takes_the_login_once() {
    let fake = FakeBubble::start(FakeOptions {
        livestream: true,
        inputs: 1,
        ..FakeOptions::default()
    })
    .await;
    let f = BubbleFactory::default();
    for _ in 0..3 {
        assert_eq!(
            f.connect(&req(&fake.host(), "wrong", None)).await.err(),
            Some(DriverError::AuthFailed)
        );
    }
    assert_eq!(fake.stats.refused.load(Ordering::SeqCst), 1);
    assert_eq!(f.held(), 1);
}

#[tokio::test]
async fn the_newer_stream_plays_main_and_sub_with_sound() {
    for chunked in [false, true] {
        let fake = FakeBubble::start(FakeOptions {
            livestream: true,
            inputs: 1,
            h265_main: true,
            chunked,
            ..FakeOptions::default()
        })
        .await;
        let f = BubbleFactory::default();
        let (cam, info) = f.connect(&req(&fake.host(), PASS, None)).await.unwrap();
        assert_eq!(info.extra["proto"], "livestream");
        assert_eq!(info.channel, None);
        assert!(info.capabilities.audio && info.capabilities.snapshot);
        assert_eq!((info.streams[0].codec.as_str(), info.streams[1].codec.as_str()), ("h265", "h264"));
        assert_eq!((info.streams[0].width, info.streams[0].height), (320, 180));
        assert!(!info.extra.to_string().contains(PASS));
        assert!(!cam.single_stream(None));
        let source = cam.frame_source().unwrap();
        for (stream, want) in [(StreamId::Main, FrameCodec::H265), (StreamId::Sub, FrameCodec::H264)] {
            let link = cam.stream_source(stream);
            assert!(link.password.is_empty() && !link.url.contains(PASS));
            let mut units = source.open(stream, &link).await.unwrap();
            let (mut video, mut sound) = (0, 0);
            // The fake's clock wraps its 32 bits 1.5 s in: stamps go on.
            let mut last_video = None;
            // 10 pictures a second, sound in 40 ms pieces.
            for _ in 0..100 {
                match tokio::time::timeout(Duration::from_secs(5), units.next()).await {
                    Ok(Some(Ok(MediaUnit::Video { codec, ts90k, .. }))) => {
                        assert_eq!(codec, want);
                        if let Some(l) = last_video {
                            assert!(ts90k > l, "{ts90k} after {l}");
                        }
                        last_video = Some(ts90k);
                        video += 1;
                    }
                    Ok(Some(Ok(MediaUnit::Audio { format, .. }))) => {
                        assert_eq!((format.codec, format.rate), (SoundCodec::Pcma, 8000));
                        sound += 1;
                    }
                    other => panic!("{other:?}"),
                }
            }
            assert!(video >= 20 && sound >= 10, "{video} pictures, {sound} sounds (chunked {chunked})");
        }
        assert!(fake.opened().contains(&(0, 0)) && fake.opened().contains(&(0, 1)));
        let jpeg = cam.snapshot(StreamId::Main).await.unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8]));
        assert_eq!(fake.stats.pictures.load(Ordering::SeqCst), 1);
        assert_eq!(fake.stats.refused.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn bubble_devices_stay_bubble_and_long_logins_go_to_the_newer_stream() {
    // A bubble camera: its stream, as before.
    let fake = FakeBubble::start(FakeOptions {
        inputs: 1,
        ..FakeOptions::default()
    })
    .await;
    let (_, info) = BubbleFactory::default().connect(&req(&fake.host(), PASS, None)).await.unwrap();
    assert!(info.extra.get("proto").is_none());
    assert!(!info.capabilities.snapshot);
    // A newer device whose login is too long for bubble: only the newer
    // stream is asked.
    let long = "a-password-longer-than-twenty";
    let fake = FakeBubble::start(FakeOptions {
        livestream: true,
        inputs: 1,
        password: long.into(),
        ..FakeOptions::default()
    })
    .await;
    let (_, info) = BubbleFactory::default().connect(&req(&fake.host(), long, None)).await.unwrap();
    assert_eq!(info.extra["proto"], "livestream");
    assert_eq!(fake.stats.refused.load(Ordering::SeqCst), 0);
}
