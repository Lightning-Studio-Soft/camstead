//! The Vivint driver against the fake Vivint cloud (ADR 0072): the opt-in
//! first, the sign-in with its code, the account's cameras as channels, the
//! kept login (the refresh token only), live video and sound from the LAN
//! (the camera's own stream, the panel's proxy), the RTSP logins turned over
//! and read again, Vivint's cloud down with video going on, events from
//! PubNub, the sign-in revoked and given again; never the alarm.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{Detection, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD, MakerCloudError};
use camstead_core::frames::{FrameCodec, MediaUnit, SoundCodec};
use camstead_vivint::fake::{CODE, EMAIL, FakeVivint, Mfa, Options as FakeOptions, PASSWORD};
use camstead_vivint::{Login, VivintFactory};
use futures::StreamExt;
use serde_json::{Value, json};

fn factory(fake: &FakeVivint) -> VivintFactory {
    let mut o = fake.driver_options();
    o.hold = Duration::from_millis(300);
    o.cameras_fresh = Duration::from_millis(200);
    VivintFactory::new(o)
}

fn req(password: &str, options: Value) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: EMAIL.into(),
        password: password.into(),
        options,
    }
}

/// Signs in with the code and adds `channel`: the driver and its kept login.
async fn add(f: &VivintFactory, channel: u8) -> (Arc<dyn CameraDriver>, String) {
    let first = f.connect(&req(PASSWORD, json!({"makerCloud": true}))).await.err();
    if let Some(DriverError::MakerCloud {
        error: MakerCloudError::CodeNeeded(_),
        ..
    }) = first
    {
        let r = f
            .connect(&req(PASSWORD, json!({"makerCloud": true, "makerCode": CODE})))
            .await
            .err()
            .expect("the channels to choose from");
        assert!(matches!(r, DriverError::ChooseChannel(_)), "{r:?}");
    }
    let (d, info) = f
        .connect(&req(PASSWORD, json!({"makerCloud": true, "channel": channel})))
        .await
        .unwrap();
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    (d, kept)
}

/// Reads the stream until it has a keyframe and sound.
async fn plays(d: &Arc<dyn CameraDriver>, stream: StreamId) -> (FrameCodec, SoundCodec, u32) {
    let frames = d.frame_source().expect("its own frame source");
    let src = d.stream_source(stream);
    assert!(src.url.starts_with("vivint://vivint-"), "{}", src.url);
    assert!(src.password.is_empty());
    let mut units = frames.open(stream, &src).await.unwrap();
    let mut video = None;
    let mut sound = None;
    let mut keyframes = 0;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(u) = units.next().await {
            match u.unwrap() {
                MediaUnit::Video { codec, data, .. } => {
                    video = Some(codec);
                    if camstead_cloudkeys::feed::is_keyframe(camstead_cloudkeys::VideoCodec::H264, &data) {
                        keyframes += 1;
                    }
                }
                MediaUnit::Audio { format, .. } => sound = Some((format.codec, format.rate)),
            }
            if keyframes >= 1 && sound.is_some() {
                return;
            }
        }
    })
    .await
    .expect("pictures and sound");
    let (codec, rate) = sound.unwrap();
    (video.unwrap(), codec, rate)
}

#[tokio::test]
async fn nothing_leaves_without_the_opt_in_then_the_code_signs_in() {
    let fake = FakeVivint::start(FakeOptions::default()).await;
    let f = factory(&fake);
    for options in [json!({}), json!({"makerCloud": false})] {
        let r = f.connect(&req(PASSWORD, options)).await.err();
        assert_eq!(r, Some(DriverError::maker("Vivint", MakerCloudError::Off)));
    }
    assert_eq!(fake.stats().sign_ins, 0, "nothing sent to Vivint");
    // Vivint texts its code; a wrong one is refused.
    let r = f.connect(&req(PASSWORD, json!({"makerCloud": true}))).await.err();
    assert_eq!(
        r,
        Some(DriverError::maker(
            "Vivint",
            MakerCloudError::CodeNeeded("your phone or email".into())
        ))
    );
    assert_eq!(fake.stats().codes_sent, 1);
    let r = f
        .connect(&req(PASSWORD, json!({"makerCloud": true, "makerCode": "000000"})))
        .await
        .err();
    assert_eq!(r, Some(DriverError::maker("Vivint", MakerCloudError::CodeWrong)));
    let r = f
        .connect(&req(PASSWORD, json!({"makerCloud": true, "makerCode": CODE})))
        .await
        .err()
        .unwrap();
    let DriverError::ChooseChannel(device) = r else { panic!("{r:?}") };
    let names: Vec<_> = device
        .channels
        .iter()
        .map(|c| (c.name.as_str(), c.model.clone().unwrap()))
        .collect();
    assert_eq!(
        names,
        [
            ("Front Door", "Doorbell Camera Pro Gen 2, Home".to_string()),
            ("Backyard", "Outdoor Camera Pro Gen 2, Home".to_string()),
            ("Garage", "Outdoor Camera Pro, Cabin".to_string()),
        ]
    );
    assert!(device.channels[0].capabilities.detections.contains(&Detection::Visitor));
    assert!(!device.channels[1].capabilities.detections.contains(&Detection::Visitor));
    // Each chosen camera without another code: the sign-in is kept.
    let (_, info) = f.connect(&req(PASSWORD, json!({"makerCloud": true, "channel": 0}))).await.unwrap();
    let (_, info2) = f.connect(&req(PASSWORD, json!({"makerCloud": true, "channel": 2}))).await.unwrap();
    assert_eq!(fake.stats().sign_ins, 1, "{:?}", fake.stats());
    assert_eq!(fake.stats().exchanges, 1);
    // Kept: the opt-in, the device, and as the password the refresh token alone.
    assert_eq!(info.extra["makerCloud"], true);
    assert_eq!(
        (info.extra["device"].as_u64(), info.extra["panid"].as_u64()),
        (Some(28), Some(1234))
    );
    assert_eq!(info2.extra["panid"].as_u64(), Some(5678));
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap();
    assert!(Login::decode_kept(kept).is_some_and(|l| l.rt.starts_with("vvrfr-")));
    for secret in fake.rtsp_passwords().iter().map(String::as_str).chain([PASSWORD, fake.mbc()]) {
        assert!(!info.extra.to_string().contains(secret), "{secret} kept in extra");
    }
    assert_eq!(fake.stats().alarm_requests + fake.stats().writes, 0);
}

#[tokio::test]
async fn an_authenticators_code_and_no_code_at_all() {
    let fake = FakeVivint::start(FakeOptions {
        mfa: Mfa::App,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let r = f.connect(&req(PASSWORD, json!({"makerCloud": true}))).await.err();
    assert_eq!(r, Some(DriverError::maker("Vivint", MakerCloudError::CodeNeeded(String::new()))));
    let r = f
        .connect(&req(PASSWORD, json!({"makerCloud": true, "makerCode": CODE})))
        .await
        .err();
    assert!(matches!(r, Some(DriverError::ChooseChannel(_))), "{r:?}");
    let fake = FakeVivint::start(FakeOptions {
        mfa: Mfa::None,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let r = f.connect(&req(PASSWORD, json!({"makerCloud": true}))).await.err();
    assert!(matches!(r, Some(DriverError::ChooseChannel(_))), "{r:?}");
}

#[tokio::test]
async fn a_wrong_password_is_sent_once_then_held() {
    let fake = FakeVivint::start(FakeOptions::default()).await;
    let f = VivintFactory::new(fake.driver_options());
    for _ in 0..3 {
        let r = f.connect(&req("wrong", json!({"makerCloud": true}))).await.err();
        assert_eq!(r, Some(DriverError::AuthFailed));
    }
    assert_eq!(fake.stats().refused_logins, 1, "held after the first");
    // The right one is tried at once.
    let r = f.connect(&req(PASSWORD, json!({"makerCloud": true}))).await.err();
    assert!(matches!(r, Some(DriverError::MakerCloud { .. })), "{r:?}");
}

#[tokio::test]
async fn video_and_sound_come_from_the_lan_and_the_logins_turn_over() {
    let fake = FakeVivint::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (door, _) = add(&f, 0).await;
    let (yard, _) = add(&f, 1).await;
    // The front door's own stream, Opus as G.711 A-law at 16 kHz.
    assert_eq!(plays(&door, StreamId::Main).await, (FrameCodec::H264, SoundCodec::Pcma, 16_000));
    assert_eq!(fake.stats().camera.plays, 1);
    // The backyard has none: the panel's proxy.
    assert_eq!(plays(&yard, StreamId::Sub).await.0, FrameCodec::H264);
    assert_eq!(fake.stats().panel.plays, 1);
    // Vivint turns the logins over: the old one is refused, the new one read.
    fake.rotate(false);
    let before = fake.stats().panel_logins;
    plays(&yard, StreamId::Sub).await;
    let st = fake.stats();
    assert!(st.panel.refused >= 1, "{:?}", st.panel);
    assert!(st.panel_logins > before, "the panel's login read again");
    // The camera's own stream is down: the panel's proxy serves it.
    let st0 = fake.stats().panel.plays;
    fake.rotate(false);
    plays(&door, StreamId::Main).await;
    assert!(fake.stats().camera.refused >= 1);
    assert!(fake.stats().camera.plays >= 2 || fake.stats().panel.plays > st0);
    assert_eq!(fake.stats().alarm_requests + fake.stats().writes, 0);
}

#[tokio::test]
async fn video_goes_on_with_vivints_cloud_down() {
    let fake = FakeVivint::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (door, _) = add(&f, 0).await;
    plays(&door, StreamId::Sub).await;
    let before = fake.stats().camera.plays;
    fake.set_down(true);
    // The links read before serve: the camera is on the LAN.
    plays(&door, StreamId::Sub).await;
    assert_eq!(fake.stats().camera.plays, before + 1, "the camera's own stream, with Vivint down");
    // Its events wait for Vivint (they come from its cloud).
    assert!(door.events().await.is_err());
}

#[tokio::test]
async fn events_from_pubnub_and_the_privacy_switch() {
    let fake = FakeVivint::start(FakeOptions {
        hold: Duration::from_secs(2),
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let (door, _) = add(&f, 0).await;
    let mut events = door.events().await.unwrap();
    assert_eq!(next_event(&mut events).await, Some(DriverEvent::Detections(BTreeSet::new())));
    assert_eq!(next_event(&mut events).await, Some(DriverEvent::Privacy(false)));
    tokio::time::sleep(Duration::from_millis(500)).await;
    fake.motion(28, true);
    assert_eq!(
        next_event(&mut events).await,
        Some(DriverEvent::Detections(BTreeSet::from([Detection::Motion, Detection::Person])))
    );
    fake.ding(28);
    let Some(DriverEvent::Detections(d)) = next_event(&mut events).await else {
        panic!()
    };
    assert!(d.contains(&Detection::Visitor));
    // Another camera's event isn't this one's.
    fake.ding(29);
    fake.set_privacy(28, true);
    assert_eq!(next_event(&mut events).await, Some(DriverEvent::Privacy(true)));
    assert!(fake.stats().pubnub_refused == 0 && fake.stats().pubnub_subscribes >= 2);
    assert_eq!(fake.stats().alarm_requests, 0);
}

#[tokio::test]
async fn revoked_then_signed_in_again_and_the_newest_login_kept() {
    let fake = FakeVivint::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (door, kept) = add(&f, 0).await;
    let mut updates = door.login_updates().unwrap();
    // An access token that lapsed: refreshed, the refresh token turned over.
    fake.expire();
    door.refresh_info().await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let snapshot = door.snapshot(StreamId::Sub).await.unwrap();
    assert!(snapshot.starts_with(&[0xff, 0xd8]));
    let turned = tokio::time::timeout(Duration::from_secs(5), updates.next()).await.unwrap().unwrap();
    assert_ne!(turned, kept);
    assert!(Login::decode_kept(&turned).is_some());
    // Revoked: the camera's login fails until the owner signs in again.
    fake.revoke();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let r = door.events().await.err();
    assert_eq!(r, Some(DriverError::AuthFailed));
    // A restore with the stale login fails too; a fresh sign-in (the code
    // again) mends every camera of the account.
    let r = f.check_login(&req(PASSWORD, json!({"makerCloud": true, "channel": 0}))).await.err();
    assert!(
        matches!(
            r,
            Some(DriverError::MakerCloud {
                error: MakerCloudError::CodeNeeded(_),
                ..
            })
        ),
        "{r:?}"
    );
    let info = f
        .check_login(&req(PASSWORD, json!({"makerCloud": true, "channel": 0, "makerCode": CODE})))
        .await
        .unwrap();
    assert!(info.extra[KEEP_AS_PASSWORD].as_str().is_some());
    assert!(door.events().await.is_ok(), "the account's other holders mended");
}

#[tokio::test]
async fn a_stored_camera_without_the_opt_in_never_connects() {
    let fake = FakeVivint::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let (_, kept) = add(&f, 0).await;
    let host = camstead_vivint::account_host(EMAIL);
    let r = f.restore(&host, EMAIL, &kept, &json!({"device": 28, "panid": 1234})).err();
    assert_eq!(r, Some(DriverError::maker("Vivint", MakerCloudError::Off)));
    let d = f
        .restore(&host, EMAIL, &kept, &json!({"makerCloud": true, "device": 28, "panid": 1234}))
        .unwrap();
    assert!(d.stream_source(StreamId::Main).url.ends_with("/main"));
    // A typed password isn't a kept login.
    let r = f
        .restore(&host, EMAIL, PASSWORD, &json!({"makerCloud": true, "device": 28, "panid": 1234}))
        .err();
    assert_eq!(r, Some(DriverError::AuthFailed));
}

async fn next_event(e: &mut futures::stream::BoxStream<'static, DriverEvent>) -> Option<DriverEvent> {
    tokio::time::timeout(Duration::from_secs(10), e.next()).await.ok().flatten()
}
