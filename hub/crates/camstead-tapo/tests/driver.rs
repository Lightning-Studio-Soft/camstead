//! The Tapo driver against a fake camera and a fake H200 hub (`tests/fake`):
//! the logins, the stream through the media engine's frame source, a hub's
//! cameras, controls, talk, the picture, a doorbell's press, the Camera
//! Account's ONVIF, and a refused password costing one try.

mod fake;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use camstead_core::api::{Detection, LightRequest, PtzDirection, PtzRequest, StreamId};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, with_cloud_password};
use camstead_core::frames::{FrameCodec, FrameError, MediaUnit, SoundCodec};
use camstead_tapo::{Ports, TapoFactory, Timing};
use fake::{Config, Fake, Login, PASSWORD};
use futures::StreamExt;
use serde_json::json;

fn free_udp_port() -> u16 {
    camstead_udp::bind_std("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn factory(fake: &Fake) -> TapoFactory {
    factory_with(fake, 2020)
}

fn factory_with(fake: &Fake, onvif: u16) -> TapoFactory {
    let ports = Ports {
        stream: fake.stream.port(),
        onvif,
        doorbell: free_udp_port(),
        ..Ports::default()
    };
    let timing = Timing {
        watch: Duration::from_millis(200),
        ring: Duration::from_millis(400),
        ..Timing::default()
    };
    fake.shared.cfg.lock().unwrap().doorbell_port = ports.doorbell;
    TapoFactory::with(ports, timing)
}

fn request(fake: &Fake, cloud: &str) -> ConnectRequest {
    ConnectRequest {
        host: fake.host(),
        username: "admin".into(),
        password: String::new(),
        options: json!({ "cloudPassword": cloud }),
    }
}

/// The first video and sound units of a stream.
async fn first_units(f: &TapoFactory, cam: &Arc<dyn CameraDriver>, stream: StreamId) -> (Vec<MediaUnit>, Vec<MediaUnit>) {
    let source = f.frame_sources().pop().unwrap();
    let src = cam.stream_source(stream);
    assert!(src.url.starts_with("tapo://"), "{}", src.url);
    let mut units = source.open(stream, &src).await.unwrap();
    let (mut video, mut audio) = (Vec::new(), Vec::new());
    while video.len() < 12 || audio.len() < 4 {
        match tokio::time::timeout(Duration::from_secs(5), units.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
        {
            u @ MediaUnit::Video { .. } => video.push(u),
            u @ MediaUnit::Audio { .. } => audio.push(u),
        }
    }
    (video, audio)
}

#[tokio::test]
async fn a_wired_camera_streams_through_tapos_own_protocol() {
    let fake = Fake::start(Config::camera()).await;
    let f = factory(&fake);
    let (cam, info) = f.connect(&request(&fake, PASSWORD)).await.unwrap();
    assert_eq!((info.name.as_str(), info.model.as_deref()), ("Porch", Some("C520WS")));
    let caps = &info.capabilities;
    assert!(caps.ptz.as_ref().is_some_and(|p| p.presets && p.pan && p.calibrate));
    assert!(caps.light && caps.siren && caps.talk && caps.privacy && caps.snapshot && caps.audio && !caps.battery);
    assert_eq!(
        info.streams.iter().map(|s| (s.id, s.codec.as_str())).collect::<Vec<_>>(),
        [(StreamId::Main, "h264"), (StreamId::Sub, "h264")]
    );
    assert_eq!(info.channel, None);
    // What a restart needs, and never the password.
    let extra = info.extra.to_string();
    assert!(!extra.contains(PASSWORD) && !extra.contains("cloudPassword"), "{extra}");
    assert_eq!(info.extra["login"], "secure");
    assert_eq!(info.extra["streamHash"], "sha256");
    assert_eq!(info.extra["pin"].as_str(), Some(fake.fingerprint.as_str()));
    {
        let st = fake.state();
        // discover, the secure login's two steps; the proof and one look at the stream.
        assert_eq!((st.login_requests, st.password_tries), (3, 2));
    }
    let src = cam.stream_source(StreamId::Sub);
    assert!(src.url.contains("resolution=VGA") && src.url.contains("hash=sha256"), "{}", src.url);
    assert_eq!(src.password, PASSWORD, "the engine logs in with the cloud password");
    let (video, audio) = first_units(&f, &cam, StreamId::Main).await;
    match &video[0] {
        MediaUnit::Video { codec, data, .. } => {
            assert_eq!(*codec, FrameCodec::H264);
            assert!(
                data.windows(5).any(|w| w == [0, 0, 0, 1, 0x67] || w[1..] == [0, 0, 1, 0x67]),
                "parameter sets in band"
            );
        }
        u => panic!("{u:?}"),
    }
    let stamps: Vec<u64> = video
        .iter()
        .map(|u| match u {
            MediaUnit::Video { ts90k, .. } => *ts90k,
            _ => 0,
        })
        .collect();
    assert!(
        stamps.windows(2).all(|w| w[1] > w[0]),
        "the clock goes forward across the wrap: {stamps:?}"
    );
    match &audio[0] {
        MediaUnit::Audio { format, .. } => assert_eq!((format.codec, format.rate), (SoundCodec::Pcma, 8000)),
        u => panic!("{u:?}"),
    }
    cam.close().await;
}

#[tokio::test]
async fn presets_privacy_light_and_the_alarm() {
    let fake = Fake::start(Config::camera()).await;
    let f = factory(&fake);
    let (cam, _) = f.connect(&request(&fake, PASSWORD)).await.unwrap();
    let presets = cam.ptz_presets().await.unwrap();
    assert_eq!(
        presets.presets.iter().map(|p| (p.id, p.name.as_str())).collect::<Vec<_>>(),
        [(1, "Door")]
    );
    let gate = cam.save_ptz_preset("Gate").await.unwrap();
    assert_eq!((gate.id, gate.name.as_str()), (2, "Gate"));
    cam.ptz(&PtzRequest::Preset { preset: 1 }).await.unwrap();
    cam.delete_ptz_preset(2).await.unwrap();
    assert_eq!(cam.ptz_presets().await.unwrap().presets.len(), 1);
    assert!(cam.rename_ptz_preset(1, "x").await.is_err(), "Tapo can't rename");
    cam.ptz(&PtzRequest::Move {
        direction: PtzDirection::Left,
        speed: None,
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    cam.ptz(&PtzRequest::Stop).await.unwrap();
    let moves = fake.state().moves.len();
    assert!(moves >= 2, "a held move takes steps: {moves}");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(fake.state().moves.len(), moves, "and stops");
    assert!(fake.state().moves.iter().all(|(_, x, y)| (*x, *y) == (-10, 0)));
    cam.ptz_calibrate().await.unwrap();
    assert!(cam.set_privacy(true).await.unwrap());
    assert!(cam.privacy().await.unwrap());
    assert!(
        cam.ptz(&PtzRequest::Move {
            direction: PtzDirection::Up,
            speed: Some(8)
        })
        .await
        .is_err(),
        "no turning in privacy mode"
    );
    assert!(!cam.set_privacy(false).await.unwrap());
    assert!(
        cam.set_light(&LightRequest {
            on: true,
            brightness: None
        })
        .await
        .unwrap()
        .on
    );
    assert!(cam.light().await.unwrap().on);
    // The fake's alarm is a flag: nothing sounds.
    cam.siren(true, None).await.unwrap();
    assert_eq!(fake.state().siren.get("").copied(), Some(true));
    cam.siren(false, None).await.unwrap();
    assert_eq!(fake.state().siren.get("").copied(), Some(false));
    cam.close().await;
}

#[tokio::test]
async fn a_picture_and_talk_go_through_the_stream() {
    let fake = Fake::start(Config::camera()).await;
    let f = factory(&fake);
    let (cam, _) = f.connect(&request(&fake, PASSWORD)).await.unwrap();
    let jpeg = cam.snapshot(StreamId::Main).await.unwrap();
    assert_eq!(&jpeg[..], &fake::fake_jpeg()[..]);
    let mut talk = cam.open_talk().await.unwrap();
    assert_eq!(talk.sample_rate(), 8000);
    talk.send_pcm(&vec![1000i16; 1600]).await.unwrap();
    talk.close().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    {
        let st = fake.state();
        assert_eq!((st.talks, st.talk_bytes), (1, 1600));
    }
    cam.close().await;
}

#[tokio::test]
async fn a_refused_password_is_one_try_then_held() {
    let fake = Fake::start(Config::camera()).await;
    let f = factory(&fake);
    let err = f.connect(&request(&fake, "not-the-password")).await.err().unwrap();
    assert_eq!(err, DriverError::AuthFailed);
    {
        let st = fake.state();
        // discover and the first step; the camera's proof showed the
        // password was wrong, so nothing made from it was sent.
        assert_eq!((st.login_requests, st.password_tries), (2, 0));
    }
    let sent = f.logins_sent();
    let again = f.connect(&request(&fake, "not-the-password")).await.err().unwrap();
    assert_eq!(again, DriverError::AuthFailed);
    assert_eq!(f.logins_sent(), sent, "held: no request");
    assert_eq!(fake.state().login_requests, 2);
    // The stream with that password is held too.
    let source = f.frame_sources().pop().unwrap();
    let src = camstead_core::driver::StreamSource {
        url: format!("tapo://127.0.0.1:{}/stream?channel=0&resolution=HD", fake.stream.port()),
        username: "admin".into(),
        password: "not-the-password".into(),
    };
    let held = source.open(StreamId::Main, &src).await.err().unwrap();
    assert!(matches!(held, FrameError::Refused(_)), "{held:?}");
    assert_eq!(fake.state().stream_logins, 0);
    // The right one is a new login.
    assert!(f.connect(&request(&fake, PASSWORD)).await.is_ok());
}

#[tokio::test]
async fn a_refused_stream_login_is_held_too() {
    let fake = Fake::start(Config::camera()).await;
    let f = factory(&fake);
    let source = f.frame_sources().pop().unwrap();
    let src = camstead_core::driver::StreamSource {
        url: format!("tapo://127.0.0.1:{}/stream?channel=0&resolution=HD&hash=sha256", fake.stream.port()),
        username: "admin".into(),
        password: "wrong".into(),
    };
    assert!(matches!(
        source.open(StreamId::Main, &src).await.err().unwrap(),
        FrameError::Refused(_)
    ));
    assert!(matches!(
        source.open(StreamId::Main, &src).await.err().unwrap(),
        FrameError::Refused(_)
    ));
    assert_eq!(fake.state().stream_logins, 1, "one try, then held");
}

#[tokio::test]
async fn a_blocked_camera_locks_out_every_login() {
    let mut cfg = Config::camera();
    cfg.login = Login::Plain;
    cfg.max_failures = 1;
    let fake = Fake::start(cfg).await;
    let f = factory(&fake);
    let err = f.connect(&request(&fake, "wrong")).await.err().unwrap();
    assert!(matches!(err, DriverError::LockedOut(Some(s)) if s > 1700), "{err:?}");
    let requests = fake.state().login_requests;
    let right = f.connect(&request(&fake, PASSWORD)).await.err().unwrap();
    assert!(matches!(right, DriverError::LockedOut(_)), "{right:?}");
    assert_eq!(fake.state().login_requests, requests, "nothing sent while blocked");
}

#[tokio::test]
async fn the_plain_and_tpap_logins() {
    for (login, name) in [(Login::Plain, "plain"), (Login::Tpap, "tpap")] {
        let mut cfg = Config::camera();
        cfg.login = login;
        let fake = Fake::start(cfg).await;
        let f = factory(&fake);
        let (cam, info) = f.connect(&request(&fake, PASSWORD)).await.unwrap();
        assert_eq!(info.extra["login"], name);
        assert!(cam.privacy().await.is_ok());
        cam.close().await;
        // A restart knows the login: nothing to discover.
        let before = fake.state().login_requests;
        let restored = f
            .restore(&fake.host(), "admin", "", &with_cloud_password(&info.extra, Some(PASSWORD)))
            .unwrap();
        assert!(!restored.privacy().await.unwrap());
        let sent = fake.state().login_requests - before;
        assert_eq!(
            sent,
            if login == Login::Tpap { 2 } else { 1 },
            "{name}: register and share, or the login"
        );
        if login == Login::Tpap {
            assert_eq!(info.extra["passcode"], 0);
        }
    }
}

#[tokio::test]
async fn firmware_that_asks_for_sha256_and_takes_md5() {
    let mut cfg = Config::camera();
    cfg.md5_only = true;
    let fake = Fake::start(cfg).await;
    let f = factory(&fake);
    let (cam, info) = f.connect(&request(&fake, PASSWORD)).await.unwrap();
    assert_eq!(info.extra["streamHash"], "md5");
    assert_eq!(fake.state().stream_logins, 2, "SHA-256, then MD5 once");
    let _ = first_units(&f, &cam, StreamId::Main).await;
    assert_eq!(fake.state().stream_logins, 3, "the kept hash: one login");
}

#[tokio::test]
async fn h265_comes_as_h265() {
    let mut cfg = Config::camera();
    cfg.device.h265 = true;
    let fake = Fake::start(cfg).await;
    let f = factory(&fake);
    let (cam, info) = f.connect(&request(&fake, PASSWORD)).await.unwrap();
    assert_eq!(info.streams[0].codec, "h265");
    let (video, _) = first_units(&f, &cam, StreamId::Main).await;
    assert!(matches!(
        &video[0],
        MediaUnit::Video {
            codec: FrameCodec::H265,
            ..
        }
    ));
}

#[tokio::test]
async fn a_hub_lists_its_cameras_and_a_battery_camera_sleeps() {
    let fake = Fake::start(Config::hub()).await;
    let f = factory(&fake);
    let listing = match f.connect(&request(&fake, PASSWORD)).await {
        Err(DriverError::ChooseChannel(d)) => d,
        other => panic!("{:?}", other.map(|(_, i)| i)),
    };
    assert_eq!(listing.model.as_deref(), Some("H200"));
    assert_eq!(
        listing
            .channels
            .iter()
            .map(|c| (c.channel, c.name.as_str(), c.model.as_deref()))
            .collect::<Vec<_>>(),
        [(0, "Garden 1", Some("C420")), (1, "Front door", Some("D230"))]
    );
    let mut req = request(&fake, PASSWORD);
    req.options["channel"] = json!(0);
    let (cam, info) = f.connect(&req).await.unwrap();
    assert!(info.capabilities.battery && info.capabilities.siren && info.capabilities.ptz.is_none());
    assert_eq!(info.channel, Some(0));
    assert_eq!(info.extra["child"], "FAKE-TAPO-CHILD-0001");
    assert_eq!(info.serial.as_deref(), Some("FAKE-TAPO-CHILD-0001"));
    let woke = fake.state().wakes.get("FAKE-TAPO-CHILD-0001").copied().unwrap_or(0);
    assert!(woke > 0, "adding it woke it");
    // The stream through the hub, for that camera.
    let (video, audio) = first_units(&f, &cam, StreamId::Main).await;
    assert!(!video.is_empty() && !audio.is_empty());
    let woke = fake.state().wakes["FAKE-TAPO-CHILD-0001"];
    // Its events: the hub is asked it's there, the camera never.
    let mut events = cam.events().await.unwrap();
    let quiet = tokio::time::timeout(Duration::from_millis(900), events.next()).await;
    assert!(quiet.is_err(), "nothing to say");
    assert_eq!(fake.state().wakes["FAKE-TAPO-CHILD-0001"], woke, "the watch didn't wake it");
    let lists = fake
        .state()
        .calls
        .iter()
        .filter(|(c, m)| c.is_empty() && m == "getChildDeviceList")
        .count();
    assert!(lists >= 3, "the hub was asked: {lists}");
    // Two cameras on one hub share its session.
    req.options["channel"] = json!(1);
    let (bell, _) = f.connect(&req).await.unwrap();
    assert_eq!(f.live_devices(), 1);
    bell.close().await;
    cam.close().await;
}

#[tokio::test]
async fn a_doorbell_press_is_a_visitor() {
    let fake = Fake::start(Config::hub()).await;
    let f = factory(&fake);
    let mut req = request(&fake, PASSWORD);
    req.options["channel"] = json!(1);
    let (bell, info) = f.connect(&req).await.unwrap();
    assert!(info.capabilities.detections.contains(&Detection::Visitor));
    let mut events = bell.events().await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    fake.ring();
    let got = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap().unwrap();
    assert_eq!(got, DriverEvent::Detections(BTreeSet::from([Detection::Visitor])));
    let after = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap().unwrap();
    assert_eq!(after, DriverEvent::Detections(BTreeSet::new()), "the press ends by itself");
}

#[tokio::test]
async fn the_camera_account_brings_rtsp_and_onvif() {
    let (onvif, at) = fake::onvif::start(fake::onvif::Kind {
        rtsp: Some("rtsp://127.0.0.1:8554".into()),
        ..Default::default()
    })
    .await;
    let onvif_port: u16 = at.rsplit(':').next().unwrap().parse().unwrap();
    let fake = Fake::start(Config::camera()).await;
    let f = factory_with(&fake, onvif_port);
    let mut req = request(&fake, PASSWORD);
    req.username = fake::onvif::USER.into();
    req.password = fake::onvif::PASSWORD.into();
    let (cam, info) = f.connect(&req).await.unwrap();
    assert!(info.extra["onvif"].is_object());
    assert!(
        info.capabilities.ptz.is_some() && info.capabilities.light,
        "the local API's controls stay"
    );
    let src = cam.stream_source(StreamId::Main);
    assert!(src.url.starts_with("rtsp://127.0.0.1:8554"), "{}", src.url);
    assert_eq!(src.username, fake::onvif::USER);
    assert_eq!(fake.state().stream_logins, 0, "no look at Tapo's stream: RTSP plays");
    let mut events = cam.events().await.unwrap();
    onvif.push(fake::onvif::tapo_message("IsPeople", "true"));
    let got = tokio::time::timeout(Duration::from_secs(5), events.next()).await.unwrap().unwrap();
    assert_eq!(got, DriverEvent::Detections(BTreeSet::from([Detection::Person])));
    // Restored with the account, the same.
    let restored = f
        .restore(
            &fake.host(),
            fake::onvif::USER,
            fake::onvif::PASSWORD,
            &with_cloud_password(&info.extra, Some(PASSWORD)),
        )
        .unwrap();
    assert!(restored.stream_source(StreamId::Main).url.starts_with("rtsp://"));
    // A wrong Camera Account is said so.
    let mut wrong = request(&fake, PASSWORD);
    wrong.username = fake::onvif::USER.into();
    wrong.password = "nope".into();
    assert_eq!(f.connect(&wrong).await.err(), Some(DriverError::AuthFailed));
}

#[tokio::test]
async fn without_the_cloud_password_nothing_is_tried() {
    let fake = Fake::start(Config::camera()).await;
    let f = factory(&fake);
    let mut req = request(&fake, "");
    req.options = json!({});
    assert!(matches!(f.connect(&req).await, Err(DriverError::InvalidSetting(_))));
    assert_eq!(fake.state().login_requests, 0);
    assert!(f.probe(&fake.host()).await, "the stream port answers");
}
