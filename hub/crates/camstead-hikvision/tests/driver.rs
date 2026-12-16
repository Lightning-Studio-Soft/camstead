//! The Hikvision driver against the fake ISAPI device (`tests/fake`):
//! logins and the lock, a camera and an NVR, streams and the codec switch,
//! the alert stream, PTZ presets, two-way audio, the light and privacy.

mod fake;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{Detection, LightRequest, PtzDirection, PtzRequest, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory};
use camstead_hikvision::HikvisionFactory;
use camstead_hikvision::client::HOLD;
use fake::{Fake, Kind, Login, Options};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};

const PASSWORD: &str = "Camstead-QA-2026";

fn req(host: &str, password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: host.into(),
        username: "admin".into(),
        password: password.into(),
        options: json!({ "mainUrl": null, "subUrl": null, "channel": channel }),
    }
}

fn https(f: &Fake) -> String {
    format!("127.0.0.1:{}", f.https.unwrap().port())
}

fn http(f: &Fake) -> String {
    format!("127.0.0.1:{}", f.http.port())
}

async fn camera(f: &Fake) -> (HikvisionFactory, Arc<dyn CameraDriver>, camstead_core::driver::DriverInfo) {
    let factory = HikvisionFactory::new();
    let (driver, info) = factory.connect(&req(&https(f), PASSWORD, None)).await.expect("connects");
    (factory, driver, info)
}

async fn next(events: &mut BoxStream<'static, DriverEvent>) -> BTreeSet<Detection> {
    match tokio::time::timeout(Duration::from_secs(8), events.next()).await {
        Ok(Some(DriverEvent::Detections(d))) => d,
        other => panic!("expected detections, got {other:?}"),
    }
}

/// Collects detection sets until one is empty again.
async fn until_clear(events: &mut BoxStream<'static, DriverEvent>) -> Vec<BTreeSet<Detection>> {
    let mut seen = Vec::new();
    loop {
        let d = next(events).await;
        let done = d.is_empty();
        seen.push(d);
        if done {
            return seen;
        }
    }
}

async fn eventually(what: &str, f: impl Fn() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

#[tokio::test]
async fn a_camera_over_https_is_read_whole_and_its_certificate_pinned() {
    let f = Fake::start(Options::default()).await;
    let (_factory, driver, info) = camera(&f).await;
    assert_eq!(info.name, "Front Door");
    assert_eq!(info.model.as_deref(), Some("Hikvision DS-2CD2387G2-LU"));
    assert_eq!(info.firmware.as_deref(), Some("V5.7.15 build 230512"));
    assert_eq!(info.serial.as_deref(), Some("DS-2CD2387G2-LU20260101AAWRQA0000001"));
    assert_eq!(info.channel, None);
    assert!(!info.factory_login);
    let streams: Vec<(StreamId, &str, u32, u32, u32)> = info
        .streams
        .iter()
        .map(|s| (s.id, s.codec.as_str(), s.width, s.height, s.fps))
        .collect();
    assert_eq!(
        streams,
        vec![(StreamId::Main, "h265", 3840, 2160, 20), (StreamId::Sub, "h264", 640, 360, 15)]
    );
    let caps = &info.capabilities;
    let ptz = caps.ptz.as_ref().expect("PTZ");
    assert!(ptz.pan && ptz.tilt && ptz.zoom && ptz.presets && !ptz.guard);
    assert!(caps.talk && caps.light && caps.privacy && caps.snapshot && !caps.siren);
    assert!(caps.audio, "its G.711 sound plays (ADR 0050)");
    assert_eq!(caps.detections, vec![Detection::Motion, Detection::Person, Detection::Vehicle]);
    assert_eq!(info.extra["transport"], "https");
    assert_eq!(info.extra["pin"], Value::String(f.cert_sha256.clone()));
    assert_eq!(info.extra["httpsPort"], f.https.unwrap().port());
    assert_eq!(info.extra["rtspPort"], 554);
    assert_eq!(driver.host(), "127.0.0.1");
    assert_eq!(
        driver.stream_source(StreamId::Main).url,
        "rtsp://127.0.0.1:554/Streaming/Channels/101"
    );
    // The events the hub maps now notify the "surveillance center".
    let put = f.triggers_put();
    assert_eq!(put.len(), 2, "field detection and line crossing; motion already did");
    assert!(put.iter().all(|t| t.contains("<notificationMethod>center</notificationMethod>")));
    let jpeg = driver.snapshot(StreamId::Sub).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    // Read again (after each event subscription): the same, pin kept.
    let again = driver.refresh_info().await.unwrap().unwrap();
    assert_eq!(
        (again.extra.clone(), again.streams.clone()),
        (info.extra.clone(), info.streams.clone())
    );
    assert_eq!(f.triggers_put().len(), 2, "only when the camera is added");
}

#[tokio::test]
async fn a_restored_camera_refuses_another_certificate() {
    let f = Fake::start(Options::default()).await;
    let (factory, _driver, info) = camera(&f).await;
    let mut extra = info.extra.clone();
    extra["pin"] = json!("00".repeat(32));
    let other = HikvisionFactory::new();
    let restored = other.restore("127.0.0.1", "admin", PASSWORD, &extra).unwrap();
    match restored.snapshot(StreamId::Sub).await {
        Err(DriverError::Offline(m)) => assert!(m.contains("certificate changed"), "{m}"),
        other => panic!("expected a refused certificate, got {other:?}"),
    }
    // With its own pin it works, without asking the camera first.
    let ok = factory.restore("127.0.0.1", "admin", PASSWORD, &info.extra).unwrap();
    assert!(ok.snapshot(StreamId::Main).await.is_ok());
}

#[tokio::test]
async fn plain_http_with_sha256_digest_and_https_with_basic() {
    let f = Fake::start(Options {
        login: Login::DigestSha256,
        https: false,
        ..Options::default()
    })
    .await;
    let factory = HikvisionFactory::new();
    let (_, info) = factory.connect(&req(&http(&f), PASSWORD, None)).await.unwrap();
    assert_eq!(
        (info.extra["transport"].as_str(), info.extra["pin"].clone()),
        (Some("http"), Value::Null)
    );
    let b = Fake::start(Options {
        login: Login::Basic,
        ..Options::default()
    })
    .await;
    let (driver, _) = HikvisionFactory::new().connect(&req(&https(&b), PASSWORD, None)).await.unwrap();
    assert!(driver.snapshot(StreamId::Sub).await.is_ok());
    assert_eq!(b.counts().wrong_logins, 0);
}

/// Moves the driver's clock on by `by` at once: waiting for real would make
/// the end of the hold a race with how slow the machine is.
async fn pass(by: Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

#[tokio::test]
async fn a_wrong_password_is_sent_once_and_held() {
    let f = Fake::start(Options::default()).await;
    let factory = HikvisionFactory::new();
    assert_eq!(
        factory.connect(&req(&https(&f), "wrong-password", None)).await.err(),
        Some(DriverError::AuthFailed)
    );
    let counts = f.counts();
    assert_eq!(
        (counts.wrong_logins, counts.logged_in),
        (1, 0),
        "the first refusal stopped the connection"
    );
    // A camera restored with that password by the same factory: nothing
    // reaches the camera, whatever the hub asks.
    let (_, _, info) = camera(&f).await;
    let driver = factory.restore("127.0.0.1", "admin", "wrong-password", &info.extra).unwrap();
    for _ in 0..3 {
        assert_eq!(driver.snapshot(StreamId::Sub).await.err(), Some(DriverError::AuthFailed));
        assert_eq!(driver.events().await.err(), Some(DriverError::AuthFailed));
        assert!(driver.ptz(&PtzRequest::Stop).await.is_err());
        driver.network_changed();
    }
    assert_eq!(f.counts().wrong_logins, 1, "held: the camera saw one wrong login");
    // Still held a minute before the half hour is up.
    pass(HOLD - Duration::from_secs(60)).await;
    assert_eq!(driver.snapshot(StreamId::Sub).await.err(), Some(DriverError::AuthFailed));
    assert_eq!(f.counts().wrong_logins, 1, "held for the whole half hour");
    // Once the hold is over, one more try (then held again).
    pass(Duration::from_secs(61)).await;
    for _ in 0..3 {
        assert_eq!(driver.snapshot(StreamId::Sub).await.err(), Some(DriverError::AuthFailed));
    }
    assert_eq!(f.counts().wrong_logins, 2);
    // Another password is another login: tried at once.
    let (_, info) = factory.connect(&req(&https(&f), PASSWORD, None)).await.unwrap();
    assert_eq!(info.name, "Front Door");
    // No factory login: an empty password costs nothing.
    let before = f.counts().requests.values().sum::<u32>();
    assert_eq!(
        factory.connect(&req(&https(&f), "", None)).await.err(),
        Some(DriverError::AuthFailed)
    );
    assert_eq!(f.counts().requests.values().sum::<u32>(), before, "not a single request");
}

#[tokio::test]
async fn the_lock_is_read_from_the_reply_and_respected() {
    let f = Fake::start(Options {
        lock_after: 2,
        ..Options::default()
    })
    .await;
    let factory = HikvisionFactory::new();
    assert_eq!(
        factory.connect(&req(&https(&f), "wrong-1", None)).await.err(),
        Some(DriverError::AuthFailed)
    );
    // The second wrong one locks the address: the reply says so.
    let locked = factory.connect(&req(&https(&f), "wrong-2", None)).await.err();
    assert_eq!(locked, Some(DriverError::LockedOut(Some(1800))));
    assert!(locked.unwrap().to_string().contains("about 30 min left"));
    // While locked, no login goes to the address, the right one included:
    // the hub holds it for as long as the camera said.
    let held = factory.connect(&req(&https(&f), PASSWORD, None)).await.err();
    assert!(matches!(held, Some(DriverError::LockedOut(Some(s))) if s > 1790), "{held:?}");
    let c = f.counts();
    assert_eq!((c.wrong_logins, c.while_locked, c.logged_in), (2, 0, 0));
    // Without the hub's memory of it (a new factory: the hub restarted),
    // the device's challenge itself says locked, and nothing is sent.
    let fresh = HikvisionFactory::new();
    assert!(matches!(
        fresh.connect(&req(&https(&f), PASSWORD, None)).await.err(),
        Some(DriverError::LockedOut(Some(_)))
    ));
    assert_eq!(f.counts().logins(), 2, "still only the two wrong ones");
    // Lifted (the camera restarted): the right password works.
    f.unlock();
    assert!(HikvisionFactory::new().connect(&req(&https(&f), PASSWORD, None)).await.is_ok());
}

#[tokio::test]
async fn an_nvr_lists_its_channels_and_shares_one_connection() {
    let f = Fake::start(Options {
        kind: Kind::Nvr,
        ..Options::default()
    })
    .await;
    let factory = HikvisionFactory::new();
    let Err(DriverError::ChooseChannel(device)) = factory.connect(&req(&https(&f), PASSWORD, None)).await else {
        panic!("expected the channel listing")
    };
    assert_eq!(device.name, "NVR");
    assert_eq!(device.model.as_deref(), Some("DS-7608NXI-K2"));
    let listed: Vec<(u8, &str, bool, Option<&str>)> = device
        .channels
        .iter()
        .map(|c| (c.channel, c.name.as_str(), c.online, c.model.as_deref()))
        .collect();
    assert_eq!(
        listed,
        vec![
            (0, "Driveway", true, Some("DS-2CD2387G2-LU")),
            (1, "Garden", false, Some("DS-2CD2143G2-IS"))
        ]
    );
    let (first, info) = factory.connect(&req(&https(&f), PASSWORD, Some(0))).await.unwrap();
    assert_eq!((info.name.as_str(), info.channel, info.serial.clone()), ("Driveway", Some(0), None));
    assert_eq!(info.model.as_deref(), Some("Hikvision DS-2CD2387G2-LU"));
    assert!(info.capabilities.detections.contains(&Detection::Person));
    assert_eq!(info.capabilities.ptz, None);
    assert_eq!(info.extra["streamPath"], "/ISAPI/ContentMgmt/StreamingProxy/channels");
    let (second, info2) = factory.connect(&req(&https(&f), PASSWORD, Some(1))).await.unwrap();
    assert_eq!(info2.channel, Some(1));
    assert_eq!(factory.devices().live(), 1, "one connection for both");
    assert_eq!(
        first.stream_source(StreamId::Main).url,
        "rtsp://127.0.0.1:554/Streaming/Channels/101"
    );
    assert_eq!(
        second.stream_source(StreamId::Sub).url,
        "rtsp://127.0.0.1:554/Streaming/Channels/202"
    );
    assert!(second.snapshot(StreamId::Main).await.is_ok(), "through the NVR");
    assert!(matches!(
        factory.connect(&req(&https(&f), PASSWORD, Some(7))).await.err(),
        Some(DriverError::Unsupported(_))
    ));

    // One alert stream; each channel sees its own alerts.
    let mut one = first.events().await.unwrap();
    let mut two = second.events().await.unwrap();
    assert_eq!(f.counts().alert_streams, 1);
    f.alert(&fake::alert_xml("linedetection", true, 2, Some("vehicle")));
    assert_eq!(next(&mut two).await, BTreeSet::from([Detection::Vehicle]));
    // An old NVR's alert for its second IP camera (channelID 34).
    f.alert(include_str!("fixtures/alert_nvr_legacy.xml"));
    f.alert(&fake::alert_xml("VMD", true, 1, None));
    assert_eq!(
        next(&mut one).await,
        BTreeSet::from([Detection::Motion]),
        "channel 2's alerts never reached it"
    );
    assert_eq!(next(&mut two).await, BTreeSet::from([Detection::Vehicle, Detection::Motion]));
}

#[tokio::test]
async fn a_person_walking_past_becomes_detections_that_end() {
    let f = Fake::start(Options {
        heartbeat: Duration::from_millis(200),
        ..Options::default()
    })
    .await;
    let (_factory, driver, _) = camera(&f).await;
    let mut events = driver.events().await.unwrap();
    f.person(1, 2);
    let seen = until_clear(&mut events).await;
    assert_eq!(seen.first(), Some(&BTreeSet::from([Detection::Motion])));
    assert!(seen.contains(&BTreeSet::from([Detection::Motion, Detection::Person])), "{seen:?}");
    assert_eq!(seen.last(), Some(&BTreeSet::new()));
    // Tampering has no kind in Camstead (as ONVIF and Dahua): nothing comes
    // of it. A region entrance with no target is motion, and an event that
    // only posts `active` ends 5 s later.
    f.alert(include_str!("fixtures/alert_tamperdetection.xml"));
    f.alert(include_str!("fixtures/alert_regionentrance.xml"));
    assert_eq!(next(&mut events).await, BTreeSet::from([Detection::Motion]));
    let started = tokio::time::Instant::now();
    assert_eq!(next(&mut events).await, BTreeSet::new());
    assert!(started.elapsed() >= Duration::from_secs(4), "ended by going quiet");
}

#[tokio::test]
async fn the_alert_stream_reconnects_by_itself() {
    let f = Fake::start(Options::default()).await;
    let (_factory, driver, _) = camera(&f).await;
    let mut events = driver.events().await.unwrap();
    f.drop_alert_streams();
    eventually("a second alert stream", || {
        f.counts().alert_streams == 2 && f.open_alert_streams() == 1
    })
    .await;
    // The same subscription carries on.
    f.alert(&fake::alert_xml("fielddetection", true, 1, Some("human")));
    assert_eq!(next(&mut events).await, BTreeSet::from([Detection::Person]));
    // Old devices answer on `/Event/notification/alertStream`.
    let old = Fake::start(Options {
        old_alert_path: true,
        ..Options::default()
    })
    .await;
    let (_f, driver, _) = camera(&old).await;
    let mut events = driver.events().await.unwrap();
    old.alert(&fake::alert_xml("VMD", true, 1, None));
    assert_eq!(next(&mut events).await, BTreeSet::from([Detection::Motion]));
}

#[tokio::test]
async fn the_owner_switches_the_main_stream_to_h264_and_it_is_read_back() {
    let f = Fake::start(Options::default()).await;
    let (_factory, driver, info) = camera(&f).await;
    assert!(info.capabilities.codec_switch, "the main stream is H.265 and lists H.264");
    let codec = driver.video_codec().await.unwrap();
    assert!(codec.can_switch && codec.sends_h265());
    let main = &codec.encoders[0];
    assert_eq!(
        (main.codec.as_str(), main.width, main.height, main.stream),
        ("h265", 3840, 2160, Some(StreamId::Main))
    );
    assert_eq!(main.codecs, vec!["h264", "h265"]);
    assert_eq!(
        (codec.encoders[1].codec.as_str(), codec.encoders[1].stream),
        ("h264", Some(StreamId::Sub))
    );
    assert!(matches!(
        driver.set_video_codec("h265").await.err(),
        Some(DriverError::InvalidSetting(_))
    ));
    // The encoder takes a moment: the first reads still say H.265.
    f.lag_codec(2);
    let reads = || f.counts().of("GET /ISAPI/Streaming/channels/101");
    let before = reads();
    let after = driver.set_video_codec("h264").await.unwrap();
    assert_eq!(after.encoders[0].codec, "h264");
    assert!(!after.can_switch);
    assert!(
        reads() - before >= 4,
        "read until the camera showed it ({} reads)",
        reads() - before
    );
    let stored = f.stream(101);
    assert!(stored.contains("<videoCodecType>H.264</videoCodecType>") && stored.contains("<SmartCodec><enabled>false</enabled>"));
    assert!(stored.contains("<GovLength>40</GovLength>"), "the rest as it was");
    assert_eq!(
        f.counts().of("PUT /ISAPI/Streaming/channels/102"),
        0,
        "the sub stream was H.264 already"
    );
    // Nothing left to switch.
    assert!(matches!(
        driver.set_video_codec("h264").await.err(),
        Some(DriverError::Unsupported(_))
    ));
    let info = driver.refresh_info().await.unwrap().unwrap();
    assert_eq!(info.streams[0].codec, "h264");
    assert!(!info.capabilities.codec_switch);
}

#[tokio::test]
async fn ptz_moves_and_a_preset_round_trip() {
    let f = Fake::start(Options::default()).await;
    let (_factory, driver, _) = camera(&f).await;
    driver
        .ptz(&PtzRequest::Move {
            direction: PtzDirection::Left,
            speed: Some(64),
        })
        .await
        .unwrap();
    driver.ptz(&PtzRequest::Stop).await.unwrap();
    assert_eq!(f.moves(), vec![(-100, 0), (0, 0)]);
    assert_eq!(driver.ptz_position().await.unwrap(), Some(f.position()));

    assert!(
        driver.ptz_presets().await.unwrap().presets.is_empty(),
        "the dome's own preset 33 isn't listed"
    );
    let gate = driver.save_ptz_preset("Gate").await.unwrap();
    assert_eq!((gate.id, gate.name.as_str()), (1, "Gate"));
    let gate_at = f.presets()[&1].at;
    driver
        .ptz(&PtzRequest::Move {
            direction: PtzDirection::Up,
            speed: None,
        })
        .await
        .unwrap();
    let porch = driver.save_ptz_preset("Porch").await.unwrap();
    assert_eq!(porch.id, 2);
    let porch_at = f.presets()[&2].at;
    assert_ne!(gate_at, porch_at);
    driver.ptz(&PtzRequest::Preset { preset: 1 }).await.unwrap();
    assert_eq!(f.position(), gate_at);
    // A rename saves where the camera is: it goes to the preset first.
    let renamed = driver.rename_ptz_preset(2, "Back porch").await.unwrap();
    assert_eq!(renamed.name, "Back porch");
    assert_eq!(f.presets()[&2].at, porch_at, "the position stayed");
    driver.delete_ptz_preset(1).await.unwrap();
    let left: Vec<u32> = driver.ptz_presets().await.unwrap().presets.iter().map(|p| p.id).collect();
    assert_eq!(left, vec![2]);
    let p = driver.ptz_presets().await.unwrap();
    assert_eq!((p.max_presets, p.max_name_length), (272, 32));
    // Its own function presets are never gone to (94 restarts a dome).
    let before = f.counts().of("PUT /ISAPI/PTZCtrl/channels/1/presets/94/goto");
    assert!(matches!(
        driver.ptz(&PtzRequest::Preset { preset: 94 }).await.err(),
        Some(DriverError::InvalidSetting(_))
    ));
    assert_eq!(f.counts().of("PUT /ISAPI/PTZCtrl/channels/1/presets/94/goto"), before);
    assert!(matches!(
        driver.ptz(&PtzRequest::Guard).await.err(),
        Some(DriverError::Unsupported(_))
    ));
}

#[tokio::test]
async fn talk_sends_g711_to_the_speaker() {
    let f = Fake::start(Options::default()).await;
    let (_factory, driver, _) = camera(&f).await;
    let mut sink = driver.open_talk().await.unwrap();
    assert_eq!(sink.sample_rate(), 8000);
    assert!(f.talk_open());
    let pcm: Vec<i16> = (0..160).map(|i| ((i * 200) - 16000) as i16).collect();
    sink.send_pcm(&pcm).await.unwrap();
    sink.send_pcm(&[0; 160]).await.unwrap();
    sink.close().await;
    let expected: Vec<u8> = pcm.iter().chain(&[0; 160]).map(|s| camstead_hikvision::talk::mulaw(*s)).collect();
    eventually("the audio at the speaker", || f.talk_bytes().len() == 320).await;
    assert_eq!(f.talk_bytes(), expected);
    assert!(!f.talk_open(), "closed");
    // A session left open elsewhere is closed first.
    let mut again = driver.open_talk().await.unwrap();
    let mut third = driver.open_talk().await.expect("the open session is closed first");
    again.close().await;
    third.close().await;
}

#[tokio::test]
async fn the_white_light_and_privacy_mode() {
    let f = Fake::start(Options::default()).await;
    let (_factory, driver, _) = camera(&f).await;
    let off = driver.light().await.unwrap();
    assert_eq!((off.on, off.brightness), (false, Some(50)));
    let on = driver
        .set_light(&LightRequest {
            on: true,
            brightness: Some(80),
        })
        .await
        .unwrap();
    assert_eq!((on.on, on.brightness), (true, Some(80)));
    assert!(f.light().contains("<supplementLightMode>colorVuWhiteLight<"));
    let off = driver
        .set_light(&LightRequest {
            on: false,
            brightness: None,
        })
        .await
        .unwrap();
    assert!(!off.on);
    assert!(
        f.light().contains("<supplementLightMode>eventIntelligence<"),
        "back to the mode it had"
    );

    assert!(!driver.privacy().await.unwrap());
    assert!(driver.set_privacy(true).await.unwrap());
    assert!(f.mask().contains("<positionX>704</positionX><positionY>576</positionY>"));
    assert!(driver.privacy().await.unwrap());
    assert!(!driver.set_privacy(false).await.unwrap());
    assert!(f.mask().contains("<positionX>40</positionX>"), "the owner's own mask stays");
    assert!(matches!(driver.siren(true, Some(1)).await.err(), Some(DriverError::Unsupported(_))));
}

#[tokio::test]
async fn probe_recognises_hikvision_without_a_login() {
    let f = Fake::start(Options::default()).await;
    let factory = HikvisionFactory::new();
    assert!(factory.probe(&http(&f)).await);
    assert!(factory.probe(&https(&f)).await);
    assert_eq!(f.counts().logins(), 0, "nothing logged in");
    // Another brand's web server (Dahua's realm) isn't.
    let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = other.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut s, _)) = other.accept().await {
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf).await;
            let _ = s
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nServer: Webs\r\nWWW-Authenticate: Digest realm=\"Login to 4J0E\", nonce=\"n\"\r\nContent-Length: 0\r\n\r\n")
                .await;
        }
    });
    assert!(!factory.probe(&format!("127.0.0.1:{port}")).await);
    // Nothing listening.
    assert!(!factory.probe("127.0.0.1:9").await);
}

#[tokio::test]
async fn a_new_password_is_checked_with_a_connection_of_its_own() {
    let f = Fake::start(Options::default()).await;
    let (factory, driver, _) = camera(&f).await;
    f.set_password("Another-Password-1");
    // The running camera's client is refused once and stops.
    assert_eq!(driver.snapshot(StreamId::Sub).await.err(), Some(DriverError::AuthFailed));
    let info = factory.check_login(&req(&https(&f), "Another-Password-1", None)).await.unwrap();
    assert_eq!(info.serial.as_deref(), Some("DS-2CD2387G2-LU20260101AAWRQA0000001"));
    assert_eq!(
        driver.snapshot(StreamId::Sub).await.err(),
        Some(DriverError::AuthFailed),
        "the old login stays held"
    );
    assert_eq!(f.counts().wrong_logins, 1, "the old password went to the camera once");
}
