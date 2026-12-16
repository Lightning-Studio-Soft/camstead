//! The Arlo driver against the fake Arlo cloud (`camstead_arlo::fake`):
//! the sign-in with its code, the account's cameras as channels (a base
//! station's and a doorbell on Wi-Fi alone), the login kept, no stream
//! before the owner turns it on, live video and sound over RTSPS (checked
//! against the fake's authority and domain) through the camera's frame
//! source, the stream stopped when nobody watches, motion through the base
//! station's subscription, a doorbell press, the session renewed with the
//! trusted browser, revoked, and signed in again. Nothing secret in a log.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_arlo::fake::{FakeArlo, Options as FakeOptions};
use camstead_arlo::{ArloFactory, Login};
use camstead_core::api::{Detection, DeviceKind, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD, MakerCloudError};
use camstead_media::{Source, SourceConfig};
use futures::StreamExt;
use serde_json::json;

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).to_string()
    }
}

fn factory(fake: &FakeArlo) -> ArloFactory {
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.ping_every = Duration::from_millis(300);
    ArloFactory::new(opts)
}

fn req(fake: &FakeArlo, code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake.options().email.clone(),
        password: fake.options().password.clone(),
        options: json!({ "makerCode": code, "channel": channel }),
    }
}

fn code_needed() -> DriverError {
    // The fake's text factor: `+1 ***-***-0100`, masked again.
    DriverError::maker("Arlo", MakerCloudError::CodeNeeded("***00".into()))
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..400 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

async fn until_fake(fake: &FakeArlo, what: &str, ok: impl Fn(&camstead_arlo::fake::Stats) -> bool) {
    for _ in 0..400 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn source_of(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    assert_eq!(src.url, format!("arlo://{}/{}", cam.host(), stream.as_str()));
    assert!(src.username.is_empty() && src.password.is_empty(), "no login in the link");
    let source = Source::new(SourceConfig {
        label: format!("back-yard/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    source
}

async fn next_event(events: &mut futures::stream::BoxStream<'static, DriverEvent>, what: &str) -> DriverEvent {
    tokio::time::timeout(Duration::from_secs(8), events.next())
        .await
        .unwrap_or_else(|_| panic!("{what} in time"))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_arlo_camera_from_sign_in_to_live_video() {
    let logs = Logs::default();
    let sink = logs.clone();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(move || sink.clone())
            .with_ansi(false)
            .finish(),
    );
    let fake = FakeArlo::start(FakeOptions::default()).await;
    let f = factory(&fake);
    assert_eq!(
        f.account_host("Owner@example.com"),
        Some(camstead_arlo::account_host("owner@example.com"))
    );

    // A wrong password: refused, nothing more asked.
    let wrong = ConnectRequest {
        password: "not-it".into(),
        ..req(&fake, None, None)
    };
    assert_eq!(f.connect(&wrong).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().codes_sent, 0);

    // The password: Arlo sends a code by text (its app's approval skipped).
    assert_eq!(f.connect(&req(&fake, None, None)).await.err().unwrap(), code_needed());
    assert_eq!(fake.stats().codes_sent, 1);
    // A wrong code, then the right one: the account's cameras to choose.
    assert_eq!(
        f.connect(&req(&fake, Some("000000"), None)).await.err().unwrap(),
        DriverError::maker("Arlo", MakerCloudError::CodeWrong)
    );
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake, Some("246810"), None)).await else {
        panic!("a listing");
    };
    assert_eq!(fake.stats().codes_sent, 1, "the wrong code didn't send another");
    assert_eq!(device.kind, DeviceKind::Account);
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        ["Back Yard", "Garage", "Front Door"],
        "the base station's cameras, then the doorbell"
    );
    assert_eq!(device.channels[0].model.as_deref(), Some("Pro 3, Home Base"));
    assert_eq!(device.channels[2].model.as_deref(), Some("Essential Video Doorbell"));
    assert!(
        device
            .channels
            .iter()
            .all(|c| c.capabilities.cloud_video.as_deref() == Some("arlo"))
    );
    assert_eq!(fake.stats().trust_cookies, 1, "the hub is a trusted browser now");

    // The camera on the base station, without another code.
    let (cam, info) = f.connect(&req(&fake, None, Some(0))).await.unwrap();
    assert_eq!(fake.stats().codes_sent, 1);
    assert_eq!(info.name, "Back Yard");
    assert!(info.capabilities.battery && info.capabilities.audio && !info.capabilities.talk);
    // What the hub keeps: the password with the device id and the trusted
    // browser, sealed by the hub; never the code.
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    assert!(!kept.contains(&fake.options().password), "not in the clear");
    let login = Login::decode_kept(&kept).unwrap();
    assert_eq!(login.pw, fake.options().password);
    assert!(login.bt.as_deref().unwrap().ends_with(&fake.trust_cookie().unwrap()));
    assert_eq!(cam.host(), camstead_arlo::account_host("owner@example.com"));

    // A snapshot: Arlo's last picture, nothing woken.
    let jpeg = cam.snapshot(StreamId::Sub).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));

    // No stream before the owner turns it on, whoever asks.
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0);
    assert_eq!(fake.stats().streams_started, 0, "no startStream before the opt-in");
    source.stop();

    // Turned on: Arlo's stream starts, video and sound through RTSPS into
    // the hub's own media source.
    cam.set_cloud_video(true);
    let source = source_of(cam.as_ref(), StreamId::Main);
    let mut aac = source.subscribe_aac();
    let mut audio = source.subscribe_audio();
    source.acquire();
    source.start();
    let (_, mut frames) = source.subscribe();
    let first = tokio::time::timeout(Duration::from_secs(20), frames.recv())
        .await
        .expect("a frame in time")
        .unwrap();
    assert!(first.keyframe, "it starts at a keyframe");
    until("30 frames", || source.frames_total() >= 30).await;
    let sound = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::select! {
            a = aac.recv() => a.is_ok(),
            a = audio.recv() => a.is_ok(),
        }
    })
    .await
    .expect("sound in time");
    assert!(sound);
    let st = fake.stats();
    assert_eq!((st.streams_started, st.playing, st.streams_not_mobile), (1, 1, 0));

    // Nobody watches: the hub's source stops, and Arlo's stream with it.
    source.release();
    source.stop();
    until_fake(&fake, "Arlo's stream stopped", |s| s.playing == 0 && s.streams_stopped >= 1).await;

    // Main and sub share one stream; off again ends it at once.
    let open = |stream: StreamId| {
        let s = source_of(cam.as_ref(), stream);
        s.acquire();
        s.start();
        s
    };
    let main = open(StreamId::Main);
    let sub = open(StreamId::Sub);
    until("both play", || main.frames_total() >= 15 && sub.frames_total() >= 15).await;
    assert_eq!(fake.stats().streams_started, 2, "one more stream for both");
    cam.set_cloud_video(false);
    until_fake(&fake, "stopped when turned off", |s| s.playing == 0 && s.streams_stopped >= 2).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.stats().streams_started, 2);
    for s in [main, sub] {
        s.release();
        s.stop();
    }

    // Motion through the base station: the hub keeps it subscribed.
    let mut events = cam.events().await.unwrap();
    assert_eq!(
        next_event(&mut events, "the first").await,
        DriverEvent::Detections(Default::default())
    );
    until_fake(&fake, "the base station told to publish", |s| {
        s.base_pings.get("FAKEBS0001").copied().unwrap_or(0) >= 1
    })
    .await;
    fake.motion("FAKECAM0002", true, false); // another camera's
    fake.motion("FAKECAM0001", true, true);
    let mut seen = next_event(&mut events, "the motion").await;
    if seen == DriverEvent::Detections([Detection::Motion].into()) {
        seen = next_event(&mut events, "the person").await;
    }
    assert_eq!(seen, DriverEvent::Detections([Detection::Motion, Detection::Person].into()));
    fake.motion("FAKECAM0001", false, false);
    let seen = next_event(&mut events, "motion's end").await;
    assert_eq!(seen, DriverEvent::Detections([Detection::Person].into()));
    drop(events);
    assert_eq!(fake.stats().camera_pings, 0, "no camera on Wi-Fi alone is woken");

    // The doorbell (on Wi-Fi alone): a press is a short visitor pulse.
    let (door, _) = f.connect(&req(&fake, None, Some(2))).await.unwrap();
    let mut events = door.events().await.unwrap();
    assert_eq!(
        next_event(&mut events, "the first").await,
        DriverEvent::Detections(Default::default())
    );
    fake.ding("FAKEDB0001");
    assert_eq!(
        next_event(&mut events, "the press").await,
        DriverEvent::Detections([Detection::Visitor].into())
    );
    assert_eq!(
        next_event(&mut events, "its end").await,
        DriverEvent::Detections(Default::default())
    );
    drop(events);
    assert_eq!(fake.stats().camera_pings, 0);

    // Arlo drops the session: the hub signs in again by itself with the
    // trusted browser (no code), which Arlo turns over; the hub hears it.
    let mut updates = cam.login_updates().unwrap();
    let codes = fake.stats().codes_sent;
    fake.expire();
    let _ = cam.refresh_info().await.unwrap();
    let next = tokio::time::timeout(Duration::from_secs(5), updates.next()).await.unwrap().unwrap();
    let next = Login::decode_kept(&next).unwrap();
    assert_ne!(next.bt, login.bt, "the trusted browser turned over");
    assert_eq!(next.did, login.did, "the same browser to Arlo");
    assert_eq!(fake.stats().codes_sent, codes, "no code asked");
    assert!(fake.stats().trusted_sign_ins >= 1);

    // A camera started again from what the hub stored works.
    let restored = f.restore(cam.host(), &fake.options().email, &next.encode(), &info.extra).unwrap();
    assert!(restored.snapshot(StreamId::Sub).await.is_ok());
    // A camera moved from Phone only comes with its stored login: no code.
    let moved = ConnectRequest {
        password: next.encode(),
        ..req(&fake, None, Some(1))
    };
    let (moved, _) = f.connect(&moved).await.unwrap();
    assert_eq!(fake.stats().codes_sent, codes);
    moved.close().await;

    // Signed out in Arlo's app: the trusted browser is gone, the hub asks
    // for nothing by itself, and its cameras say so.
    fake.revoke();
    assert_eq!(cam.refresh_info().await.err().unwrap(), DriverError::AuthFailed);
    let auths = fake.stats().auths;
    assert_eq!(cam.refresh_info().await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().auths, auths, "not tried again");
    assert_eq!(fake.stats().codes_sent, codes, "no code sent by the hub itself");
    // Signing in again (the hub's `PUT …/password` with the code).
    assert_eq!(f.connect(&req(&fake, None, Some(0))).await.err().unwrap(), code_needed());
    f.connect(&req(&fake, Some("246810"), Some(0))).await.unwrap();
    assert!(cam.refresh_info().await.is_ok(), "the account's other cameras take the new sign-in");

    cam.close().await;
    door.close().await;
    restored.close().await;

    // Nothing secret was logged.
    let text = logs.text();
    assert!(!text.is_empty());
    for secret in [
        fake.options().password.as_str(),
        "246810",
        "fake-arlo-tok",
        "fake-arlo-pre",
        "fake-trust",
        "fake-egress",
        "fake-fac",
        "fake-bac",
    ] {
        assert!(!text.contains(secret), "{secret} in the logs");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_arlo_s_code_and_with_its_cloud_down() {
    // Since 2026-10-06 Arlo asks no code: the password alone signs in.
    let fake = FakeArlo::start(FakeOptions {
        mfa: false,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let Err(DriverError::ChooseChannel(_)) = f.connect(&req(&fake, None, None)).await else {
        panic!("a listing without a code");
    };
    assert_eq!(fake.stats().codes_sent, 0);
    let (cam, _) = f.connect(&req(&fake, None, Some(2))).await.unwrap();
    fake.set_down(true);
    fake.expire();
    let started = std::time::Instant::now();
    let e = cam.refresh_info().await.err().unwrap();
    assert!(
        matches!(
            e,
            DriverError::MakerCloud {
                error: MakerCloudError::Unreachable(_),
                ..
            }
        ),
        "{e:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(15));
    fake.set_down(false);
    assert!(cam.refresh_info().await.is_ok());
    cam.close().await;
}
