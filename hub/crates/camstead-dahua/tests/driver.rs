//! The driver against a fake Dahua device (`tests/fake`): logins and the
//! lockout, a camera's details, a recorder's channels, events, the codec
//! switch, PTZ and presets, snapshots, light, siren (off only), privacy and
//! talk. Never a real camera.

#[allow(dead_code)]
mod fake;

use std::collections::BTreeSet;
use std::time::Duration;

use camstead_core::api::{Detection, LightRequest, PtzDirection, PtzRequest, StreamId};
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_dahua::{DahuaFactory, Timing};
use fake::{Config, Fake};
use futures::StreamExt;
use serde_json::json;

fn timing() -> Timing {
    Timing {
        request: Duration::from_secs(5),
        heartbeat: 1,
        stall: Duration::from_secs(3),
        pulse: Duration::from_millis(300),
        hold: Duration::from_secs(1800),
    }
}

fn req(fake: &Fake, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: fake.host(),
        username: "admin".into(),
        password: password.into(),
        options: json!({ "mainUrl": null, "subUrl": null, "channel": channel }),
    }
}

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
    let factory = DahuaFactory::with_timing(timing());
    let (cam, info) = factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
    assert_eq!(info.name, "Porch");
    assert_eq!(info.model.as_deref(), Some("Dahua IPC-HDW3849H-AS-PV"));
    assert_eq!(info.firmware.as_deref(), Some("2.800.0000000.8.R"));
    assert_eq!(info.serial.as_deref(), Some("FAKE0DAHUA0001"));
    assert_eq!(info.channel, None);
    let streams: Vec<(&str, &str, u32, u32)> = info
        .streams
        .iter()
        .map(|s| (s.id.as_str(), s.codec.as_str(), s.width, s.height))
        .collect();
    assert_eq!(streams, vec![("main", "h265", 2688, 1520), ("sub", "h264", 640, 360)]);
    let caps = &info.capabilities;
    let ptz = caps.ptz.as_ref().unwrap();
    assert!(ptz.pan && ptz.tilt && ptz.zoom && ptz.presets);
    assert!(caps.siren && caps.light && caps.talk && caps.audio && caps.snapshot && caps.privacy);
    assert_eq!(caps.detections, vec![Detection::Motion, Detection::Person, Detection::Vehicle]);
    let main = cam.stream_source(StreamId::Main);
    assert_eq!(main.url, "rtsp://127.0.0.1:554/cam/realmonitor?channel=1&subtype=0");
    assert_eq!((main.username.as_str(), main.password.as_str()), ("admin", "fake-dahua-pass"));
    assert_eq!(
        cam.stream_source(StreamId::Sub).url,
        "rtsp://127.0.0.1:554/cam/realmonitor?channel=1&subtype=1"
    );
    assert_eq!(fake.stats().failed_logins, 0);
    assert!(
        fake.stats().requests.iter().all(|r| !r.contains("mjpg")),
        "never MJPEG: it switches the sub stream"
    );

    // A restart rebuilds it from what it kept, without asking the camera.
    let before = fake.stats().requests.len();
    let restored = factory.restore(&fake.host(), "admin", "fake-dahua-pass", &info.extra).unwrap();
    assert_eq!(restored.stream_source(StreamId::Sub).url, cam.stream_source(StreamId::Sub).url);
    assert_eq!(fake.stats().requests.len(), before);
}

#[tokio::test]
async fn a_wrong_password_is_tried_once_and_held() {
    let fake = Fake::start(Config::default()).await;
    let factory = DahuaFactory::with_timing(timing());
    let wrong = req(&fake, "not-the-password", None);
    assert!(matches!(factory.connect(&wrong).await, Err(DriverError::AuthFailed)));
    assert_eq!(fake.stats().failed_logins, 1, "one try");
    // The owner tries again with the same password; the hub's event loop
    // keeps asking a restored camera: nothing reaches the camera.
    assert!(matches!(factory.connect(&wrong).await, Err(DriverError::AuthFailed)));
    let extra = json!({ "rtspPort": 554, "channels": 1 });
    let cam = factory.restore(&fake.host(), "admin", "not-the-password", &extra).unwrap();
    for _ in 0..5 {
        assert!(matches!(cam.events().await, Err(DriverError::AuthFailed)));
        assert!(matches!(cam.snapshot(StreamId::Sub).await, Err(DriverError::AuthFailed)));
    }
    assert_eq!(fake.stats().failed_logins, 1, "held, not tried again");
    assert!(!fake.stats().locked, "under the camera's lock (3)");
    // Another password is a new login: tried (once).
    assert!(matches!(
        factory.connect(&req(&fake, "still-wrong", None)).await,
        Err(DriverError::AuthFailed)
    ));
    assert_eq!(fake.stats().failed_logins, 2);
    // The right one works.
    let (_, info) = factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
    assert_eq!(info.name, "Porch");
}

#[tokio::test]
async fn a_lock_holds_every_login_to_the_camera() {
    let fake = Fake::start(Config {
        lock_after: Some(1),
        ..Config::default()
    })
    .await;
    let factory = DahuaFactory::with_timing(Timing {
        hold: Duration::from_millis(600),
        ..timing()
    });
    assert!(matches!(
        factory.connect(&req(&fake, "wrong-password", None)).await,
        Err(DriverError::AuthFailed)
    ));
    assert!(fake.stats().locked);
    let good = fake.stats().good_logins;
    // The right password isn't even tried while the camera is locked.
    assert!(matches!(
        factory.connect(&req(&fake, "fake-dahua-pass", None)).await,
        Err(DriverError::AuthFailed)
    ));
    assert_eq!((fake.stats().failed_logins, fake.stats().good_logins), (1, good), "not sent");
    // Once the hold and the camera's lock are over, it is.
    tokio::time::sleep(Duration::from_millis(700)).await;
    fake.unlock();
    factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
}

#[tokio::test]
async fn nonces_that_change_cost_no_failed_login() {
    for single_use in [false, true] {
        let fake = Fake::start(Config {
            single_use_nonces: single_use,
            ..Config::default()
        })
        .await;
        let factory = DahuaFactory::with_timing(timing());
        let (cam, _) = factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
        cam.snapshot(StreamId::Sub).await.unwrap();
        cam.ptz_presets().await.unwrap();
        // The camera restarted: every nonce it gave is gone (stale).
        fake.reset_nonces();
        cam.snapshot(StreamId::Main).await.unwrap();
        assert_eq!(fake.stats().failed_logins, 0, "single-use nonces: {single_use}");
    }
}

#[tokio::test]
async fn old_firmware_asks_for_basic_and_a_403_refuses() {
    let basic = Fake::start(Config {
        basic: true,
        ..Config::default()
    })
    .await;
    let factory = DahuaFactory::with_timing(timing());
    factory.connect(&req(&basic, "fake-dahua-pass", None)).await.unwrap();
    assert!(matches!(
        factory.connect(&req(&basic, "wrong-password", None)).await,
        Err(DriverError::AuthFailed)
    ));
    assert_eq!(basic.stats().failed_logins, 1);

    // The HTTP API answers a wrong digest with 403: the first call's 403 is
    // a refusal, held like a 401.
    let old = Fake::start(Config {
        forbid_wrong: true,
        ..Config::default()
    })
    .await;
    assert!(matches!(
        factory.connect(&req(&old, "wrong-password", None)).await,
        Err(DriverError::AuthFailed)
    ));
    assert!(matches!(
        factory.connect(&req(&old, "wrong-password", None)).await,
        Err(DriverError::AuthFailed)
    ));
    assert_eq!(old.stats().failed_logins, 1);
}

#[tokio::test]
async fn a_camera_with_its_cgi_off_says_so() {
    let fake = Fake::start(Config {
        cgi_off: true,
        ..Config::default()
    })
    .await;
    let factory = DahuaFactory::with_timing(timing());
    match factory.connect(&req(&fake, "fake-dahua-pass", None)).await {
        Err(DriverError::Unsupported(m)) => assert!(m.contains("CGI"), "{m}"),
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("added"),
    }
}

#[tokio::test]
async fn a_recorder_lists_its_channels_and_shares_one_event_stream() {
    let fake = Fake::start(Config {
        class: "NVR".into(),
        model: "NVR4108HS-8P-4KS2".into(),
        machine_name: "Recorder".into(),
        channels: vec!["Gate".into(), "Drive".into(), "Yard".into(), "Spare".into()],
        online: 3,
        speaker: true,
        ..Config::default()
    })
    .await;
    let factory = DahuaFactory::with_timing(timing());
    let device = match factory.connect(&req(&fake, "fake-dahua-pass", None)).await {
        Err(DriverError::ChooseChannel(d)) => d,
        other => panic!("{:?}", other.err()),
    };
    assert_eq!(device.name, "Recorder");
    let listed: Vec<(u8, &str, bool)> = device.channels.iter().map(|c| (c.channel, c.name.as_str(), c.online)).collect();
    assert_eq!(
        listed,
        vec![(0, "Gate", true), (1, "Drive", true), (2, "Yard", true), (3, "Spare", false)]
    );
    assert!(matches!(
        factory.connect(&req(&fake, "fake-dahua-pass", Some(9))).await,
        Err(DriverError::Unsupported(_))
    ));

    let (yard, info) = factory.connect(&req(&fake, "fake-dahua-pass", Some(2))).await.unwrap();
    assert_eq!((info.name.as_str(), info.channel, info.serial.as_deref()), ("Yard", Some(2), None));
    assert!(!info.capabilities.talk, "not through a recorder");
    assert_eq!(
        yard.stream_source(StreamId::Main).url,
        "rtsp://127.0.0.1:554/cam/realmonitor?channel=3&subtype=0"
    );
    let (gate, _) = factory.connect(&req(&fake, "fake-dahua-pass", Some(0))).await.unwrap();
    assert_eq!(factory.live_devices(), 1, "one login for the recorder");

    let mut yard_events = yard.events().await.unwrap();
    let mut gate_events = gate.events().await.unwrap();
    assert_eq!(fake.stats().attaches, 1, "one stream for both");
    fake.event("Code=VideoMotion;action=Start;index=0");
    fake.event("Code=SmartMotionHuman;action=Start;index=2");
    assert_eq!(next_detections(&mut yard_events).await, BTreeSet::from([Detection::Person]));
    assert_eq!(next_detections(&mut gate_events).await, BTreeSet::from([Detection::Motion]));
    drop(gate_events);
    drop(yard_events);
}

#[tokio::test]
async fn events_become_detections_and_the_stream_comes_back() {
    let fake = Fake::start(Config::default()).await;
    let factory = DahuaFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
    let mut events = cam.events().await.unwrap();
    fake.event("Code=SmartMotionHuman;action=Start;index=0");
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Person]));
    fake.event("Code=VideoMotion;action=Start;index=0");
    assert_eq!(
        next_detections(&mut events).await,
        BTreeSet::from([Detection::Motion, Detection::Person])
    );
    fake.event("Code=SmartMotionHuman;action=Stop;index=0");
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Motion]));
    fake.event("Code=VideoMotion;action=Stop;index=0");
    assert!(next_detections(&mut events).await.is_empty());
    // A tripwire crossed by a car: where it was (ADR 0112), a moment, then
    // all clear by itself, its box gone first.
    fake.event("Code=CrossLineDetection;action=Pulse;index=0;data={\n  \"Object\": { \"ObjectType\": \"Vehicle\", \"BoundingBox\": [2992,1136,4960,5192] },\n  \"Direction\": \"LeftToRight\"\n}");
    match tokio::time::timeout(Duration::from_secs(5), events.next()).await {
        Ok(Some(DriverEvent::Positions(p))) => {
            assert_eq!(p.len(), 1);
            assert_eq!(
                (p[0].kind, p[0].x, p[0].y, p[0].width, p[0].height),
                (Detection::Vehicle, 3652, 1387, 2403, 4951)
            );
        }
        other => panic!("no boxes: {other:?}"),
    }
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Vehicle]));
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), events.next()).await,
        Ok(Some(DriverEvent::Positions(p))) if p.is_empty()
    ));
    assert!(next_detections(&mut events).await.is_empty());
    // A doorbell press (Amcrest AD410's), and a view blocked (logged only).
    fake.event("Code=VideoBlind;action=Start;index=0");
    fake.event("Code=_DoTalkAction_;action=Pulse;index=0;data={\"Action\":\"Invite\",\"CallID\":\"1\"}");
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Visitor]));
    assert!(next_detections(&mut events).await.is_empty());

    // The camera drops the stream: it ends, and the next call attaches again.
    fake.drop_streams();
    assert!(tokio::time::timeout(Duration::from_secs(5), events.next()).await.unwrap().is_none());
    let mut again = cam.events().await.unwrap();
    assert_eq!(fake.stats().attaches, 2);
    fake.event("Code=VideoMotion;action=Start;index=0");
    assert_eq!(next_detections(&mut again).await, BTreeSet::from([Detection::Motion]));

    // Heartbeats (every second) keep it open past the stall limit (3 s)…
    assert!(
        tokio::time::timeout(Duration::from_secs(4), again.next()).await.is_err(),
        "still open"
    );
    // …and a stream gone quiet ends.
    fake.silence(true);
    assert!(tokio::time::timeout(Duration::from_secs(6), again.next()).await.unwrap().is_none());
    fake.silence(false);
    drop(again);
    assert!(eventually(|| fake.live_attaches() == 0).await, "nobody listens: closed");
}

#[tokio::test]
async fn an_amcrest_style_boundary_still_frames() {
    let fake = Fake::start(Config {
        spaced_boundary: true,
        ..Config::default()
    })
    .await;
    let factory = DahuaFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
    let mut events = cam.events().await.unwrap();
    fake.event("Code=CrossRegionDetection;action=Start;index=0;data={\"Object\":{\"ObjectType\":\"Human\"},\"Action\":\"Cross\"}");
    assert_eq!(next_detections(&mut events).await, BTreeSet::from([Detection::Person]));
}

#[tokio::test]
async fn the_owner_switches_main_to_h264_and_it_reads_back() {
    let fake = Fake::start(Config::default()).await;
    let factory = DahuaFactory::with_timing(timing());
    let (cam, info) = factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
    assert!(info.capabilities.codec_switch, "main sends H.265 and takes H.264");
    let codec = cam.video_codec().await.unwrap();
    assert!(codec.can_switch);
    let shown: Vec<(&str, u32, Option<StreamId>)> = codec.encoders.iter().map(|e| (e.codec.as_str(), e.width, e.stream)).collect();
    assert_eq!(
        shown,
        vec![("h265", 2688, Some(StreamId::Main)), ("h264", 640, Some(StreamId::Sub))]
    );
    assert_eq!(codec.encoders[0].codecs, vec!["h264", "h265"]);

    assert!(matches!(cam.set_video_codec("h265").await, Err(DriverError::InvalidSetting(_))));
    let after = cam.set_video_codec("h264").await.unwrap();
    assert!(!after.can_switch);
    assert_eq!(after.encoders[0].codec, "h264");
    assert_eq!(fake.codec(0, "MainFormat[0]").as_deref(), Some("H.264"));
    assert!(
        fake.stats()
            .requests
            .iter()
            .any(|r| r.contains("Encode[0].MainFormat[0].Video.Profile=Main"))
    );
    assert_eq!(
        fake.codec(0, "ExtraFormat[0]").as_deref(),
        Some("H.264"),
        "the sub stream was H.264: untouched"
    );
    assert!(
        matches!(cam.set_video_codec("h264").await, Err(DriverError::Unsupported(_))),
        "nothing left"
    );
    let info = cam.refresh_info().await.unwrap().unwrap();
    assert_eq!(info.streams[0].codec, "h264");
    assert!(!info.capabilities.codec_switch);

    // A recorder's H.265 Auto Switch puts it back: the next refresh says so.
    fake.set_codec(0, "MainFormat[0]", "H.265");
    let info = cam.refresh_info().await.unwrap().unwrap();
    assert_eq!(info.streams[0].codec, "h265");
    assert!(info.capabilities.codec_switch);

    // A camera that answers OK and keeps its codec: not confirmed.
    let stubborn = Fake::start(Config {
        ignore_codec_writes: true,
        ..Config::default()
    })
    .await;
    let (cam, _) = factory.connect(&req(&stubborn, "fake-dahua-pass", None)).await.unwrap();
    assert!(matches!(cam.set_video_codec("h264").await, Err(DriverError::Other(_))));
    // An H.264 camera has nothing to switch.
    let plain = Fake::start(Config {
        main_codec: "H.264".into(),
        ..Config::default()
    })
    .await;
    let (_, info) = factory.connect(&req(&plain, "fake-dahua-pass", None)).await.unwrap();
    assert!(!info.capabilities.codec_switch);
}

#[tokio::test]
async fn ptz_moves_stops_and_keeps_presets() {
    let fake = Fake::start(Config::default()).await;
    let factory = DahuaFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
    let mv = |direction| PtzRequest::Move {
        direction,
        speed: Some(32),
    };
    cam.ptz(&mv(PtzDirection::Left)).await.unwrap();
    cam.ptz(&mv(PtzDirection::Left)).await.unwrap();
    cam.ptz(&mv(PtzDirection::RightUp)).await.unwrap();
    cam.ptz(&PtzRequest::Stop).await.unwrap();
    assert_eq!(
        fake.stats().ptz,
        vec![
            "start Left 0 4",
            "start Left 0 4",
            "stop Left 0 0",
            "start RightUp 4 4",
            "stop RightUp 0 0"
        ]
    );
    assert!(cam.ptz_position().await.unwrap().is_some());

    assert!(cam.ptz_presets().await.unwrap().presets.is_empty());
    let saved = cam.save_ptz_preset("  Front door ").await.unwrap();
    assert_eq!((saved.id, saved.name.as_str()), (1, "Front door"));
    let second = cam.save_ptz_preset("Drive").await.unwrap();
    assert_eq!(second.id, 2, "the first free slot");
    let renamed = cam.rename_ptz_preset(1, "Gate").await.unwrap();
    assert_eq!(renamed.name, "Gate");
    let presets = cam.ptz_presets().await.unwrap();
    assert_eq!(
        presets.presets.iter().map(|p| (p.id, p.name.as_str())).collect::<Vec<_>>(),
        vec![(1, "Gate"), (2, "Drive")]
    );
    assert_eq!(presets.max_presets, 255);
    cam.ptz(&PtzRequest::Preset { preset: 1 }).await.unwrap();
    assert!(fake.stats().ptz.contains(&"start GotoPreset 0 1".to_string()));
    cam.delete_ptz_preset(2).await.unwrap();
    assert_eq!(fake.presets().keys().copied().collect::<Vec<_>>(), vec![1]);
    assert!(matches!(cam.delete_ptz_preset(2).await, Err(DriverError::InvalidSetting(_))));
    assert!(matches!(cam.save_ptz_preset("").await, Err(DriverError::InvalidSetting(_))));
    assert!(matches!(cam.ptz(&PtzRequest::Guard).await, Err(DriverError::Unsupported(_))));
}

#[tokio::test]
async fn snapshots_light_siren_privacy_and_talk() {
    let fake = Fake::start(Config::default()).await;
    let factory = DahuaFactory::with_timing(timing());
    let (cam, _) = factory.connect(&req(&fake, "fake-dahua-pass", None)).await.unwrap();
    let jpeg = cam.snapshot(StreamId::Sub).await.unwrap();
    assert!(
        jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]),
        "the doorbell trailer is gone"
    );

    assert!(!cam.light().await.unwrap().on);
    assert!(
        cam.set_light(&LightRequest {
            on: true,
            brightness: None
        })
        .await
        .unwrap()
        .on
    );
    assert_eq!(fake.lights(), (true, false));
    assert!(
        !cam.set_light(&LightRequest {
            on: false,
            brightness: None
        })
        .await
        .unwrap()
        .on
    );
    // The siren: only ever switched off here.
    cam.siren(false, None).await.unwrap();
    assert_eq!(fake.stats().coax, vec!["type=1 io=1", "type=1 io=2", "type=2 io=2"]);

    assert!(!cam.privacy().await.unwrap());
    assert!(cam.set_privacy(true).await.unwrap());
    assert!(fake.lens());
    assert!(!cam.set_privacy(false).await.unwrap());

    let mut talk = cam.open_talk().await.unwrap();
    assert_eq!(talk.sample_rate(), 8000);
    for _ in 0..50 {
        talk.send_pcm(&[0i16; 160]).await.unwrap();
    }
    assert!(eventually(|| fake.stats().audio_bytes >= 7 * 1024).await, "{:?}", fake.stats());
    talk.close().await;
    assert!(
        eventually(|| fake.stats().audio_bytes == 8000).await,
        "{}",
        fake.stats().audio_bytes
    );
    let s = fake.stats();
    assert_eq!(s.audio_framing.as_deref(), Some("length"), "Content-Length, not chunked");
    assert_eq!(s.audio_type.as_deref(), Some("Audio/G.711A"));
    assert_eq!(s.failed_logins, 0);
}

#[tokio::test]
async fn the_probe_knows_a_dahua_from_others() {
    let fake = Fake::start(Config::default()).await;
    let factory = DahuaFactory::with_timing(timing());
    assert!(factory.probe(&fake.host()).await);
    assert_eq!(fake.stats().failed_logins, 0, "no login");

    // Another brand's camera asking for a login: not ours.
    let other = axum::Router::new().fallback(|| async {
        (
            axum::http::StatusCode::UNAUTHORIZED,
            [(
                axum::http::header::WWW_AUTHENTICATE,
                "Digest realm=\"IP Camera(C1234)\", nonce=\"abc\", qop=\"auth\"",
            )],
        )
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, other).await });
    assert!(!factory.probe(&addr.to_string()).await);
    // Nothing there.
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    assert!(!factory.probe(&closed.to_string()).await);
    assert_eq!(factory.discovery_port(), Some(37777));
}
