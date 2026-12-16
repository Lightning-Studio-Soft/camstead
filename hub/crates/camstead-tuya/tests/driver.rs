//! The Tuya driver against the fake Tuya cloud (`camstead_tuya::fake`):
//! the project's Access ID and Secret (every request's signature checked by
//! the fake), the linked account's cameras as channels (a page at a time),
//! no linked camera, a wrong secret, the login kept, no view before the
//! owner turns it on, live video and sound over RTSPS (the fake's authority
//! and domain checked, the link's Digest login) through the camera's frame
//! source, the view closed when nobody watches, motion, a person and a
//! doorbell press from the message service, the token renewed, the secret
//! reset and given again, the camera offline, Tuya's cloud down. Nothing
//! secret in a log.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD, MakerCloudError};
use camstead_media::{Source, SourceConfig};
use camstead_tuya::fake::{FakeTuya, Options as FakeOptions};
use camstead_tuya::{Login, TuyaFactory};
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

const CAMERA: &str = "fakevdevo0000000cam1";
const DOOR: &str = "fakevdevo0000000door";

fn factory(fake: &FakeTuya) -> TuyaFactory {
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.timing.retry_after = Duration::from_millis(300);
    opts.recheck = Duration::from_millis(500);
    opts.devices_fresh = Duration::from_millis(200);
    TuyaFactory::new(opts)
}

fn req(fake: &FakeTuya, secret: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake.options().access_id.clone(),
        password: secret.to_string(),
        options: json!({ "channel": channel, "country": "US" }),
    }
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

async fn until_fake(fake: &FakeTuya, what: &str, ok: impl Fn(&camstead_tuya::fake::Stats) -> bool) {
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
    assert_eq!(src.url, format!("tuya://{}/{}", cam.host(), stream.as_str()));
    assert!(src.username.is_empty() && src.password.is_empty(), "no login in the link");
    let source = Source::new(SourceConfig {
        label: format!("garage/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    source
}

async fn next_event(events: &mut futures::stream::BoxStream<'static, DriverEvent>, what: &str) -> Option<DriverEvent> {
    tokio::time::timeout(Duration::from_secs(8), events.next())
        .await
        .unwrap_or_else(|_| panic!("{what} in time"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tuya_camera_from_the_project_to_live_video() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let logs = Logs::default();
    let sink = logs.clone();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(move || sink.clone())
            .with_ansi(false)
            .finish(),
    );
    let fake = FakeTuya::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let secret = fake.options().secret.clone();
    assert_eq!(
        f.account_host(" FAKEACCESSID00000001"),
        Some(camstead_tuya::account_host("fakeaccessid00000001"))
    );

    // A wrong secret: Tuya refuses the signature.
    assert_eq!(
        f.connect(&req(&fake, "wrong-secret-of-the-project-00000", None))
            .await
            .err()
            .unwrap(),
        DriverError::AuthFailed
    );
    assert!(fake.stats().bad_signatures >= 1);
    assert_eq!(fake.stats().grants, 0);
    // A form without an Access ID or a secret.
    let mut empty = req(&fake, "", None);
    assert!(matches!(f.connect(&empty).await, Err(DriverError::InvalidSetting(_))));
    empty.username = "x y".into();
    assert!(matches!(f.connect(&empty).await, Err(DriverError::InvalidSetting(_))));

    // No app account linked to the project yet.
    fake.set_unlinked(true);
    assert_eq!(
        f.connect(&req(&fake, &secret, None)).await.err().unwrap(),
        DriverError::maker("Tuya", MakerCloudError::NotInAccount)
    );
    fake.set_unlinked(false);

    // Linked: the account's cameras to choose (two pages of the list; the
    // plug isn't one).
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake, &secret, None)).await else {
        panic!("a listing");
    };
    assert_eq!(device.kind, DeviceKind::Account);
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Garage", "Front Door"], "the cameras in their ids' order");
    assert_eq!(device.channels[1].model.as_deref(), Some("Video Doorbell"));
    let door_caps = &device.channels[1].capabilities;
    assert!(door_caps.battery && door_caps.detections.contains(&Detection::Visitor));
    assert!(
        device
            .channels
            .iter()
            .all(|c| c.capabilities.cloud_video.as_deref() == Some("tuya") && !c.capabilities.snapshot)
    );
    assert!(fake.stats().device_pages >= 2, "{:?}", fake.stats());
    let grants = fake.stats().grants;

    // The camera, without another search of the data centers.
    let (cam, info) = f.connect(&req(&fake, &secret, Some(0))).await.unwrap();
    assert_eq!(fake.stats().grants, grants, "the sign-in was kept");
    assert_eq!(info.name, "Garage");
    assert!(info.capabilities.audio && !info.capabilities.talk && !info.capabilities.battery);
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    assert!(!kept.contains(&secret), "not in the clear");
    let login = Login::decode(&kept).unwrap();
    assert_eq!(
        (login.access_id.as_str(), login.secret.as_str(), login.dc.as_str()),
        ("fakeaccessid00000001", secret.as_str(), "us")
    );
    assert_eq!(cam.host(), camstead_tuya::account_host("fakeaccessid00000001"));
    assert!(
        matches!(cam.snapshot(StreamId::Sub).await, Err(DriverError::Unsupported(_))),
        "no picture without a view"
    );

    // No view before the owner turns it on, whoever asks.
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0);
    assert!(fake.stats().allocations.is_empty(), "no allocation before the opt-in");
    source.stop();

    // Turned on: Tuya's view, video and sound through RTSPS into the hub's
    // own media source.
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
    assert_eq!(
        (st.allocations.get(CAMERA).copied(), st.playing, st.digest_refused),
        (Some(1), 1, 0)
    );

    // Nobody watches: the hub's source stops, and Tuya's view with it.
    source.release();
    source.stop();
    until_fake(&fake, "Tuya's view closed", |s| s.playing == 0).await;

    // Main and sub share one view; off again ends it at once.
    let open = |stream: StreamId| {
        let s = source_of(cam.as_ref(), stream);
        s.acquire();
        s.start();
        s
    };
    let main = open(StreamId::Main);
    let sub = open(StreamId::Sub);
    until("both play", || main.frames_total() >= 15 && sub.frames_total() >= 15).await;
    assert_eq!(fake.stats().allocations.get(CAMERA).copied(), Some(2), "one more view for both");
    cam.set_cloud_video(false);
    until_fake(&fake, "closed when turned off", |s| s.playing == 0).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.stats().allocations.get(CAMERA).copied(), Some(2));
    for s in [main, sub] {
        s.release();
        s.stop();
    }

    // Motion and a person from the message service.
    let mut events = cam.events().await.unwrap();
    assert_eq!(
        next_event(&mut events, "the first").await,
        Some(DriverEvent::Detections(Default::default()))
    );
    until_fake(&fake, "the consumer connected", |s| s.mq_now == 1).await;
    fake.motion(DOOR, false); // another camera's
    fake.motion(CAMERA, true);
    assert_eq!(
        next_event(&mut events, "the person").await,
        Some(DriverEvent::Detections([Detection::Motion, Detection::Person].into()))
    );
    until_fake(&fake, "acknowledged", |s| s.acked >= 2).await;

    // The doorbell: a press is a short visitor pulse.
    let (door, _) = f.connect(&req(&fake, &secret, Some(1))).await.unwrap();
    let mut door_events = door.events().await.unwrap();
    assert_eq!(
        next_event(&mut door_events, "the first").await,
        Some(DriverEvent::Detections(Default::default()))
    );
    fake.ding(DOOR);
    assert_eq!(
        next_event(&mut door_events, "the press").await,
        Some(DriverEvent::Detections([Detection::Visitor].into()))
    );
    assert_eq!(
        next_event(&mut door_events, "its end").await,
        Some(DriverEvent::Detections(Default::default()))
    );
    assert_eq!(fake.stats().mq_connections, 1, "one consumer for the project");
    assert!(!fake.stats().allocations.contains_key(DOOR), "the battery doorbell wasn't woken");

    // Tuya's token lapses: renewed with its refresh token.
    let refreshes = fake.stats().refreshes;
    fake.expire();
    let _ = door.refresh_info().await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(door.refresh_info().await.is_ok());
    assert!(fake.stats().refreshes > refreshes, "{:?}", fake.stats());

    // A camera started again from what the hub stored works.
    let restored = f.restore(cam.host(), "fakeaccessid00000001", &kept, &info.extra).unwrap();
    assert!(restored.refresh_info().await.is_ok());

    // The secret reset on Tuya's platform: the project's cameras say so,
    // and nothing is tried again by itself.
    let mut updates = cam.login_updates().unwrap();
    fake.revoke();
    for _ in 0..40 {
        if cam.refresh_info().await.err() == Some(DriverError::AuthFailed) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(cam.refresh_info().await.err().unwrap(), DriverError::AuthFailed);
    let bad = fake.stats().bad_signatures;
    assert_eq!(door.refresh_info().await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().bad_signatures, bad, "not tried again");
    // The old secret again: still refused.
    assert_eq!(
        f.connect(&req(&fake, &secret, Some(0))).await.err().unwrap(),
        DriverError::AuthFailed
    );
    // The new one (the hub's `PUT …/password`): the project's cameras come
    // back, and the hub hears the new login.
    let new_secret = fake.secret();
    f.connect(&req(&fake, &new_secret, Some(0))).await.unwrap().0.close().await;
    assert!(cam.refresh_info().await.is_ok(), "the project's other cameras take it");
    let next = tokio::time::timeout(Duration::from_secs(5), updates.next()).await.unwrap().unwrap();
    assert_eq!(Login::decode(&next).unwrap().secret, new_secret);

    // The camera goes offline: the message service says so at once.
    let mut events = cam.events().await.unwrap();
    assert!(next_event(&mut events, "the first").await.is_some());
    until_fake(&fake, "the consumer back", |s| s.mq_now == 1).await;
    fake.set_offline(CAMERA, true);
    let mut ended = false;
    for _ in 0..4 {
        if next_event(&mut events, "the end").await.is_none() {
            ended = true;
            break;
        }
    }
    assert!(ended, "the event stream ends");
    let e = cam.events().await.err().unwrap();
    assert!(matches!(e, DriverError::Offline(ref m) if m.contains("offline")), "{e:?}");
    fake.set_offline(CAMERA, false);

    drop(events);
    drop(door_events);
    cam.close().await;
    door.close().await;
    restored.close().await;

    // Nothing secret was logged.
    let text = logs.text();
    assert!(!text.is_empty());
    for s in [
        secret.as_str(),
        new_secret.as_str(),
        "faketok",
        "fakerfr",
        "fakepw",
        "fakesig",
        "fakelink",
    ] {
        assert!(!text.contains(s), "{s} in the logs");
    }
    for t in fake.tokens() {
        assert!(!text.contains(&t), "a token in the logs");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tuyas_cloud_down_and_an_expired_plan() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let fake = FakeTuya::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let secret = fake.options().secret.clone();
    let (cam, _) = f.connect(&req(&fake, &secret, Some(0))).await.unwrap();
    let mut events = cam.events().await.unwrap();
    assert!(next_event(&mut events, "the first").await.is_some());
    until_fake(&fake, "the consumer connected", |s| s.mq_now == 1).await;

    // Down: the message service drops, the device list fails, the camera's
    // events end within seconds; its next subscription says Tuya is down.
    let started = std::time::Instant::now();
    fake.set_down(true);
    let mut ended = false;
    for _ in 0..4 {
        if next_event(&mut events, "the end").await.is_none() {
            ended = true;
            break;
        }
    }
    assert!(ended);
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
    let e = cam.events().await.err().unwrap();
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
    fake.set_down(false);
    assert!(cam.refresh_info().await.is_ok());

    // The trial lapsed: said plainly, and the camera isn't signed out.
    fake.set_plan_expired(true);
    fake.expire();
    tokio::time::sleep(Duration::from_millis(600)).await;
    let e = cam.refresh_info().await.err().unwrap();
    assert!(matches!(e, DriverError::Offline(ref m) if m.contains("renew")), "{e:?}");
    fake.set_plan_expired(false);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(cam.refresh_info().await.is_ok());
    cam.close().await;
}
