//! The Nest driver against the fake Google (`camstead_nest::fake`): the
//! consent page and the code pasted back, the shared devices as channels,
//! the login kept instead of the client's secret, no video before the
//! owner turns it on, live video through Google's WebRTC (a doorbell) and
//! RTSPS (an older camera, its certificate checked through the fake's
//! authority) into the hub's own media sources, the stream stopped when
//! nobody watches and extended while someone does, events from Pub/Sub, an
//! event's picture, a camera moved to a hub, access revoked and allowed
//! again. Nothing secret in a log line. (Alone in its test binary: it
//! captures logs, hub/AGENTS.md's Traps.)

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD, MakerCloudError};
use camstead_nest::Login;
use camstead_nest::fake::{FakeNest, Options as FakeOptions};
use common::*;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nest_doorbell_and_camera_from_consent_to_live_video() {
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
    let fake = FakeNest::start(FakeOptions::default()).await;
    let o = fake.options().clone();
    let f = factory(&fake);
    assert_eq!(f.account_host(&o.project), Some(camstead_nest::account_host(&o.project)));

    // The form alone: Google's consent page to open, for this project and
    // client, with the scopes and a state.
    let url = consent_url(f.connect(&req(&fake, None, None)).await.err().unwrap());
    assert!(
        url.starts_with(&format!("{}partnerconnections/{}/auth?", fake.url(), o.project)),
        "{url}"
    );
    assert!(url.contains("access_type=offline") && url.contains("prompt=consent") && url.contains("state="));
    // What the browser ends on, after the owner allows it.
    let back = fake.consent(&url).await.unwrap();
    assert!(back.starts_with("https://www.google.com/?state="), "{back}");
    // Another consent's address (its state isn't this one's): refused, and
    // the code isn't spent.
    let state = url::Url::parse(&url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .to_string();
    let forged = back.replace(&state, "0000");
    assert_eq!(
        f.connect(&req(&fake, Some(&forged), None)).await.err().unwrap(),
        DriverError::maker("Google Nest", MakerCloudError::CodeWrong)
    );
    assert_eq!(fake.stats().exchanges, 0);
    // The right one: the shared devices to choose.
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake, Some(&back), None)).await else {
        panic!("a listing");
    };
    assert_eq!(device.kind, DeviceKind::Account);
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Garage Cam", "Front Door"], "sorted by Google's device id");
    assert!(
        device
            .channels
            .iter()
            .all(|c| c.capabilities.cloud_video.as_deref() == Some("nest"))
    );
    // The code is spent: the same address again is refused.
    assert_eq!(
        f.connect(&req(&fake, Some(&back), None)).await.err().unwrap(),
        DriverError::maker("Google Nest", MakerCloudError::CodeWrong)
    );

    // The doorbell, with no other consent (the sign-in is kept).
    let (door, info) = f.connect(&req(&fake, None, Some(1))).await.unwrap();
    assert_eq!((fake.stats().consents, fake.stats().exchanges), (1, 1));
    assert_eq!(info.name, "Front Door");
    assert!(info.capabilities.detections.contains(&Detection::Visitor));
    assert!(!info.capabilities.talk && !info.capabilities.snapshot);
    assert_eq!(info.extra["protocol"], "WEB_RTC");
    // What the hub keeps: Google's refresh token with the client, sealed by
    // the hub; never in the clear in `extra`'s other keys.
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let login = Login::decode(&kept).unwrap();
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);
    assert_eq!(login.client.secret, o.client_secret);
    assert!(!kept.contains(&o.client_secret) && kept.len() <= 512);
    let mut others = info.extra.clone();
    others.as_object_mut().unwrap().remove(KEEP_AS_PASSWORD);
    assert!(!others.to_string().contains(&login.rt));
    assert_eq!(door.host(), camstead_nest::account_host(&o.project));
    // No picture without an event.
    assert!(matches!(door.snapshot(StreamId::Sub).await, Err(DriverError::Unsupported(_))));
    assert!(
        matches!(door.open_talk().await, Err(DriverError::Unsupported(_))),
        "no talk-back in Google's API"
    );

    // No video before the owner turns it on, whoever asks.
    let source = open(door.as_ref(), StreamId::Main);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(source.frames_total(), 0);
    assert_eq!(
        commands(&fake, "GenerateWebRtcStream"),
        0,
        "nothing asked of Google before the opt-in"
    );
    source.stop();

    // Turned on: Google's WebRTC stream, frames and sound in the hub's own
    // media source (Google's answer fixed for str0m on the way).
    door.set_cloud_video(true);
    let source = source_of(door.as_ref(), StreamId::Main);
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
    assert!(
        tokio::time::timeout(Duration::from_secs(10), audio.recv())
            .await
            .expect("sound in time")
            .is_ok(),
        "the Opus tone as G.711"
    );
    assert_eq!((fake.stats().streams, fake.stats().streams_now), (1, 1));
    // Nobody watches: the source stops, and Google's stream is stopped.
    source.release();
    source.stop();
    until_fake(&fake, "Google's stream stopped", |s| s.streams_now == 0 && s.stopped >= 1).await;
    // Main and sub share one stream; off ends it at once.
    let main = open(door.as_ref(), StreamId::Main);
    let sub = open(door.as_ref(), StreamId::Sub);
    until("both play", || main.frames_total() >= 15 && sub.frames_total() >= 15).await;
    assert_eq!(fake.stats().streams, 2, "one more stream for both");
    door.set_cloud_video(false);
    until_fake(&fake, "stopped when turned off", |s| s.streams_now == 0 && s.stopped >= 2).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.stats().streams, 2, "no stream starts while off");
    for s in [main, sub] {
        s.release();
        s.stop();
    }

    // The older camera: RTSPS on Google's server, its certificate checked
    // through an authority (the fake's), H.264 and AAC.
    let (cam, info) = f.connect(&req(&fake, None, Some(0))).await.unwrap();
    assert_eq!((info.name.as_str(), info.extra["protocol"].as_str()), ("Garage Cam", Some("RTSP")));
    cam.set_cloud_video(true);
    let source = source_of(cam.as_ref(), StreamId::Sub);
    let mut audio = source.subscribe_audio();
    source.acquire();
    source.start();
    until("RTSPS frames", || source.frames_total() >= 30).await;
    assert!(
        tokio::time::timeout(Duration::from_secs(10), audio.recv())
            .await
            .expect("AAC in time")
            .is_ok(),
        "the AAC tone"
    );
    assert_eq!(fake.stats().rtsps_plays, 1);
    source.release();
    source.stop();
    until_fake(&fake, "the RTSP stream stopped", |s| s.streams_now == 0 && s.stopped >= 3).await;

    // Events from Pub/Sub: a chime as a short visitor pulse, motion and a
    // person; another device's aren't this one's.
    let mut events = door.events().await.unwrap();
    assert_eq!(events.next().await, Some(DriverEvent::Detections(Default::default())));
    fake.chime("fake-doorbell-1");
    fake.motion("fake-camera-2", false);
    let seen = tokio::time::timeout(Duration::from_secs(8), events.next())
        .await
        .expect("the chime")
        .unwrap();
    assert_eq!(seen, DriverEvent::Detections([Detection::Visitor].into()));
    let after = tokio::time::timeout(Duration::from_secs(8), events.next())
        .await
        .expect("its end")
        .unwrap();
    assert_eq!(after, DriverEvent::Detections(Default::default()));
    fake.motion("fake-doorbell-1", true);
    let seen = tokio::time::timeout(Duration::from_secs(8), events.next())
        .await
        .expect("the motion")
        .unwrap();
    assert_eq!(seen, DriverEvent::Detections([Detection::Motion, Detection::Person].into()));
    drop(events);
    until_fake(&fake, "every message acknowledged", |s| s.queued == 0 && s.acks >= 3).await;

    // The RTSP camera's event has a picture, within Google's 30 s.
    let mut cam_events = cam.events().await.unwrap();
    assert_eq!(cam_events.next().await, Some(DriverEvent::Detections(Default::default())));
    fake.motion("fake-camera-2", true);
    let seen = tokio::time::timeout(Duration::from_secs(8), cam_events.next())
        .await
        .expect("motion")
        .unwrap();
    assert!(matches!(seen, DriverEvent::Detections(d) if d.contains(&Detection::Motion)));
    // Meanwhile the access token ran out: it's refreshed with the same
    // refresh token (Google's don't turn over).
    fake.expire();
    let refreshes = fake.stats().refreshes;
    let jpeg = cam.snapshot(StreamId::Sub).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    assert_eq!(fake.stats().images, 1);
    drop(cam_events);
    assert_eq!(fake.stats().refreshes, refreshes + 1);
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);

    // A camera started again from what the hub stored works; one moved from
    // Phone only comes with its kept login as the password: no consent.
    let restored = f.restore(door.host(), &o.project, &kept, &info.extra).unwrap();
    assert!(restored.refresh_info().await.unwrap().is_some());
    let consents = fake.stats().consents;
    let moved = ConnectRequest {
        password: kept.clone(),
        options: json!({ "channel": 1 }),
        ..req(&fake, None, None)
    };
    let (moved, _) = f.connect(&moved).await.unwrap();
    assert_eq!(fake.stats().consents, consents);
    moved.close().await;

    // Access removed in the Partner Connections Manager: a refused login,
    // not tried again; signing in again (the hub's `PUT …/password` with
    // the kept login) asks for the consent once more.
    fake.revoke();
    // (The event's picture asks Google again: the refresh is refused.)
    assert_eq!(cam.snapshot(StreamId::Sub).await.err().unwrap(), DriverError::AuthFailed);
    let refused = fake.stats().refused_refreshes;
    assert_eq!(refused, 1);
    assert_eq!(cam.snapshot(StreamId::Sub).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(
        door.refresh_info().await.err().unwrap(),
        DriverError::AuthFailed,
        "the account's other cameras too"
    );
    assert_eq!(fake.stats().refused_refreshes, refused, "not tried again");
    let again = ConnectRequest {
        password: kept.clone(),
        options: json!({ "channel": 1, "oauth": {} }),
        ..req(&fake, None, None)
    };
    let url = consent_url(f.connect(&again).await.err().unwrap());
    let back = fake.consent(&url).await.unwrap();
    let again = ConnectRequest {
        options: json!({ "channel": 1, "oauth": { "code": back } }),
        ..again
    };
    let (_, info) = f.connect(&again).await.unwrap();
    let new = Login::decode(info.extra[KEEP_AS_PASSWORD].as_str().unwrap()).unwrap();
    assert_ne!(new.rt, login.rt);
    assert_eq!(new.client, login.client, "the same client");
    assert!(door.refresh_info().await.is_ok(), "the account's other cameras take the new login");

    door.close().await;
    cam.close().await;
    restored.close().await;

    // Nothing secret was logged: no client secret, code, token or link.
    let text = logs.text();
    assert!(!text.is_empty());
    for secret in [
        o.client_secret.as_str(),
        "4/0Afake",
        "1//0fake",
        "ya29.fake",
        "g.0.fake",
        "fake-extension-",
        &login.rt,
        &new.rt,
        &kept,
    ] {
        assert!(!text.contains(secret), "{secret} in the logs");
    }
}
