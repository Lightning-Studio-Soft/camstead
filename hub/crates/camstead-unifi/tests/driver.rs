//! The driver against a fake Protect console (`tests/fake`): the API key
//! and its one try, the console's cameras as channels, their RTSP links
//! turned on and played at the console's address, the shared event feed
//! (drops, reconnects, cameras that leave), events to detections, a
//! doorbell's ring, snapshots, presets and talk-back. Never a real console.

#[allow(dead_code)]
mod fake;

use std::collections::BTreeSet;
use std::time::Duration;

use camstead_core::api::{Detection, DeviceKind, PtzDirection, PtzRequest, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo};
use camstead_unifi::{Timing, UnifiFactory};
use fake::{Config, Fake, FakeCamera, ended, ring, started};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::json;
use std::sync::Arc;

const KEY: &str = "fake-protect-api-key-0001";
const BULLET: &str = "66f0a1b2c3d4e5f6a7b8c901";
const DOORBELL: &str = "66f0a1b2c3d4e5f6a7b8c902";
const PTZ: &str = "66f0a1b2c3d4e5f6a7b8c903";

fn timing() -> Timing {
    Timing {
        request: Duration::from_secs(5),
        hold: Duration::from_secs(1800),
        pulse: Duration::from_millis(300),
        event_ttl: Duration::from_secs(2),
        ping: Duration::from_secs(1),
        stall: Duration::from_secs(3),
        spacing: Duration::from_millis(110),
        streams_check: Duration::from_secs(600),
    }
}

fn factory(fake: &Fake) -> UnifiFactory {
    UnifiFactory::with_timing(timing()).with_rtsp_port(fake.rtsp_port)
}

fn req(fake: &Fake, key: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: fake.host(),
        username: "api-key".into(),
        password: key.into(),
        options: json!({ "mainUrl": null, "subUrl": null, "channel": channel }),
    }
}

async fn add(f: &UnifiFactory, fake: &Fake, channel: u8) -> (Arc<dyn CameraDriver>, DriverInfo) {
    f.connect(&req(fake, KEY, Some(channel))).await.unwrap()
}

async fn next_detections(events: &mut BoxStream<'static, DriverEvent>) -> BTreeSet<Detection> {
    match tokio::time::timeout(Duration::from_secs(5), events.next()).await {
        Ok(Some(DriverEvent::Detections(d))) => d,
        other => panic!("no detections: {other:?}"),
    }
}

async fn ends(events: &mut BoxStream<'static, DriverEvent>) -> bool {
    matches!(tokio::time::timeout(Duration::from_secs(5), events.next()).await, Ok(None))
}

/// Waits until `f` holds (up to 5 s).
async fn eventually(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn the_consoles_cameras_are_its_channels() {
    let fake = Fake::start(Config::default()).await;
    let f = factory(&fake);
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req(&fake, KEY, None)).await else {
        panic!("a console answers with its cameras");
    };
    assert_eq!(device.kind, DeviceKind::Nvr);
    assert_eq!((device.name.as_str(), device.model.as_deref()), ("Home console", Some("UCG-Max")));
    let names: Vec<(u8, &str, bool)> = device.channels.iter().map(|c| (c.channel, c.name.as_str(), c.online)).collect();
    // By id, whatever order the console lists them in.
    assert_eq!(names, vec![(0, "Driveway", true), (1, "Front door", true)]);
    let bullet = &device.channels[0].capabilities;
    assert_eq!(
        bullet.detections,
        vec![
            Detection::Motion,
            Detection::Person,
            Detection::Vehicle,
            Detection::Pet,
            Detection::Cry
        ]
    );
    assert!(bullet.snapshot && bullet.audio && !bullet.talk && bullet.ptz.is_none());
    let door = &device.channels[1].capabilities;
    assert!(door.talk && door.detections.contains(&Detection::Visitor));
    let s = fake.stats();
    assert_eq!(s.refused, 0);
    assert!(s.streams_made.is_empty(), "listing turns nothing on");
}

#[tokio::test]
async fn a_camera_plays_its_links_at_the_consoles_address() {
    let fake = Fake::start(Config::default()).await;
    let f = factory(&fake);
    let (cam, info) = add(&f, &fake, 0).await;
    assert_eq!((info.name.as_str(), info.model.as_deref()), ("Driveway", Some("UVC G4 Bullet")));
    assert_eq!(
        (info.channel, info.serial.as_deref(), info.firmware.as_deref()),
        (Some(0), None, None)
    );
    assert!(!info.factory_login);
    // High and medium turned on, as Protect's own "RTSP" switches do.
    assert_eq!(
        fake.stats().streams_made,
        vec![(BULLET.to_string(), vec!["high".to_string(), "medium".to_string()])]
    );
    // The console's address, not the one in its links (192.0.2.10), and
    // its plain RTSP port.
    let main = cam.stream_source(StreamId::Main);
    let sub = cam.stream_source(StreamId::Sub);
    let base = format!("rtsp://127.0.0.1:{}", fake.rtsp_port);
    assert_eq!(main.url, format!("{base}/QaDrivewayHigh01"));
    assert_eq!(sub.url, format!("{base}/QaDrivewayMed001"));
    assert!(main.username.is_empty() && main.password.is_empty(), "the alias is the credential");
    let streams: Vec<(&str, &str, u32, u32)> = info
        .streams
        .iter()
        .map(|s| (s.id.as_str(), s.codec.as_str(), s.width, s.height))
        .collect();
    assert_eq!(streams, vec![("main", "h264", 896, 512), ("sub", "h264", 896, 512)]);
    assert_eq!(cam.host(), fake.host());
    // What it keeps: its id and the pin, never an alias.
    assert_eq!(info.extra["camera"], BULLET);
    assert_eq!(info.extra["pin"].as_str(), Some(fake.fingerprint.as_str()));
    let kept = info.extra.to_string();
    assert!(
        !kept.contains("QaDriveway") && !kept.contains("rtsp://") && !kept.contains("rtsps://"),
        "{kept}"
    );
    assert!(!kept.contains(KEY));

    // The doorbell had high on already: only medium is turned on. Both
    // cameras share the console.
    let (door, info) = add(&f, &fake, 1).await;
    assert_eq!(fake.stats().streams_made[1], (DOORBELL.to_string(), vec!["medium".to_string()]));
    assert_eq!(info.channel, Some(1));
    assert_eq!(f.live_consoles(), 1);
    assert!(door.stream_source(StreamId::Main).url.ends_with("/QaDoorHigh000001"));
    assert!(matches!(
        f.connect(&req(&fake, KEY, Some(2))).await,
        Err(DriverError::Unsupported(m)) if m.contains("no camera 3")
    ));
}

#[tokio::test]
async fn a_refused_key_is_sent_once() {
    let fake = Fake::start(Config::default()).await;
    let f = factory(&fake);
    for _ in 0..3 {
        assert_eq!(
            f.connect(&req(&fake, "not-the-key", None)).await.err(),
            Some(DriverError::AuthFailed)
        );
    }
    assert_eq!(fake.stats().refused, 1, "one try, then held");
    assert_eq!(f.held_keys(), 1);
    assert!(matches!(
        f.connect(&req(&fake, " ", None)).await,
        Err(DriverError::InvalidSetting(_))
    ));
    // The right key is another key: tried at once.
    assert!(matches!(
        f.connect(&req(&fake, KEY, None)).await,
        Err(DriverError::ChooseChannel(_))
    ));
    assert_eq!(fake.stats().refused, 1);

    // A key revoked while cameras run: their subscription is refused once,
    // and every later call (events, snapshots) is answered without asking.
    let (cam, info) = add(&f, &fake, 0).await;
    fake.set_key("a-new-key");
    let restored = factory(&fake).restore(&fake.host(), "api-key", KEY, &info.extra).unwrap();
    assert_eq!(restored.events().await.err(), Some(DriverError::AuthFailed));
    let before = fake.stats().refused;
    assert_eq!(restored.events().await.err(), Some(DriverError::AuthFailed));
    assert_eq!(restored.snapshot(StreamId::Sub).await.err(), Some(DriverError::AuthFailed));
    assert_eq!(fake.stats().refused, before);
    drop(cam);
}

#[tokio::test]
async fn events_become_detections() {
    let fake = Fake::start(Config::default()).await;
    let f = factory(&fake);
    let (cam, _) = add(&f, &fake, 0).await;
    let mut events = cam.events().await.unwrap();
    assert_eq!(fake.stats().event_opens, 1);
    // A person, then a car in the same event, then its end (uiprotect's
    // recorded lifecycle), the end sent again.
    fake.event(started("e1", "smartDetectZone", BULLET, &["person"]));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Person]));
    fake.event(json!({ "type": "update", "item": { "id": "e1", "modelKey": "event", "smartDetectTypes": ["person", "vehicle"] } }));
    assert_eq!(
        next_detections(&mut events).await,
        BTreeSet::from([Detection::Person, Detection::Vehicle])
    );
    fake.event(ended("e1"));
    assert!(next_detections(&mut events).await.is_empty());
    fake.event(ended("e1"));
    // The doorbell's motion isn't this camera's.
    fake.event(started("o1", "motion", DOORBELL, &[]));
    // Motion, an animal crossing a line, a baby crying.
    fake.event(started("m1", "motion", BULLET, &[]));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Motion]));
    fake.event(started("l1", "smartDetectLine", BULLET, &["animal"]));
    assert_eq!(
        next_detections(&mut events).await,
        BTreeSet::from([Detection::Motion, Detection::Pet])
    );
    fake.event(ended("l1"));
    fake.event(ended("m1"));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Motion]));
    assert!(next_detections(&mut events).await.is_empty());
    fake.event(started("a1", "smartAudioDetect", BULLET, &["alrmBabyCry"]));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Cry]));
    // An event whose end never comes ends by itself (event_ttl, 2 s here).
    let t = tokio::time::Instant::now();
    assert!(next_detections(&mut events).await.is_empty());
    assert!(t.elapsed() >= Duration::from_millis(1500), "{:?}", t.elapsed());
}

#[tokio::test]
async fn a_ring_is_a_visitor_for_a_moment() {
    let fake = Fake::start(Config::default()).await;
    let f = factory(&fake);
    let (door, _) = add(&f, &fake, 1).await;
    let mut events = door.events().await.unwrap();
    fake.event(ring("r1", DOORBELL));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Visitor]));
    assert!(next_detections(&mut events).await.is_empty(), "over after the pulse");
    // A package seen at the door: motion.
    fake.event(started("p1", "smartDetectZone", DOORBELL, &["package"]));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Motion]));
}

#[tokio::test]
async fn one_feed_for_the_console_and_it_comes_back_after_a_drop() {
    let fake = Fake::start(Config::default()).await;
    let f = factory(&fake);
    let (cam, _) = add(&f, &fake, 0).await;
    let (door, _) = add(&f, &fake, 1).await;
    let mut a = cam.events().await.unwrap();
    let mut b = door.events().await.unwrap();
    let s = fake.stats();
    assert_eq!((s.event_opens, s.device_opens, s.live_events, s.live_devices), (1, 1, 1, 1));
    // The console drops its sockets: both cameras' streams end.
    fake.drop_sockets();
    assert!(ends(&mut a).await && ends(&mut b).await);
    assert!(eventually(|| fake.stats().live_events == 0).await);
    // The hub subscribes again: one feed again, and events go on.
    let mut a = cam.events().await.unwrap();
    let mut b = door.events().await.unwrap();
    assert_eq!(fake.stats().event_opens, 2);
    fake.event(started("e2", "smartDetectZone", BULLET, &["person"]));
    assert_eq!(next_detections(&mut a).await, BTreeSet::from([Detection::Person]));
    fake.event(ring("r2", DOORBELL));
    assert_eq!(next_detections(&mut b).await, BTreeSet::from([Detection::Visitor]));
    // Nobody listening: the feed closes its sockets.
    drop(a);
    drop(b);
    fake.event(started("e3", "motion", BULLET, &[]));
    assert!(eventually(|| fake.stats().live_events == 0 && fake.stats().live_devices == 0).await);
}

#[tokio::test]
async fn a_camera_that_leaves_protect_ends_its_stream() {
    let fake = Fake::start(Config::default()).await;
    let f = factory(&fake);
    let (cam, _) = add(&f, &fake, 0).await;
    let (door, _) = add(&f, &fake, 1).await;
    let mut a = cam.events().await.unwrap();
    let mut b = door.events().await.unwrap();
    fake.set_state(BULLET, "DISCONNECTED");
    assert!(ends(&mut a).await);
    assert!(
        matches!(cam.events().await, Err(DriverError::Offline(m)) if m.contains("disconnected")),
        "Protect says it's gone: no subscription"
    );
    // The doorbell's stream goes on.
    fake.event(ring("r3", DOORBELL));
    assert_eq!(next_detections(&mut b).await, BTreeSet::from([Detection::Visitor]));
    fake.set_state(BULLET, "CONNECTED");
    let mut a = cam.events().await.unwrap();
    fake.event(started("e4", "motion", BULLET, &[]));
    assert_eq!(next_detections(&mut a).await, BTreeSet::from([Detection::Motion]));
    // A snapshot of a camera Protect can't reach answers offline.
    fake.set_state(BULLET, "DISCONNECTED");
    assert!(matches!(cam.snapshot(StreamId::Sub).await, Err(DriverError::Offline(_))));
}

#[tokio::test]
async fn restored_cameras_read_their_links_when_they_subscribe() {
    let fake = Fake::start(Config::default()).await;
    let (_, info) = add(&factory(&fake), &fake, 0).await;
    // After a restart: nothing contacted, no alias known.
    let f = factory(&fake);
    let before = fake.stats().requests;
    let cam = f.restore(&fake.host(), "api-key", KEY, &info.extra).unwrap();
    assert_eq!(fake.stats().requests, before);
    assert_eq!(
        cam.stream_source(StreamId::Main).url,
        format!("rtsp://127.0.0.1:{}/", fake.rtsp_port)
    );
    let _events = cam.events().await.unwrap();
    assert!(cam.stream_source(StreamId::Main).url.ends_with("/QaDrivewayHigh01"));
    let refreshed = cam.refresh_info().await.unwrap().unwrap();
    assert_eq!((refreshed.channel, refreshed.name.as_str()), (Some(0), "Driveway"));
    assert_eq!(refreshed.streams[0].codec, "h264");
    assert!(f.restore(&fake.host(), "api-key", KEY, &json!({})).is_err());
}

#[tokio::test]
async fn another_certificate_is_refused() {
    let fake = Fake::start(Config::default()).await;
    let (_, mut info) = add(&factory(&fake), &fake, 0).await;
    info.extra["pin"] = json!("00".repeat(32));
    let cam = factory(&fake).restore(&fake.host(), "api-key", KEY, &info.extra).unwrap();
    match cam.events().await {
        Err(DriverError::Offline(m)) => assert!(m.contains("certificate changed"), "{m}"),
        other => panic!("{:?}", other.err()),
    }
    assert!(matches!(cam.snapshot(StreamId::Sub).await, Err(DriverError::Offline(m)) if m.contains("certificate")));
    assert_eq!(fake.stats().refused, 0, "the key never went to it");
}

#[tokio::test]
async fn rotated_links_are_played_after_the_next_subscription() {
    let fake = Fake::start(Config::default()).await;
    let f = UnifiFactory::with_timing(Timing {
        streams_check: Duration::from_millis(500),
        ..timing()
    })
    .with_rtsp_port(fake.rtsp_port);
    let (cam, _) = add(&f, &fake, 0).await;
    let mut events = cam.events().await.unwrap();
    fake.rotate(BULLET);
    assert!(ends(&mut events).await, "new links end the stream");
    assert!(cam.stream_source(StreamId::Main).url.ends_with("/QaDrivewayHigh0R"));
    let _events = cam.events().await.unwrap();
    let info = cam.refresh_info().await.unwrap().unwrap();
    assert_eq!(info.streams.len(), 2);
    assert!(fake.stats().describes.iter().any(|p| p == "QaDrivewayHigh0R"));
}

#[tokio::test]
async fn snapshots_presets_and_talk_back() {
    let talk = camstead_udp::bind("127.0.0.1:0").await.unwrap();
    let fake = Fake::start(Config {
        cameras: vec![FakeCamera::bullet(), FakeCamera::doorbell(), FakeCamera::ptz()],
        talk_port: talk.local_addr().unwrap().port(),
        ..Config::default()
    })
    .await;
    let f = factory(&fake);
    let (cam, _) = add(&f, &fake, 0).await;
    assert!(cam.snapshot(StreamId::Sub).await.unwrap().starts_with(&[0xff, 0xd8]));
    cam.snapshot(StreamId::Main).await.unwrap();
    assert_eq!(
        fake.stats().snapshots,
        vec![(BULLET.to_string(), "false".to_string()), (BULLET.to_string(), "true".to_string())]
    );
    assert!(matches!(cam.ptz_presets().await, Err(DriverError::Unsupported(_))));
    assert!(matches!(cam.open_talk().await, Err(DriverError::Unsupported(_))));
    assert!(matches!(cam.siren(true, Some(1)).await, Err(DriverError::Unsupported(_))));

    // The PTZ: H.265 ("Enhanced"), presets by slot, no moves.
    let (ptz, info) = add(&f, &fake, 2).await;
    assert_eq!(info.streams[0].codec, "h265");
    let caps = info.capabilities.ptz.unwrap();
    assert!(caps.presets && !caps.pan && !caps.tilt && !caps.zoom);
    let presets = ptz.ptz_presets().await.unwrap();
    assert_eq!(presets.presets.len(), 9);
    assert_eq!((presets.presets[0].id, presets.presets[0].name.as_str()), (0, "Home"));
    ptz.ptz(&PtzRequest::Preset { preset: 0 }).await.unwrap();
    ptz.ptz(&PtzRequest::Preset { preset: 2 }).await.unwrap();
    ptz.ptz(&PtzRequest::Guard).await.unwrap();
    assert_eq!(
        fake.stats().gotos,
        vec![(PTZ.to_string(), -1), (PTZ.to_string(), 1), (PTZ.to_string(), -1)]
    );
    // Slot 6 was never saved on it: the console says so.
    assert!(ptz.ptz(&PtzRequest::Preset { preset: 7 }).await.is_err());
    assert!(matches!(
        ptz.ptz(&PtzRequest::Preset { preset: 9 }).await,
        Err(DriverError::InvalidSetting(_))
    ));
    assert!(matches!(
        ptz.ptz(&PtzRequest::Move {
            direction: PtzDirection::Left,
            speed: None
        })
        .await,
        Err(DriverError::Unsupported(_))
    ));
    assert!(matches!(ptz.save_ptz_preset("Gate").await, Err(DriverError::Unsupported(_))));

    // The doorbell's speaker: Opus over RTP where the session says.
    let (door, _) = add(&f, &fake, 1).await;
    let mut sink = door.open_talk().await.unwrap();
    assert_eq!(sink.sample_rate(), 8000);
    sink.send_pcm(&[1000i16; 480]).await.unwrap();
    sink.close().await;
    let mut buf = [0u8; 1500];
    let n = tokio::time::timeout(Duration::from_secs(2), talk.recv(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert!(n > 12 && buf[0] == 0x80 && buf[1] & 0x7f == 97);
    assert_eq!(fake.stats().talk_sessions, 1);
}

#[tokio::test]
async fn requests_stay_under_the_consoles_rate() {
    let fake = Fake::start(Config::default()).await;
    let f = factory(&fake);
    let (cam, _) = add(&f, &fake, 0).await;
    for _ in 0..15 {
        cam.snapshot(StreamId::Sub).await.unwrap();
    }
    assert_eq!(fake.stats().too_many, 0);
    // Without the spacing the console would have answered 429.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let fast = UnifiFactory::with_timing(Timing {
        spacing: Duration::ZERO,
        ..timing()
    })
    .with_rtsp_port(fake.rtsp_port);
    let (quick, _) = add(&fast, &fake, 0).await;
    let mut busy = false;
    for _ in 0..15 {
        if let Err(DriverError::Offline(m)) = quick.snapshot(StreamId::Sub).await {
            busy |= m.contains("busy");
        }
    }
    assert!(busy && fake.stats().too_many > 0);
}

#[tokio::test]
async fn an_old_protect_without_the_devices_socket_still_has_events() {
    let fake = Fake::start(Config {
        devices_socket: false,
        ..Config::default()
    })
    .await;
    let f = factory(&fake);
    let (cam, _) = add(&f, &fake, 0).await;
    let mut events = cam.events().await.unwrap();
    assert_eq!(fake.stats().device_opens, 0);
    fake.event(started("e5", "motion", BULLET, &[]));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Motion]));
}
