//! The Roborock driver against the fake cloud and vacuums (ADR 0094):
//! nothing sent without the opt-in, the emailed code (a wrong one asked
//! again), the account's vacuums as channels, one without a camera
//! refused, a wrong pattern sent once, the camera's preview over WebRTC on
//! the home network (H.264 and sound) shared and stopped after, another
//! viewer left alone, and only the camera's commands ever sent.

use std::time::Duration;

use camstead_cloudkeys::session::Timing as SessionTiming;
use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverError, DriverFactory, KEEP_AS_PASSWORD, MakerCloudError};
use camstead_core::frames::{FrameCodec, MediaUnit};
use camstead_roborock::cloud::Cloud;
use camstead_roborock::fake::{CODE, EMAIL, FakeRoborock, Options as FakeOptions, PATTERN};
use camstead_roborock::rpc::CAMERA_METHODS;
use camstead_roborock::{Login, Options, RoborockFactory};
use futures::StreamExt;
use serde_json::{Value, json};

fn factory(fake: &FakeRoborock) -> RoborockFactory {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    RoborockFactory::new(Options {
        cloud: Cloud::at(&fake.base(), fake.trust()),
        session: SessionTiming {
            linger: Duration::from_millis(300),
            ..SessionTiming::default()
        },
        live: camstead_roborock::live::Timing {
            poll: Duration::from_millis(200),
            ..camstead_roborock::live::Timing::default()
        },
        presence: Duration::from_millis(200),
        ..Options::default()
    })
}

fn req(password: &str, opts: Value) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: EMAIL.into(),
        password: password.into(),
        options: opts,
    }
}

fn only_camera_commands(fake: &FakeRoborock) {
    for (_, m) in fake.stats().methods {
        assert!(CAMERA_METHODS.contains(&m.as_str()) && !m.starts_with("app_"), "the vacuum got {m}");
    }
}

/// Signed in, with the code: the account's vacuums listed.
async fn signed_in(f: &RoborockFactory) {
    let first = f.connect(&req("", json!({ "makerCloud": true }))).await.err();
    assert!(
        matches!(
            first,
            Some(DriverError::MakerCloud {
                error: MakerCloudError::CodeNeeded(_),
                ..
            })
        ),
        "{first:?}"
    );
    let r = f.connect(&req("", json!({ "makerCloud": true, "makerCode": CODE }))).await;
    assert!(matches!(r, Err(DriverError::ChooseChannel(_))), "{:?}", r.err());
}

#[tokio::test]
async fn nothing_is_sent_without_the_opt_in() {
    let fake = FakeRoborock::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let e = f.connect(&req("", json!({}))).await.err();
    assert!(matches!(
        e,
        Some(DriverError::MakerCloud {
            error: MakerCloudError::Off,
            ..
        })
    ));
    let s = fake.stats();
    assert_eq!((s.codes_sent, s.logins, s.home_reads), (0, 0, 0));
    assert!(f.restore("roborock-x", EMAIL, "rr1.x", &json!({ "duid": "d" })).is_err());
}

#[tokio::test]
async fn the_code_signs_in_and_the_vacuums_are_channels() {
    let fake = FakeRoborock::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let e = f.connect(&req("", json!({ "makerCloud": true }))).await.err();
    let Some(DriverError::MakerCloud {
        error: MakerCloudError::CodeNeeded(to),
        ..
    }) = e
    else {
        panic!("{e:?}")
    };
    assert!(!to.contains("owner"), "the email masked: {to}");
    let wrong = f
        .connect(&req("", json!({ "makerCloud": true, "makerCode": "000000" })))
        .await
        .err();
    assert!(matches!(
        wrong,
        Some(DriverError::MakerCloud {
            error: MakerCloudError::CodeWrong,
            ..
        })
    ));
    let Err(DriverError::ChooseChannel(device)) = f.connect(&req("", json!({ "makerCloud": true, "makerCode": CODE }))).await else {
        panic!("no channels");
    };
    let names: Vec<&str> = device.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Downstairs", "Kitchen", "Upstairs"]);
    // The sign-in is kept: the vacuum without a camera is asked, no code.
    let e = f.connect(&req("", json!({ "makerCloud": true, "channel": 1 }))).await.err();
    assert!(matches!(e, Some(DriverError::Unsupported(_))), "{e:?}");
    let s = fake.stats();
    assert_eq!((s.codes_sent, s.logins, s.wrong_codes, s.home_reads), (1, 1, 1, 1));
    assert_eq!(s.hawk_refused, 0);
    only_camera_commands(&fake);
}

#[tokio::test]
async fn a_wrong_pattern_is_sent_once() {
    let fake = FakeRoborock::start(FakeOptions::default()).await;
    let f = factory(&fake);
    signed_in(&f).await;
    for _ in 0..3 {
        let e = f.connect(&req("9876", json!({ "makerCloud": true, "channel": 0 }))).await.err();
        assert_eq!(e, Some(DriverError::AuthFailed));
    }
    let checks = fake.stats().methods.iter().filter(|(_, m)| m == "check_homesec_password").count();
    assert_eq!(checks, 1, "the wrong pattern reached the vacuum once");
    assert!(f.connect(&req("12a", json!({ "makerCloud": true, "channel": 0 }))).await.is_err());
}

#[tokio::test]
async fn the_preview_plays_on_the_home_network_and_stops_after() {
    let fake = FakeRoborock::start(FakeOptions::default()).await;
    let f = factory(&fake);
    signed_in(&f).await;
    let (cam, info) = f.connect(&req(PATTERN, json!({ "makerCloud": true, "channel": 0 }))).await.unwrap();
    assert_eq!(
        (info.name.as_str(), info.model.as_deref()),
        ("Downstairs", Some("Roborock S7 MaxV"))
    );
    assert!(cam.on_demand() && !cam.single_stream(None));
    // What the hub keeps: the opt-in and the vacuum in extra, the login as
    // the password, nothing secret in extra but that.
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let login = Login::decode_kept(&kept).unwrap();
    assert_eq!(login.duid.as_deref(), Some("fakeDuidS7MaxV01"));
    let mut extra = info.extra.clone();
    extra.as_object_mut().unwrap().remove(KEEP_AS_PASSWORD);
    assert_eq!(extra, json!({ "makerCloud": true, "duid": "fakeDuidS7MaxV01" }));
    assert!(!extra.to_string().contains("LocalKey") && !extra.to_string().contains(PATTERN));
    // Nothing started while nobody watches.
    assert!(!fake.previewing("fakeDuidS7MaxV01"));
    // A restored camera, as the hub has it.
    let cam = f.restore(&camstead_roborock::account_host(EMAIL), EMAIL, &kept, &extra).unwrap();
    let source = cam.frame_source().unwrap();
    let mut units = source.open(StreamId::Main, &cam.stream_source(StreamId::Main)).await.unwrap();
    let (mut video, mut sound) = (0, 0);
    while video < 20 || sound < 10 {
        match tokio::time::timeout(Duration::from_secs(10), units.next()).await {
            Ok(Some(Ok(MediaUnit::Video { codec, .. }))) => {
                assert_eq!(codec, FrameCodec::H264);
                video += 1;
            }
            Ok(Some(Ok(MediaUnit::Audio { .. }))) => sound += 1,
            other => panic!("{other:?} after {video} pictures"),
        }
    }
    assert!(fake.previewing("fakeDuidS7MaxV01"));
    // Only candidates on the home network went to the vacuum.
    for c in fake.stats().hub_candidates {
        assert!(c.contains(" 127.0.0.1 ") || c.contains(" 192.168.") || c.contains(" 10."), "{c}");
    }
    drop(units);
    let mut stopped = false;
    for _ in 0..50 {
        if !fake.previewing("fakeDuidS7MaxV01") {
            stopped = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(stopped, "the vacuum's camera stopped once nobody watched");
    let s = fake.stats();
    assert!(s.methods.iter().any(|(_, m)| m == "start_voice_chat"));
    assert!(
        !s.methods.iter().any(|(_, m)| m == "get_turn_server"),
        "Roborock's relay is never asked"
    );
    only_camera_commands(&fake);
}

#[tokio::test]
async fn another_viewer_is_left_alone() {
    let fake = FakeRoborock::start(FakeOptions::default()).await;
    let f = factory(&fake);
    signed_in(&f).await;
    let (cam, _) = f.connect(&req("", json!({ "makerCloud": true, "channel": 2 }))).await.unwrap();
    fake.set_viewer("fakeDuidS8Ultra3", Some("roborock-app"));
    let source = cam.frame_source().unwrap();
    let opened = source.open(StreamId::Main, &cam.stream_source(StreamId::Main)).await;
    match opened {
        Err(_) => {}
        Ok(mut units) => assert!(matches!(
            tokio::time::timeout(Duration::from_secs(5), units.next()).await,
            Ok(Some(Err(_)) | None) | Err(_)
        )),
    }
    assert!(
        !fake.stats().methods.iter().any(|(_, m)| m == "stop_camera_preview"),
        "the app's view was never stopped"
    );
    let mut events = cam.events().await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(600), events.next()).await.is_err(),
        "online while the broker is"
    );
}

#[tokio::test]
async fn a_revoked_sign_in_asks_for_the_code_again() {
    let fake = FakeRoborock::start(FakeOptions::default()).await;
    let f = factory(&fake);
    signed_in(&f).await;
    let (cam, _) = f.connect(&req("", json!({ "makerCloud": true, "channel": 2 }))).await.unwrap();
    let mut events = cam.events().await.unwrap();
    // Roborock revokes the sign-in: its broker drops the hub, then refuses
    // the kept keys, which the hub shows as "Sign in to Roborock again".
    fake.revoke();
    let ended = tokio::time::timeout(Duration::from_secs(5), events.next()).await;
    assert!(matches!(ended, Ok(None)), "the presence ends: {ended:?}");
    assert_eq!(cam.events().await.err(), Some(DriverError::AuthFailed));
    // Signed in again (the hub's password route): the kept sign-in is
    // forgotten, Roborock emails a code, and the code brings it back.
    let again = f.connect(&req("", json!({ "makerCloud": true, "channel": 2 }))).await.err();
    assert!(
        matches!(
            again,
            Some(DriverError::MakerCloud {
                error: MakerCloudError::CodeNeeded(_),
                ..
            })
        ),
        "{again:?}"
    );
    let (cam, info) = f
        .connect(&req("", json!({ "makerCloud": true, "channel": 2, "makerCode": CODE })))
        .await
        .unwrap();
    assert!(info.extra[KEEP_AS_PASSWORD].as_str().is_some_and(|k| k.starts_with("rr1.")));
    let mut events = cam.events().await.unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(600), events.next()).await.is_err());
    assert_eq!(fake.stats().codes_sent, 2);
    only_camera_commands(&fake);
}
