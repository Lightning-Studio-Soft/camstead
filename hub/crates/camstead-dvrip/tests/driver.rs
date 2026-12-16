//! The driver against a fake DVRIP device (`tests/fake`): the probe, logins
//! and the lockout, keepalives, a camera's details, a kit's channels on one
//! session, alarms with drops and reconnects, the codec switch, PTZ and
//! presets, snapshots, logging out. Never a real camera.

#[allow(dead_code)]
mod fake;

use std::collections::BTreeSet;
use std::time::Duration;

use camstead_core::api::{Detection, PtzDirection, PtzRequest, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_dvrip::{DvripFactory, Timing};
use fake::{Config, Fake};
use futures::StreamExt;
use serde_json::json;

fn timing() -> Timing {
    Timing {
        connect: Duration::from_secs(2),
        request: Duration::from_secs(3),
        pulse: Duration::from_millis(300),
        held_max: Duration::from_secs(60),
        hold: Duration::from_secs(1800),
    }
}

fn req(fake: &Fake, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: fake.host(),
        username: "admin".into(),
        password: password.into(),
        options: json!({ "channel": channel }),
    }
}

const PASS: &str = "fake-xm-pass";

async fn next_detections(events: &mut futures::stream::BoxStream<'static, DriverEvent>) -> BTreeSet<Detection> {
    match tokio::time::timeout(Duration::from_secs(5), events.next()).await {
        Ok(Some(DriverEvent::Detections(d))) => d,
        other => panic!("no detections: {other:?}"),
    }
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
async fn adds_a_camera_with_what_it_has() {
    let fake = Fake::start(Config::default()).await;
    let factory = DvripFactory::with_timing(timing());
    let (cam, info) = factory.connect(&req(&fake, PASS, None)).await.unwrap();
    assert_eq!(info.name, "Porch");
    assert_eq!(info.model.as_deref(), Some("XM530_50H20L_FAKE"));
    assert_eq!(info.firmware.as_deref(), Some("V5.00.R02.000529B2.10010.040600.0000000"));
    assert_eq!(info.serial.as_deref(), Some("FAKE0XM0000000001"));
    assert_eq!(info.channel, None);
    assert!(!info.factory_login);
    let streams: Vec<(&str, &str, u32, u32)> = info
        .streams
        .iter()
        .map(|s| (s.id.as_str(), s.codec.as_str(), s.width, s.height))
        .collect();
    assert_eq!(streams, vec![("main", "h265", 1920, 1080), ("sub", "h264", 704, 576)]);
    let caps = &info.capabilities;
    let ptz = caps.ptz.as_ref().unwrap();
    assert!(ptz.pan && ptz.tilt && ptz.presets && !ptz.zoom);
    assert!(caps.snapshot && caps.codec_switch && caps.audio && !caps.siren && !caps.talk);
    assert_eq!(caps.detections, vec![Detection::Motion, Detection::Person]);
    // The login goes into the path for the RTSP client, and nowhere else.
    let main = cam.stream_source(StreamId::Main);
    assert_eq!(
        main.url,
        format!("rtsp://127.0.0.1:554/user=admin&password={PASS}&channel=1&stream=0.sdp?real_stream")
    );
    assert_eq!(
        cam.stream_source(StreamId::Sub).url,
        format!("rtsp://127.0.0.1:554/user=admin&password={PASS}&channel=1&stream=1.sdp?real_stream")
    );
    assert!(!info.extra.to_string().contains(PASS), "{}", info.extra);
    let s = fake.stats();
    assert_eq!((s.good_logins, s.failed_logins, s.before_login), (1, 0, 0));
    assert_eq!(s.snaps, 1, "one OPSNAP to know it answers");

    // A restart rebuilds it from what it kept, without asking the camera.
    let before = fake.stats().requests.len();
    let restored = factory.restore(&fake.host(), "admin", PASS, &info.extra).unwrap();
    assert_eq!(restored.stream_source(StreamId::Sub).url, cam.stream_source(StreamId::Sub).url);
    assert_eq!(fake.stats().requests.len(), before);
}

#[tokio::test]
async fn the_probe_and_the_guess_connect_and_send_nothing() {
    let fake = Fake::start(Config::default()).await;
    let factory = DvripFactory::with_timing(timing());
    // On a port other than 34567 an open port is only a guess, asked once
    // no brand recognised the address (an ONVIF or RTSP port opens too).
    assert!(!factory.probe(&fake.host()).await);
    assert!(factory.guess(&fake.host()).await);
    assert!(eventually(|| fake.stats().connections == 1).await);
    let s = fake.stats();
    assert_eq!(
        (s.good_logins, s.failed_logins, s.before_login),
        (0, 0, 0),
        "not a byte: no login, no request"
    );
    // Nothing listening: no.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(!factory.guess(&format!("127.0.0.1:{closed}")).await);
    assert_eq!(factory.discovery_port(), Some(34567));
}
#[tokio::test]
async fn a_wrong_password_is_tried_once_and_held() {
    let fake = Fake::start(Config::default()).await;
    let factory = DvripFactory::with_timing(timing());
    let wrong = req(&fake, "not-the-password", None);
    assert!(matches!(factory.connect(&wrong).await, Err(DriverError::AuthFailed)));
    assert_eq!(fake.stats().failed_logins, 1, "one try");
    // The owner tries again; the hub's event loop keeps asking a restored
    // camera: nothing reaches the camera.
    let connections = fake.stats().connections;
    assert!(matches!(factory.connect(&wrong).await, Err(DriverError::AuthFailed)));
    let extra = json!({ "rtspPort": 554, "channels": 1, "port": fake.port() });
    let cam = factory.restore(&fake.host(), "admin", "not-the-password", &extra).unwrap();
    for _ in 0..5 {
        assert!(matches!(cam.events().await, Err(DriverError::AuthFailed)));
        assert!(matches!(cam.snapshot(StreamId::Sub).await, Err(DriverError::AuthFailed)));
    }
    let s = fake.stats();
    assert_eq!((s.failed_logins, s.connections), (1, connections), "held, not even connected");
    // Another password is a new login: tried (once).
    assert!(matches!(
        factory.connect(&req(&fake, "still-wrong", None)).await,
        Err(DriverError::AuthFailed)
    ));
    assert_eq!(fake.stats().failed_logins, 2);
    assert!(factory.connect(&req(&fake, PASS, None)).await.is_ok());
}

#[tokio::test]
async fn a_lock_holds_every_login_to_the_device() {
    let fake = Fake::start(Config {
        lock_after: Some(1),
        ..Config::default()
    })
    .await;
    let factory = DvripFactory::with_timing(timing());
    assert!(matches!(
        factory.connect(&req(&fake, "wrong", None)).await,
        Err(DriverError::AuthFailed)
    ));
    assert!(fake.stats().locked);
    // The right password, now: the device answers 205, and the hub holds
    // every login to that address.
    assert!(matches!(
        factory.connect(&req(&fake, PASS, None)).await,
        Err(DriverError::LockedOut(Some(1800)))
    ));
    let connections = fake.stats().connections;
    for password in [PASS, "another"] {
        assert!(matches!(
            factory.connect(&req(&fake, password, None)).await,
            Err(DriverError::LockedOut(Some(_)))
        ));
    }
    assert_eq!(fake.stats().connections, connections, "nothing sent while it's locked");
    assert_eq!(fake.stats().good_logins, 0);
}

#[tokio::test]
async fn keepalives_hold_the_session() {
    let fake = Fake::start(Config {
        alive_interval: 1,
        session_timeout: Some(Duration::from_millis(2500)),
        ..Config::default()
    })
    .await;
    let factory = DvripFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, PASS, None)).await.unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    let s = fake.stats();
    assert!(s.keepalives >= 3, "{} keepalives", s.keepalives);
    assert_eq!((s.open_sessions, s.good_logins), (1, 1), "the session it opened is still the one");
    // The last camera to close logs out.
    cam.close().await;
    assert!(eventually(|| fake.stats().open_sessions == 0).await);
    assert_eq!(fake.stats().logouts, 1);
}

#[tokio::test]
async fn a_session_the_device_forgot_is_logged_into_again() {
    let fake = Fake::start(Config::default()).await;
    let factory = DvripFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, PASS, None)).await.unwrap();
    fake.forget_sessions();
    assert!(cam.video_codec().await.is_ok(), "answered on a new session");
    let s = fake.stats();
    assert_eq!((s.good_logins, s.failed_logins), (2, 0));
}

#[tokio::test]
async fn a_kit_lists_its_channels_and_shares_one_session() {
    let fake = Fake::start(Config {
        device_type: "NVR".into(),
        analog: 0,
        digital: 4,
        titles: vec!["Gate".into(), "Drive".into(), "Yard".into(), "".into()],
        online: 3,
        ..Config::default()
    })
    .await;
    let factory = DvripFactory::with_timing(timing());
    let listing = match factory.connect(&req(&fake, PASS, None)).await {
        Err(DriverError::ChooseChannel(d)) => d,
        other => panic!("no listing: {:?}", other.map(|(_, i)| i)),
    };
    let names: Vec<(&str, bool)> = listing.channels.iter().map(|c| (c.name.as_str(), c.online)).collect();
    assert_eq!(names, [("Gate", true), ("Drive", true), ("Yard", true), ("Channel 4", false)]);
    assert_eq!(listing.model.as_deref(), Some("XM530_50H20L_FAKE"));
    assert!(eventually(|| fake.stats().logouts == 1).await, "the listing's session logged out");

    let logins = fake.stats().good_logins;
    let (gate, gate_info) = factory.connect(&req(&fake, PASS, Some(0))).await.unwrap();
    let (yard, yard_info) = factory.connect(&req(&fake, PASS, Some(2))).await.unwrap();
    assert_eq!(fake.stats().good_logins, logins + 1, "one login for the kit");
    assert_eq!((gate_info.channel, yard_info.channel), (Some(0), Some(2)));
    assert_eq!((gate_info.name.as_str(), yard_info.name.as_str()), ("Gate", "Yard"));
    assert_eq!(gate_info.serial, None, "a recorder's serial isn't the camera's");
    assert!(yard.stream_source(StreamId::Main).url.contains("&channel=3&stream=0.sdp"));
    // Its network cameras aren't in Simplify.Encode: codecs come from the stream.
    assert!(gate_info.streams.iter().all(|s| s.codec == "unknown"));
    assert!(!gate_info.capabilities.codec_switch);

    // One AlarmSet; each camera keeps its own channel.
    let mut g = gate.events().await.unwrap();
    let mut y = yard.events().await.unwrap();
    assert_eq!(fake.stats().guards, 1);
    fake.alarm(2, "HumanDetect", Some("Start"));
    assert_eq!(next_detections(&mut y).await, BTreeSet::from([Detection::Person]));
    fake.alarm(0, "VideoMotion", Some("Start"));
    assert_eq!(next_detections(&mut g).await, BTreeSet::from([Detection::Motion]));
    gate.close().await;
    assert_eq!(fake.stats().logouts, 1, "the yard still holds the session");
    yard.close().await;
    assert!(eventually(|| fake.stats().logouts == 2).await);
}

#[tokio::test]
async fn alarms_become_detections_and_come_back_after_a_drop() {
    let fake = Fake::start(Config::default()).await;
    let factory = DvripFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, PASS, None)).await.unwrap();
    let mut events = cam.events().await.unwrap();
    assert!(eventually(|| fake.stats().guarded_sessions == 1).await);
    fake.alarm(0, "VideoMotion", Some("Start"));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Motion]));
    fake.alarm(0, "HumanDetect", Some("Start"));
    assert_eq!(
        next_detections(&mut events).await,
        BTreeSet::from([Detection::Motion, Detection::Person])
    );
    fake.alarm(0, "VideoMotion", Some("Stop"));
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Person]));
    // Tampering is logged, not a kind; another channel isn't this camera's
    // when there's one channel either (it's filtered only on kits).
    fake.alarm(0, "VideoBlind", Some("Start"));
    fake.alarm(0, "HumanDetect", Some("Stop"));
    assert!(next_detections(&mut events).await.is_empty());
    // A moment without a status passes by itself.
    fake.alarm(0, "HumanDetect", None);
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Person]));
    assert!(next_detections(&mut events).await.is_empty());

    // The device drops the session: the stream ends; asked again, the driver
    // logs in again and asks for alarms again.
    fake.drop_sessions();
    let end = tokio::time::timeout(Duration::from_secs(5), events.next()).await;
    assert!(matches!(end, Ok(None)), "{end:?}");
    let mut again = cam.events().await.unwrap();
    let s = fake.stats();
    assert_eq!((s.good_logins, s.guards, s.failed_logins), (2, 2, 0));
    fake.alarm(0, "VideoMotion", Some("Start"));
    assert_eq!(next_detections(&mut again).await, BTreeSet::from([Detection::Motion]));
}

#[tokio::test]
async fn the_owner_switches_main_to_h264_and_it_reads_back() {
    let fake = Fake::start(Config {
        // Main takes both, the extra stream sends H.265 and takes only it.
        masks: Some((0x180, 0x100)),
        sub_codec: "H.265".into(),
        ..Config::default()
    })
    .await;
    let factory = DvripFactory::with_timing(timing());
    let (cam, info) = factory.connect(&req(&fake, PASS, None)).await.unwrap();
    assert!(info.capabilities.codec_switch);
    let before = cam.video_codec().await.unwrap();
    assert!(before.can_switch);
    assert_eq!(before.encoders[0].codecs, ["h264", "h265"]);
    assert_eq!(before.encoders[1].codecs, ["h265"]);
    assert!(matches!(cam.set_video_codec("h265").await, Err(DriverError::InvalidSetting(_))));
    let after = cam.set_video_codec("h264").await.unwrap();
    assert_eq!(after.encoders[0].codec, "h264");
    assert_eq!(after.encoders[1].codec, "h265", "the extra stream takes only H.265: left");
    let s = fake.stats();
    assert_eq!((s.main_codec.as_str(), s.sub_codec.as_str()), ("H.264", "H.265"));
    // The device's own table went back with only Compression changed.
    let written = s.encode_written.unwrap();
    assert_eq!(written[0]["MainFormat"]["Video"]["GOP"], 2);
    assert_eq!(written[0]["MainFormat"]["Video"]["BitRateControl"], "VBR");
    let refreshed = cam.refresh_info().await.unwrap().unwrap();
    assert!(!refreshed.capabilities.codec_switch);
    assert_eq!(refreshed.streams[0].codec, "h264");
    assert_eq!(cam.encoder_streams().await.unwrap().unwrap()[0].codec, "h264");

    // A device that takes the write and keeps H.265 says so.
    let stubborn = Fake::start(Config {
        ignore_codec_writes: true,
        ..Config::default()
    })
    .await;
    let (cam, _) = factory.connect(&req(&stubborn, PASS, None)).await.unwrap();
    assert!(matches!(cam.set_video_codec("h264").await, Err(DriverError::Other(_))));
}

#[tokio::test]
async fn ptz_moves_stops_and_keeps_presets() {
    let fake = Fake::start(Config::default()).await;
    let factory = DvripFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, PASS, None)).await.unwrap();
    cam.ptz(&PtzRequest::Move {
        direction: PtzDirection::Left,
        speed: Some(32),
    })
    .await
    .unwrap();
    cam.ptz(&PtzRequest::Move {
        direction: PtzDirection::Up,
        speed: Some(64),
    })
    .await
    .unwrap();
    cam.ptz(&PtzRequest::Stop).await.unwrap();
    assert_eq!(
        fake.stats().ptz,
        [
            "DirectionLeft 0 65535 4",
            "DirectionLeft 0 -1 8",
            "DirectionUp 0 65535 8",
            "DirectionUp 0 -1 4"
        ]
    );
    // Presets: saved in the first free number, named, renamed, gone to, deleted.
    assert!(cam.ptz_presets().await.unwrap().presets.is_empty());
    let p = cam.save_ptz_preset(" Gate ").await.unwrap();
    assert_eq!((p.id, p.name.as_str()), (1, "Gate"));
    assert_eq!(fake.stats().presets.get(&(0, 1)).map(String::as_str), Some("Gate"));
    let second = cam.save_ptz_preset("Yard").await.unwrap();
    assert_eq!(second.id, 2);
    let r = cam.rename_ptz_preset(1, "Front gate").await.unwrap();
    assert_eq!(r.name, "Front gate");
    assert_eq!(
        fake.stats().presets.get(&(0, 2)).map(String::as_str),
        Some("Yard"),
        "the other kept"
    );
    cam.ptz(&PtzRequest::Preset { preset: 1 }).await.unwrap();
    assert!(fake.stats().ptz.contains(&"GotoPreset 0 1 4".to_string()));
    cam.delete_ptz_preset(1).await.unwrap();
    let left = cam.ptz_presets().await.unwrap();
    assert_eq!(left.presets.iter().map(|p| p.id).collect::<Vec<_>>(), [2]);
    assert!(fake.stats().ptz.contains(&"ClearPreset 0 1 4".to_string()));
    assert!(matches!(
        cam.rename_ptz_preset(9, "Nope").await,
        Err(DriverError::InvalidSetting(_))
    ));
    assert!(matches!(cam.ptz(&PtzRequest::Guard).await, Err(DriverError::Unsupported(_))));

    // A camera that doesn't turn says so, and sends nothing.
    let fixed = Fake::start(Config {
        ptz: false,
        ..Config::default()
    })
    .await;
    let (cam, info) = factory.connect(&req(&fixed, PASS, None)).await.unwrap();
    assert!(info.capabilities.ptz.is_none());
    assert!(matches!(cam.ptz(&PtzRequest::Stop).await, Err(DriverError::Unsupported(_))));
    assert!(fixed.stats().ptz.is_empty());
}

#[tokio::test]
async fn snapshots_in_packets_and_a_device_without() {
    let fake = Fake::start(Config::default()).await;
    let factory = DvripFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, PASS, None)).await.unwrap();
    let jpeg = cam.snapshot(StreamId::Sub).await.unwrap();
    assert_eq!(jpeg.as_ref(), fake::test_jpeg().as_slice(), "three packets joined");

    let none = Fake::start(Config {
        snapshot: None,
        ..Config::default()
    })
    .await;
    let (cam, info) = factory.connect(&req(&none, PASS, None)).await.unwrap();
    assert!(!info.capabilities.snapshot);
    assert!(matches!(cam.snapshot(StreamId::Sub).await, Err(DriverError::Unsupported(_))));
    assert_eq!(none.stats().snaps, 1, "asked once, when added");
}

#[tokio::test]
async fn the_factory_login_and_a_camera_with_one_stream() {
    let fake = Fake::start(Config {
        password: String::new(),
        extra_enabled: false,
        rtsp_port: None,
        ..Config::default()
    })
    .await;
    let factory = DvripFactory::with_timing(timing());
    let (cam, info) = factory.connect(&req(&fake, "", None)).await.unwrap();
    assert!(info.factory_login, "admin with no password");
    assert_eq!(info.streams.len(), 1);
    assert_eq!(info.streams[0].id, StreamId::Sub);
    assert!(
        cam.stream_source(StreamId::Sub)
            .url
            .ends_with("/user=admin&password=&channel=1&stream=0.sdp?real_stream"),
        "the main stream, at RTSP's own port"
    );
    assert!(cam.stream_source(StreamId::Sub).url.starts_with("rtsp://127.0.0.1:554/"));
}
