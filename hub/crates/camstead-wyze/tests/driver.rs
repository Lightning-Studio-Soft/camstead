//! The Wyze driver against the fake Wyze cloud (`camstead_wyze::fake`):
//! the sign-in with the developer key and Wyze's code (a text, an email,
//! an authenticator app), the account's cameras as channels, only the
//! refresh token kept, a Cam Pan v4 refused (no Kinesis), the thumbnail as
//! the picture, no live view before the owner turns it on, live video and
//! sound over Kinesis WebRTC through the camera's frame source (a doorbell's
//! address encoded twice undone), the view ended when nobody watches, no
//! battery camera asked for while unwatched, motion, a person and a press
//! from the event list, the token refreshed and turned over, revoked and
//! signed in again, Wyze's rate window respected, Wyze down.

use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD, MakerCloudError};
use camstead_media::{Source, SourceConfig};
use camstead_wyze::fake::{self, FakeWyze, Mfa, Options as FakeOptions};
use camstead_wyze::{Login, WyzeFactory};
use futures::StreamExt;
use serde_json::{Value, json};

fn factory(fake: &FakeWyze) -> WyzeFactory {
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.timing.retry_after = Duration::from_millis(500);
    opts.list_fresh = Duration::from_millis(100);
    opts.recheck_every = Duration::from_millis(800);
    WyzeFactory::new(opts)
}

fn key() -> Value {
    json!({ "keyId": fake::KEY_ID, "apiKey": fake::API_KEY })
}

fn req(password: &str, code: Option<&str>, channel: Option<u8>, key: Value) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake::EMAIL.into(),
        password: password.into(),
        options: json!({ "channel": channel, "makerCode": code, "makerKey": key }),
    }
}

fn code_sent_to(e: DriverError) -> String {
    match e {
        DriverError::MakerCloud {
            maker,
            error: MakerCloudError::CodeNeeded(to),
        } if maker == "Wyze" => to,
        other => panic!("Wyze's code expected, got {other:?}"),
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

async fn until_fake(fake: &FakeWyze, what: &str, ok: impl Fn(&fake::Stats) -> bool) {
    for _ in 0..500 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn source_of(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    assert_eq!(src.url, format!("wyze://{}/{}", cam.host(), stream.as_str()));
    let source = Source::new(SourceConfig {
        label: format!("wyze/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    source
}

/// Plays `cam` until `n` frames and some sound came; returns the source.
async fn plays(cam: &dyn CameraDriver, n: u64) -> Source {
    let source = source_of(cam, StreamId::Main);
    let mut aac = source.subscribe_aac();
    let mut audio = source.subscribe_audio();
    source.acquire();
    source.start();
    until("frames", || source.frames_total() >= n).await;
    let sound = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::select! {
            a = aac.recv() => a.is_ok(),
            a = audio.recv() => a.is_ok(),
        }
    })
    .await
    .expect("sound in time");
    assert!(sound);
    source
}

async fn next_change(events: &mut futures::stream::BoxStream<'static, DriverEvent>, what: &str) -> DriverEvent {
    loop {
        let e = tokio::time::timeout(Duration::from_secs(15), events.next())
            .await
            .unwrap_or_else(|_| panic!("{what} in time"))
            .unwrap();
        match e {
            DriverEvent::Detections(d) if d.is_empty() => continue,
            other => return other,
        }
    }
}

/// Signs in with the text Wyze sends: the listing it answers.
async fn signed_in(f: &WyzeFactory) -> camstead_core::api::DeviceChannels {
    assert_eq!(
        code_sent_to(f.connect(&req(fake::PASSWORD, None, None, key())).await.err().unwrap()),
        "***89"
    );
    match f.connect(&req(fake::PASSWORD, Some(fake::CODE), None, key())).await.err().unwrap() {
        DriverError::ChooseChannel(d) => *d,
        other => panic!("the account's cameras expected, got {other:?}"),
    }
}

fn channel_of(d: &camstead_core::api::DeviceChannels, name: &str) -> u8 {
    d.channels
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("{name}"))
        .channel
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wyze_account_from_its_sign_in_to_live_video() {
    let fake = FakeWyze::start(FakeOptions::default()).await;
    let f = factory(&fake);
    // No developer key: nothing sent.
    let e = f.connect(&req(fake::PASSWORD, None, None, json!(null))).await.err().unwrap();
    assert!(matches!(e, DriverError::InvalidSetting(_)), "{e:?}");
    assert_eq!(fake.stats().logins + fake.stats().key_refused, 0);
    // Another key: refused, as a wrong password is.
    let other = json!({ "keyId": fake::KEY_ID, "apiKey": "not-the-key" });
    assert_eq!(
        f.connect(&req(fake::PASSWORD, None, None, other)).await.err(),
        Some(DriverError::AuthFailed)
    );
    assert_eq!(fake.stats().key_refused, 1);
    assert_eq!(
        f.connect(&req("wrong", None, None, key())).await.err(),
        Some(DriverError::AuthFailed)
    );
    // The text, a wrong code, the code.
    assert_eq!(
        code_sent_to(f.connect(&req(fake::PASSWORD, None, None, key())).await.err().unwrap()),
        "***89"
    );
    assert_eq!(fake.stats().codes_sent, 1);
    assert_eq!(
        f.connect(&req(fake::PASSWORD, Some("000000"), None, key())).await.err(),
        Some(DriverError::maker("Wyze", MakerCloudError::CodeWrong))
    );
    let device = match f.connect(&req(fake::PASSWORD, Some(fake::CODE), None, key())).await.err().unwrap() {
        DriverError::ChooseChannel(d) => *d,
        other => panic!("{other:?}"),
    };
    assert_eq!(device.kind, DeviceKind::Account);
    let names: Vec<(&str, Option<&str>)> = device.channels.iter().map(|c| (c.name.as_str(), c.model.as_deref())).collect();
    assert_eq!(
        names,
        [
            ("Back Yard", Some("Battery Cam Pro")),
            ("Front Door", Some("Video Doorbell v2")),
            ("Front Porch", Some("Cam v3")),
            ("Nursery", Some("Cam Pan v4")),
        ],
        "cameras and doorbells, no plug, by name"
    );
    let yard = &device.channels[0];
    assert!(yard.capabilities.battery && yard.capabilities.cloud_video.as_deref() == Some("wyze"));
    assert!(device.channels[1].capabilities.detections.contains(&Detection::Visitor));
    // The porch camera, with the sign-in kept: no code, no key.
    let (cam, info) = f
        .connect(&req(fake::PASSWORD, None, Some(channel_of(&device, "Front Porch")), json!(null)))
        .await
        .unwrap();
    assert_eq!(fake.stats().sign_ins, 1, "one sign-in for the whole add");
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap();
    assert!(kept.starts_with("wyze1.") && Login::decode_kept(kept).is_some());
    assert!(!kept.contains(fake::PASSWORD) && !info.extra.to_string().contains(fake::API_KEY));
    assert_eq!(info.extra["mac"], fake::CAM);
    // A Cam Pan v4 streams through Agora only: refused.
    let e = f
        .connect(&req(fake::PASSWORD, None, Some(channel_of(&device, "Nursery")), json!(null)))
        .await
        .err()
        .unwrap();
    assert!(matches!(&e, DriverError::Unsupported(m) if m.contains("Cam Pan v4")), "{e:?}");
    // The picture: Wyze's thumbnail, no live view asked for.
    let jpeg = cam.snapshot(StreamId::Main).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    assert!(fake.stats().streams.is_empty());
    // No video before the owner says.
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(source.frames_total(), 0);
    assert!(fake.stats().streams.is_empty(), "nothing asked of Wyze while it's off");
    source.release();
    source.stop();
    // On: video and sound over Kinesis.
    cam.set_cloud_video(true);
    let source = plays(cam.as_ref(), 20).await;
    let st = fake.stats();
    assert_eq!(st.streams.get(fake::CAM), Some(&1));
    assert_eq!((st.kvs_viewers, st.bad_signatures, st.kvs_refused), (1, 0, 0));
    source.release();
    source.stop();
    until_fake(&fake, "the view ended", |s| s.kvs_now == 0 && s.kvs_ended == 1).await;
    // The doorbell's address comes encoded twice: undone once, it plays.
    let (door, _) = f
        .connect(&req(fake::PASSWORD, None, Some(channel_of(&device, "Front Door")), json!(null)))
        .await
        .unwrap();
    door.set_cloud_video(true);
    let s2 = plays(door.as_ref(), 10).await;
    assert_eq!(fake.stats().kvs_refused, 0);
    s2.release();
    s2.stop();
    until_fake(&fake, "the doorbell's view ended", |s| s.kvs_now == 0).await;
    // The battery camera was never asked for: nobody watched it.
    assert_eq!(fake.stats().streams.get(fake::BATTERY), None);
    cam.close().await;
    door.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn motion_a_person_and_a_press_from_the_event_list() {
    let fake = FakeWyze::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let device = signed_in(&f).await;
    let (cam, _) = f
        .connect(&req(fake::PASSWORD, None, Some(channel_of(&device, "Front Porch")), json!(null)))
        .await
        .unwrap();
    let (door, _) = f
        .connect(&req(fake::PASSWORD, None, Some(channel_of(&device, "Front Door")), json!(null)))
        .await
        .unwrap();
    // An event from before the subscription is only marked.
    fake.motion(fake::CAM, false);
    let mut events = cam.events().await.unwrap();
    let mut rings = door.events().await.unwrap();
    fake.motion(fake::CAM, true);
    match next_change(&mut events, "motion").await {
        DriverEvent::Detections(d) => {
            assert!(d.contains(&Detection::Motion) && d.contains(&Detection::Person), "{d:?}");
        }
        other => panic!("{other:?}"),
    }
    fake.ding(fake::DOORBELL);
    match next_change(&mut rings, "a press").await {
        DriverEvent::Detections(d) => assert!(d.contains(&Detection::Visitor), "{d:?}"),
        other => panic!("{other:?}"),
    }
    // The event's picture is now the camera's.
    let before = fake.stats().pictures;
    assert!(cam.snapshot(StreamId::Main).await.unwrap().starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().pictures, before + 1);
    let polls = fake.stats().event_polls;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let more = fake.stats().event_polls - polls;
    assert!((1..=4).contains(&more), "one poll for both cameras, every second: {more}");
    drop(events);
    drop(rings);
    cam.close().await;
    door.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_token_turns_over_is_revoked_and_signs_in_again() {
    let fake = FakeWyze::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let device = signed_in(&f).await;
    let ch = channel_of(&device, "Front Porch");
    let (cam, info) = f.connect(&req(fake::PASSWORD, None, Some(ch), json!(null))).await.unwrap();
    let first = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let mut updates = cam.login_updates().unwrap();
    // The access token refused (2001): refreshed, the refresh token turned over.
    fake.expire();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(cam.refresh_info().await.unwrap().is_some());
    let next = tokio::time::timeout(Duration::from_secs(5), updates.next()).await.unwrap().unwrap();
    assert!(next != first && next.starts_with("wyze1."));
    assert_eq!(fake.stats().refreshes, 1);
    // A restore from the newest login works on its own.
    let restored = f
        .restore(
            cam.host(),
            fake::EMAIL,
            &next,
            &json!({ "mac": fake::CAM, "model": "WYZE_CAKP2JFUS" }),
        )
        .unwrap();
    assert!(restored.refresh_info().await.unwrap().is_some());
    // Revoked: the camera's sign-in is refused, nothing more is tried.
    fake.revoke();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(cam.refresh_info().await.err(), Some(DriverError::AuthFailed));
    let refused = fake.stats().refused_refreshes;
    assert_eq!(cam.refresh_info().await.err(), Some(DriverError::AuthFailed));
    assert_eq!(fake.stats().refused_refreshes, refused, "a revoked token isn't tried again");
    // Signing in again: the password, the key, Wyze's code.
    let check = req(fake::PASSWORD, None, Some(ch), key());
    assert_eq!(code_sent_to(f.check_login(&check).await.err().unwrap()), "***89");
    let back = f
        .check_login(&req(fake::PASSWORD, Some(fake::CODE), Some(ch), key()))
        .await
        .unwrap();
    assert!(back.extra[KEEP_AS_PASSWORD].as_str().unwrap().starts_with("wyze1."));
    assert!(
        cam.refresh_info().await.unwrap().is_some(),
        "every camera of the account takes the new sign-in"
    );
    cam.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_authenticator_app_and_an_email_code() {
    for (mfa, to) in [(Mfa::Totp, ""), (Mfa::Email, "o***@example.com"), (Mfa::None, "-")] {
        let fake = FakeWyze::start(FakeOptions {
            mfa,
            ..FakeOptions::default()
        })
        .await;
        let f = factory(&fake);
        let first = f.connect(&req(fake::PASSWORD, None, None, key())).await.err().unwrap();
        if mfa == Mfa::None {
            assert!(matches!(first, DriverError::ChooseChannel(_)), "no code asked: {first:?}");
            continue;
        }
        assert_eq!(code_sent_to(first), to);
        assert_eq!(
            fake.stats().codes_sent,
            u32::from(mfa == Mfa::Email),
            "an authenticator's code isn't sent"
        );
        let r = f.connect(&req(fake::PASSWORD, Some(fake::CODE), None, key())).await.err().unwrap();
        assert!(matches!(r, DriverError::ChooseChannel(_)), "{r:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wyzes_rate_window_and_its_cloud_down() {
    let fake = FakeWyze::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let device = signed_in(&f).await;
    let (cam, _) = f
        .connect(&req(fake::PASSWORD, None, Some(channel_of(&device, "Front Porch")), json!(null)))
        .await
        .unwrap();
    // Few requests left: the answer still counts, the next call waits.
    fake.set_remaining(3);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(cam.refresh_info().await.is_ok());
    let lists = fake.stats().device_lists;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(matches!(cam.refresh_info().await, Err(DriverError::LockedOut(Some(_)))));
    assert_eq!(fake.stats().device_lists, lists, "nothing sent while held");
    fake.set_remaining(290);
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert!(cam.refresh_info().await.is_ok(), "after Wyze's window reset");
    // Wyze down: the maker's servers didn't answer.
    fake.set_down(true);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(matches!(
        cam.refresh_info().await,
        Err(DriverError::MakerCloud {
            error: MakerCloudError::Unreachable(_),
            ..
        })
    ));
    fake.set_down(false);
    cam.close().await;
}
