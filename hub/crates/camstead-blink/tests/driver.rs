//! The Blink driver against the fake Blink cloud (`camstead_blink::fake`):
//! the OAuth sign-in with its PIN, the account's cameras as channels (a
//! Sync Module's two, a Mini, a doorbell), only the refresh token kept, no
//! live view before the owner turns it on, live video and sound over immis
//! (TLS checked against the fake's authority and domain, the login header,
//! keepalives, latency reports, pongs) through the camera's frame source,
//! the view ended and marked done when nobody watches, Blink ending a view
//! and the hub starting the next, motion and a press from the clips, the
//! token turned over, revoked, and signed in again. Nothing secret logged.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_blink::fake::{FakeBlink, Options as FakeOptions};
use camstead_blink::{BlinkFactory, Login};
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

fn factory(fake: &FakeBlink) -> BlinkFactory {
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.poll_every = Duration::from_millis(200);
    BlinkFactory::new(opts)
}

fn req(fake: &FakeBlink, code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake.options().email.clone(),
        password: fake.options().password.clone(),
        options: json!({ "makerCode": code, "channel": channel }),
    }
}

fn pin_needed() -> DriverError {
    DriverError::maker("Blink", MakerCloudError::CodeNeeded("your phone".into()))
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

async fn until_fake(fake: &FakeBlink, what: &str, ok: impl Fn(&camstead_blink::fake::Stats) -> bool) {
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
    assert_eq!(src.url, format!("blink://{}/{}", cam.host(), stream.as_str()));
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
async fn a_blink_camera_from_sign_in_to_live_video() {
    let logs = Logs::default();
    let sink = logs.clone();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(move || sink.clone())
            .with_ansi(false)
            .finish(),
    );
    let fake = FakeBlink::start(FakeOptions {
        polling_interval: 1,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);

    // A wrong password, then the right one: Blink sends its PIN.
    let wrong = ConnectRequest {
        password: "not-it".into(),
        ..req(&fake, None, None)
    };
    assert_eq!(f.connect(&wrong).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(f.connect(&req(&fake, None, None)).await.err().unwrap(), pin_needed());
    assert_eq!(fake.stats().pins_sent, 1);
    assert_eq!(
        f.connect(&req(&fake, Some("000000"), None)).await.err().unwrap(),
        DriverError::maker("Blink", MakerCloudError::CodeWrong)
    );
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake, Some("135790"), None)).await else {
        panic!("a listing");
    };
    assert_eq!(fake.stats().pins_sent, 1, "a wrong PIN didn't send another");
    assert_eq!(fake.stats().bad_hardware_ids, 0, "the hardware id is a UUID");
    assert_eq!(device.kind, DeviceKind::Account);
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Back Yard", "Driveway", "Hallway", "Front Door"]);
    assert_eq!(
        device.channels[0].model.as_deref(),
        Some("Outdoor 4, Home"),
        "a Sync Module's camera"
    );
    assert_eq!(device.channels[2].model.as_deref(), Some("Mini"));

    // The first camera, without another PIN.
    let (cam, info) = f.connect(&req(&fake, None, Some(0))).await.unwrap();
    assert_eq!(fake.stats().sign_ins, 1);
    assert!(info.capabilities.battery && info.capabilities.audio);
    // Kept: Blink's refresh token, never the password.
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let login = Login::decode_kept(&kept).unwrap();
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);
    assert!(!kept.contains(&fake.options().password));

    // A snapshot: Blink's last thumbnail, nothing asked of the camera.
    assert!(cam.snapshot(StreamId::Sub).await.unwrap().starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().new_thumbnails, 0);

    // No live view before the owner turns it on.
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0);
    assert_eq!(fake.stats().live_views, 0, "no live view before the opt-in");
    source.stop();

    // Turned on: Blink's live view, video and sound into the hub's source.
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
    assert!(first.keyframe);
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
    until_fake(&fake, "keepalives, latency reports and pongs", |s| {
        s.keepalives >= 1 && s.latency_reports >= 2 && s.pongs >= 1 && s.command_reads >= 1
    })
    .await;
    assert_eq!(
        (fake.stats().live_views, fake.stats().immis_logins, fake.stats().immis_refused),
        (1, 1, 0)
    );

    // Nobody watches: the view ends (0x07) and is marked done.
    source.release();
    source.stop();
    until_fake(&fake, "the view ended", |s| {
        s.immis_now == 0 && s.immis_ended_by_client >= 1 && s.commands_done >= 1
    })
    .await;

    // Blink ends a view itself (its 5 minutes): the hub starts the next
    // while someone still watches.
    let main = source_of(cam.as_ref(), StreamId::Main);
    let sub = source_of(cam.as_ref(), StreamId::Sub);
    for s in [&main, &sub] {
        s.acquire();
        s.start();
    }
    until("both play", || main.frames_total() >= 15 && sub.frames_total() >= 15).await;
    assert_eq!(fake.stats().live_views, 2, "one view for main and sub");
    cam.set_cloud_video(false);
    until_fake(&fake, "ended when turned off", |s| s.immis_now == 0 && s.immis_ended_by_client >= 2).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.stats().live_views, 2, "none while off");
    for s in [main, sub] {
        s.release();
        s.stop();
    }

    // Motion from the clips; a doorbell's press.
    let mut events = cam.events().await.unwrap();
    assert_eq!(
        next_event(&mut events, "the first").await,
        DriverEvent::Detections(Default::default())
    );
    fake.motion(102); // another camera's
    fake.motion(101);
    assert_eq!(
        next_event(&mut events, "the motion").await,
        DriverEvent::Detections([Detection::Motion].into())
    );
    drop(events);
    let (door, _) = f.connect(&req(&fake, None, Some(3))).await.unwrap();
    let mut events = door.events().await.unwrap();
    assert_eq!(
        next_event(&mut events, "the first").await,
        DriverEvent::Detections(Default::default())
    );
    fake.ding(301);
    assert_eq!(
        next_event(&mut events, "the press").await,
        DriverEvent::Detections([Detection::Visitor].into())
    );
    drop(events);
    assert_eq!(fake.stats().new_thumbnails, 0, "no camera woken for a picture");

    // Blink turns the refresh token over: the hub hears the new one.
    let mut updates = cam.login_updates().unwrap();
    fake.expire();
    // A snapshot asks Blink (with the token) even while the homescreen is
    // still fresh.
    cam.snapshot(StreamId::Sub).await.unwrap();
    let next = tokio::time::timeout(Duration::from_secs(5), updates.next()).await.unwrap().unwrap();
    let next = Login::decode_kept(&next).unwrap();
    assert_ne!(next.rt, login.rt);
    assert_eq!(next.hid, login.hid);
    assert_eq!(fake.refresh_tokens(), vec![next.rt.clone()]);

    // Restored from what the hub stored, and moved from Phone only.
    let restored = f.restore(cam.host(), &fake.options().email, &next.encode(), &info.extra).unwrap();
    assert!(restored.snapshot(StreamId::Sub).await.is_ok());
    let pins = fake.stats().pins_sent;
    let moved = ConnectRequest {
        password: next.encode(),
        ..req(&fake, None, Some(2))
    };
    let (moved, _) = f.connect(&moved).await.unwrap();
    assert_eq!(fake.stats().pins_sent, pins);
    moved.close().await;

    // Revoked: refused, not tried again until signed in again.
    fake.revoke();
    assert_eq!(cam.snapshot(StreamId::Sub).await.err().unwrap(), DriverError::AuthFailed);
    let refused = fake.stats().refused_refreshes;
    assert_eq!(cam.snapshot(StreamId::Sub).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().refused_refreshes, refused, "not tried again");
    assert_eq!(f.connect(&req(&fake, None, Some(0))).await.err().unwrap(), pin_needed());
    f.connect(&req(&fake, Some("135790"), Some(0))).await.unwrap();
    assert!(
        cam.snapshot(StreamId::Sub).await.is_ok(),
        "the account's other cameras take the new sign-in"
    );

    cam.close().await;
    door.close().await;
    restored.close().await;

    let text = logs.text();
    assert!(!text.is_empty());
    for secret in [
        fake.options().password.as_str(),
        "135790",
        "fake-blink-rt",
        "fake-blink-at",
        "fake-blink-code",
        "fake-csrf",
        "fake-oauth-session",
        &login.rt,
        &next.rt,
    ] {
        assert!(!text.contains(secret), "{secret} in the logs");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blink_ends_its_views_and_the_hub_starts_the_next() {
    // A view that lasts 2 s (Blink's 5 minutes, shortened): someone still
    // watching gets the next one, with a short gap.
    let fake = FakeBlink::start(FakeOptions {
        duration: 2,
        pin_needed: false,
        polling_interval: 1,
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let (cam, _) = f.connect(&req(&fake, None, Some(2))).await.unwrap();
    assert_eq!(fake.stats().pins_sent, 0, "no PIN asked");
    cam.set_cloud_video(true);
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    until_fake(&fake, "Blink ended a view and the next started", |s| {
        s.immis_ended_by_server >= 1 && s.immis_logins >= 2
    })
    .await;
    let before = source.frames_total();
    until("frames from the next view", || source.frames_total() >= before + 10).await;
    source.release();
    source.stop();
    cam.close().await;

    // Blink's cloud down: the camera can't be read, within the timeout.
    fake.set_down(true);
    fake.expire();
    let started = std::time::Instant::now();
    let e = cam.snapshot(StreamId::Sub).await.err().unwrap();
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
}
