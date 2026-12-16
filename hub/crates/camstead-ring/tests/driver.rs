//! The Ring driver against the fake Ring cloud (`camstead_ring::fake`):
//! the sign-in with its code, the account's devices as channels, the
//! login kept instead of the password, no video before the owner turns it
//! on, live video through Ring's WebRTC and the camera's frame source
//! (opened by the hub's own media sources), the session ended when nobody
//! watches, dings, the token turned over, revoked, and a camera moved to a
//! hub. Nothing secret in a log line.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD, MakerCloudError};
use camstead_media::{Source, SourceConfig};
use camstead_ring::driver::Options;
use camstead_ring::fake::{FakeRing, Options as FakeOptions};
use camstead_ring::{Login, RingFactory};
use futures::StreamExt;
use serde_json::json;

/// Everything logged, to look for secrets in.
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

/// Ring's code asked for, as the fake's masked phone says where.
fn code_needed() -> DriverError {
    DriverError::maker("Ring", MakerCloudError::CodeNeeded("***00".into()))
}

fn factory(fake: &FakeRing) -> RingFactory {
    let mut opts = Options::at(&fake.url());
    opts.linger = Duration::from_millis(300);
    opts.poll_every = Duration::from_millis(200);
    RingFactory::new(opts)
}

fn req(fake: &FakeRing, code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake.options().email.clone(),
        password: fake.options().password.clone(),
        options: json!({ "makerCode": code, "channel": channel }),
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

/// The camera's `stream` as the hub sets it up: its `ring://` link, and its
/// own frame source (ADR 0059).
fn source_of(cam: &dyn CameraDriver, stream: StreamId) -> Source {
    let src = cam.stream_source(stream);
    assert_eq!(src.url, format!("ring://{}/{}", cam.host(), stream.as_str()));
    assert!(src.username.is_empty() && src.password.is_empty(), "no login in the link");
    let source = Source::new(SourceConfig {
        label: format!("front-door/{}", stream.as_str()),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
    assert!(source.has_frame_source());
    source
}

/// Waits for the fake Ring cloud to say so; says what it saw if it doesn't.
async fn until_fake(fake: &FakeRing, what: &str, ok: impl Fn(&camstead_ring::fake::Stats) -> bool) {
    for _ in 0..200 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ring_doorbell_from_sign_in_to_live_video() {
    let logs = Logs::default();
    let sink = logs.clone();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(move || sink.clone())
            .with_ansi(false)
            .finish(),
    );
    let fake = FakeRing::start(FakeOptions::default()).await;
    let f = factory(&fake);
    assert_eq!(
        f.account_host("Owner@example.com"),
        Some(camstead_ring::account_host("owner@example.com"))
    );

    // The password alone: Ring sends a code.
    let e = f.connect(&req(&fake, None, None)).await.err().unwrap();
    assert_eq!(e, code_needed());
    assert_eq!(fake.stats().codes_sent, 1);
    // A wrong code, then the right one: the account's devices to choose.
    assert_eq!(
        f.connect(&req(&fake, Some("000000"), None)).await.err().unwrap(),
        DriverError::maker("Ring", MakerCloudError::CodeWrong)
    );
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake, Some("123456"), None)).await else {
        panic!("a listing");
    };
    assert_eq!(device.kind, DeviceKind::Account);
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Driveway", "Front Door"], "in Ring's id order");
    assert!(
        device
            .channels
            .iter()
            .all(|c| c.capabilities.cloud_video.as_deref() == Some("ring"))
    );

    // The doorbell, without another code (the sign-in is kept).
    let (cam, info) = f.connect(&req(&fake, None, Some(1))).await.unwrap();
    assert_eq!(fake.stats().codes_sent, 1);
    assert_eq!(fake.stats().sign_ins, 1);
    assert_eq!(info.name, "Front Door");
    assert!(info.capabilities.detections.contains(&Detection::Visitor));
    assert!(info.capabilities.battery);
    // What the hub keeps: the refresh token Ring gave, never the password.
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let login = Login::decode(&kept).unwrap();
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);
    assert!(!kept.contains(&fake.options().password));
    assert_eq!(cam.host(), camstead_ring::account_host("owner@example.com"));

    // A snapshot comes from Ring's cloud from the start.
    let jpeg = cam.snapshot(StreamId::Sub).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));

    // No video before the owner turns it on, whoever asks: the driver's
    // live session refuses, and so does its frame source (the hub's).
    let source = source_of(cam.as_ref(), StreamId::Main);
    source.acquire();
    source.start();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0);
    assert_eq!(fake.stats().tickets, 0, "no live-view ticket before the opt-in");
    assert_eq!(fake.stats().live_views, 0);
    source.stop();

    // Turned on: Ring's session starts, frames come through the camera's
    // frame source into the hub's own media source, with sound.
    cam.set_cloud_video(true);
    let source = source_of(cam.as_ref(), StreamId::Main);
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
    let sound = tokio::time::timeout(Duration::from_secs(10), audio.recv())
        .await
        .expect("sound in time");
    assert!(sound.is_ok());
    let st = fake.stats();
    assert_eq!((st.tickets, st.live_views, st.live_now), (1, 1, 1));
    assert_eq!(st.activated, 1, "the session was activated (Ring ends it after ~70 s otherwise)");

    // Nobody watches: the hub's source stops, and Ring's session ends.
    source.release();
    source.stop();
    until_fake(&fake, "Ring's session ended", |s| s.live_now == 0 && s.live_ended >= 1).await;
    assert_eq!(fake.stats().live_now, 0);

    // Main and sub (a viewer and a recording) share one session.
    let open = |stream: StreamId| {
        let s = source_of(cam.as_ref(), stream);
        s.acquire();
        s.start();
        s
    };
    let main = open(StreamId::Main);
    let sub = open(StreamId::Sub);
    until("both play", || main.frames_total() >= 15 && sub.frames_total() >= 15).await;
    assert_eq!(fake.stats().live_views, 2, "one more session for both");
    // Turning it off ends the session in progress at once, and no other
    // starts (the sources keep asking).
    cam.set_cloud_video(false);
    until_fake(&fake, "ended when turned off", |s| s.live_now == 0 && s.live_ended >= 2).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.stats().live_views, 2);
    let frozen = main.frames_total();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(main.frames_total(), frozen);
    for s in [main, sub] {
        s.release();
        s.stop();
    }

    // A ding arrives as a short visitor pulse.
    let mut events = cam.events().await.unwrap();
    assert_eq!(events.next().await, Some(DriverEvent::Detections(Default::default())));
    fake.ding(30);
    fake.ding(12); // another device's
    let seen = tokio::time::timeout(Duration::from_secs(5), events.next())
        .await
        .expect("the ding")
        .unwrap();
    assert_eq!(seen, DriverEvent::Detections([Detection::Visitor].into()));
    let after = tokio::time::timeout(Duration::from_secs(8), events.next())
        .await
        .expect("its end")
        .unwrap();
    assert_eq!(after, DriverEvent::Detections(Default::default()));
    fake.motion(30, true);
    let seen = tokio::time::timeout(Duration::from_secs(5), events.next())
        .await
        .expect("the motion")
        .unwrap();
    assert_eq!(seen, DriverEvent::Detections([Detection::Motion, Detection::Person].into()));
    drop(events);

    // Ring turns the refresh token over: the hub hears the new one, and
    // the old one no longer works.
    let mut updates = cam.login_updates().unwrap();
    fake.expire();
    cam.snapshot(StreamId::Sub).await.unwrap();
    let next = tokio::time::timeout(Duration::from_secs(5), updates.next()).await.unwrap().unwrap();
    let next = Login::decode(&next).unwrap();
    assert_ne!(next.rt, login.rt);
    assert_eq!(next.hid, login.hid, "the same device to Ring");
    assert_eq!(fake.refresh_tokens(), vec![next.rt.clone()]);

    // A camera started again from what the hub stored works.
    let restored = f.restore(cam.host(), &fake.options().email, &next.encode(), &info.extra).unwrap();
    assert!(restored.snapshot(StreamId::Sub).await.is_ok());
    // A camera moved from Phone only to a hub comes with its stored login
    // as the password: added without signing in, no code.
    let codes = fake.stats().codes_sent;
    let moved = ConnectRequest {
        password: next.encode(),
        ..req(&fake, None, Some(0))
    };
    let (moved, _) = f.connect(&moved).await.unwrap();
    assert_eq!(fake.stats().codes_sent, codes);
    assert!(moved.snapshot(StreamId::Sub).await.is_ok());
    moved.close().await;

    // Revoked in Ring's Control Center: a refused login, and nothing tried
    // again until the owner signs in again.
    fake.revoke();
    fake.expire();
    assert_eq!(cam.snapshot(StreamId::Sub).await.err().unwrap(), DriverError::AuthFailed);
    let refused = fake.stats().refused_refreshes;
    assert_eq!(cam.snapshot(StreamId::Sub).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().refused_refreshes, refused, "not tried again");
    // Signing in again (the hub's `PUT …/password` with a code) fixes it.
    assert_eq!(f.connect(&req(&fake, None, Some(1))).await.err().unwrap(), code_needed());
    f.connect(&req(&fake, Some("123456"), Some(1))).await.unwrap();
    assert!(
        cam.snapshot(StreamId::Sub).await.is_ok(),
        "the account's other cameras take the new login"
    );

    cam.close().await;
    restored.close().await;

    // Nothing secret was logged: no password, code, token or ticket.
    let text = logs.text();
    assert!(!text.is_empty());
    for secret in [
        fake.options().password.as_str(),
        "123456",
        "fake-rt-",
        "fake-at-",
        "fake-ticket-",
        &login.rt,
        &next.rt,
    ] {
        assert!(!text.contains(secret), "{secret} in the logs");
    }
}
