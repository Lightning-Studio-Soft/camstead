//! The Ivideon driver against the fake Ivideon (`camstead_ivideon::fake`):
//! a wrong password held, the account's cameras as channels, only the
//! refresh token kept (never the password), no video before the owner
//! turns it on, then fMP4 over the live-stream WebSocket (the test pattern
//! and an AAC tone) through the camera's frame source, one stream for main
//! and sub, paced, ended when nobody watches; the access token lapsing and
//! refreshed (the refresh token turned over and handed to the hub), the
//! sign-in revoked and given again; a kept login moved from Phone only;
//! the camera's presence.

use std::time::Duration;

use camstead_core::api::{DeviceKind, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD};
use camstead_ivideon::fake::{BACK_ROOM, EMAIL, FakeIvideon, Options as FakeOptions, PASSWORD, PORCH, SHOP_FLOOR, Stats};
use camstead_ivideon::{IvideonFactory, Login};
use camstead_media::{Source, SourceConfig, VideoCodec};
use futures::StreamExt;
use serde_json::json;

fn factory(fake: &FakeIvideon) -> IvideonFactory {
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.list_fresh = Duration::from_millis(100);
    opts.recheck = Duration::from_millis(300);
    IvideonFactory::new(opts)
}

fn req(password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: EMAIL.into(),
        password: password.into(),
        options: json!({ "channel": channel }),
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..600 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

async fn until_fake(fake: &FakeIvideon, what: &str, ok: impl Fn(&Stats) -> bool) {
    for _ in 0..600 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn source_of(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    assert_eq!(src.url, format!("ivideon://{}/{}", cam.host(), stream.as_str()));
    assert!(src.password.is_empty(), "no login in the link");
    let source = Source::new(SourceConfig {
        label: format!("shop/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    source
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ivideon_camera_from_its_sign_in_to_live_video() {
    let fake = FakeIvideon::start(FakeOptions::default()).await;
    let f = factory(&fake);

    // A wrong password, then the same again: held, sent once.
    assert_eq!(
        f.connect(&req("wrong-password", None)).await.err().unwrap(),
        DriverError::AuthFailed
    );
    assert_eq!(
        f.connect(&req("wrong-password", None)).await.err().unwrap(),
        DriverError::AuthFailed
    );
    assert_eq!(fake.stats().refused_logins, 1, "a refused password isn't sent again at once");
    let bad = ConnectRequest {
        username: "not an email".into(),
        ..req(PASSWORD, None)
    };
    assert!(matches!(f.connect(&bad).await.err().unwrap(), DriverError::InvalidSetting(_)));

    // The account's cameras.
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(PASSWORD, None)).await else {
        panic!("a listing");
    };
    assert_eq!((device.kind, device.name.as_str()), (DeviceKind::Account, "Ivideon"));
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Shop floor", "Back room", "Porch"]);
    assert_eq!(device.channels[0].model.as_deref(), Some("Ivideon camera, Shop"));
    assert!(device.channels[0].capabilities.audio && !device.channels[1].capabilities.audio);
    assert!(!device.channels[2].online, "the porch is offline");
    assert_eq!(device.channels[0].capabilities.cloud_video.as_deref(), Some("ivideon"));

    let (cam, info) = f.connect(&req(PASSWORD, Some(0))).await.unwrap();
    assert_eq!(fake.stats().logins, 1, "the sign-in serves the add");
    assert_eq!((info.name.as_str(), info.serial.as_deref()), ("Shop floor", Some(SHOP_FLOOR)));
    assert_eq!(info.extra["camera"], json!(SHOP_FLOOR));
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    assert!(kept.starts_with("iv1.") && !kept.contains(PASSWORD));
    assert!(Login::decode_kept(&kept).is_some());

    // A picture: Ivideon's live preview, kept a while.
    assert!(cam.snapshot(StreamId::Main).await.unwrap().starts_with(&[0xff, 0xd8]));
    assert!(cam.snapshot(StreamId::Sub).await.is_ok());
    assert_eq!(fake.stats().previews, 1);

    // No video before the owner turns it on: nothing asked of Ivideon.
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0);
    assert!(fake.stats().streams_asked.is_empty());
    source.release();
    source.stop();

    // Turned on: the live stream's fMP4, video and sound into the hub.
    cam.set_cloud_video(true);
    let main = source_of(cam.as_ref(), StreamId::Main);
    let mut aac = main.subscribe_aac();
    main.acquire();
    main.start();
    let (_, mut frames) = main.subscribe();
    let first = tokio::time::timeout(Duration::from_secs(30), frames.recv())
        .await
        .expect("a frame in time")
        .unwrap();
    assert!(first.keyframe);
    assert_eq!(first.codec, VideoCodec::H264);
    until("30 frames", || main.frames_total() >= 30).await;
    tokio::time::timeout(Duration::from_secs(10), aac.recv())
        .await
        .expect("sound in time")
        .unwrap();
    // The sub: the same live stream.
    let sub = source_of(cam.as_ref(), StreamId::Sub);
    sub.acquire();
    sub.start();
    until("the sub plays", || sub.frames_total() >= 15).await;
    let s = fake.stats();
    assert_eq!(s.streams_open, 1, "one stream for both: {s:?}");
    assert_eq!(s.token_in_url, 1, "the account's token on the live stream");

    // Paced as a camera sends it: about 10 frames a second.
    let (at, n) = (std::time::Instant::now(), main.frames_total());
    tokio::time::sleep(Duration::from_secs(4)).await;
    let rate = (main.frames_total() - n) as f64 / at.elapsed().as_secs_f64();
    assert!((6.0..=14.0).contains(&rate), "{rate} frames a second");

    // Nobody watches: the stream ends.
    for s in [&main, &sub] {
        s.release();
        s.stop();
    }
    drop(main);
    drop(sub);
    until_fake(&fake, "the stream ended", |s| s.streams_now == 0 && s.streams_ended == 1).await;

    // The access token lapses: refreshed, the refresh token turned over
    // and handed to the hub.
    let mut updates = cam.login_updates().unwrap();
    fake.expire();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(cam.refresh_info().await.unwrap().is_some());
    assert_eq!(fake.stats().refreshes, 1);
    let next = tokio::time::timeout(Duration::from_secs(2), updates.next())
        .await
        .expect("a new login")
        .unwrap();
    assert!(next.starts_with("iv1.") && next != kept);

    // Revoked: refused until the password is given again.
    fake.revoke();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(cam.refresh_info().await.err(), Some(DriverError::AuthFailed));
    let info = f.check_login(&req(PASSWORD, Some(0))).await.unwrap();
    assert_eq!(info.serial.as_deref(), Some(SHOP_FLOOR));
    assert!(cam.refresh_info().await.unwrap().is_some(), "the camera takes the new sign-in");

    // A camera moved from Phone only: its kept login, no sign-in.
    let logins = fake.stats().logins;
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let (back, _) = f.connect(&req(&kept, Some(1))).await.unwrap();
    assert_eq!(back.refresh_info().await.unwrap().unwrap().serial.as_deref(), Some(BACK_ROOM));
    assert_eq!(fake.stats().logins, logins, "no password sent");
    let s = fake.stats();
    assert_eq!(s.wrong_client, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn presence_restore_and_an_offline_camera() {
    let fake = FakeIvideon::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let _ = f.connect(&req(PASSWORD, None)).await;
    let (cam, info) = f.connect(&req(PASSWORD, Some(0))).await.unwrap();
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();

    // Online: an empty set of detections, then nothing while it stays so.
    let mut events = cam.events().await.unwrap();
    assert_eq!(events.next().await, Some(DriverEvent::Detections(Default::default())));
    assert!(tokio::time::timeout(Duration::from_millis(800), events.next()).await.is_err());
    // Offline in Ivideon: the events end, and a new watch is refused.
    fake.set_offline(SHOP_FLOOR, true);
    let end = tokio::time::timeout(Duration::from_secs(5), events.next())
        .await
        .expect("the end in time");
    assert_eq!(end, None);
    assert!(matches!(cam.events().await.err(), Some(DriverError::Offline(_))));
    fake.set_offline(SHOP_FLOOR, false);

    // The offline porch: added, but its live stream is refused by Ivideon.
    let (porch, _) = f.connect(&req(PASSWORD, Some(2))).await.unwrap();
    assert!(matches!(porch.events().await.err(), Some(DriverError::Offline(_))));

    // Restored from what the hub kept (a restart): it reads the list again.
    let mut extra = info.extra.clone();
    extra.as_object_mut().unwrap().remove(KEEP_AS_PASSWORD);
    let f2 = factory(&fake);
    let restored = f2.restore(cam.host(), EMAIL, &kept, &extra).unwrap();
    assert_eq!(restored.refresh_info().await.unwrap().unwrap().serial.as_deref(), Some(SHOP_FLOOR));
    assert!(f2.restore(cam.host(), EMAIL, "a typed password", &extra).is_err());
    let _ = PORCH;

    // Ivideon down: the maker's cloud, not the camera's login.
    fake.set_down(true);
    let e = f2.connect(&req("another-password", None)).await.err().unwrap();
    assert!(matches!(e, DriverError::MakerCloud { .. } | DriverError::Other(_)), "{e:?}");
    fake.set_down(false);
}
