//! The RTSP driver on `rtsps://` links (ADR 0055), against the fake RTSPS
//! camera: added with the certificate it learnt, a given pin checked
//! before any login, DESCRIBE's answers told apart over TLS, and talk over
//! the back-channel through TLS to the pinned certificate only.

use std::time::Duration;

use camstead_core::driver::{ConnectRequest, DriverError, DriverFactory};
use camstead_rtsp::{DescribeError, RtspFactory, TLS_PIN, describe};
use camstead_rtsps::fake::{FakeCamera, Options};
use serde_json::json;

#[tokio::test]
async fn talk_goes_over_tls_to_the_pinned_certificate_only() {
    let o = Options {
        backchannel: true,
        audio: false,
        ..Options::default()
    };
    let cam = FakeCamera::start(o.clone()).await;
    let (driver, info) = RtspFactory.connect(&request(&cam, &o, &o.password, None)).await.unwrap();
    assert!(info.capabilities.talk, "the back-channel was found over TLS");
    let mut talk = driver.open_talk().await.expect("talk over TLS");
    assert_eq!(talk.sample_rate(), 8000);
    for _ in 0..10 {
        talk.send_pcm(&[1000i16; 160]).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    talk.close().await;
    assert!(cam.seen().talk_packets >= 10, "{:?}", cam.seen());

    // A restored camera talks once the hub tells it the certificate; never
    // before, and never to another one.
    let restored = RtspFactory
        .restore(
            "",
            &o.username,
            &o.password,
            &json!({ "mainUrl": cam.url("/stream1"), "subUrl": cam.url("/stream0") }),
        )
        .unwrap();
    assert!(restored.open_talk().await.is_err(), "no certificate trusted yet");
    let before = cam.seen().requests.len();
    restored.tls_pinned(Some(&"ab".repeat(32)));
    match restored.open_talk().await {
        Err(DriverError::Offline(m)) => assert!(m.contains("certificate changed"), "{m}"),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("talked to another certificate"),
    }
    assert_eq!(cam.seen().requests.len(), before, "nothing sent to it");
    restored.tls_pinned(Some(&cam.fingerprint()));
    let mut talk = restored.open_talk().await.expect("talk with the pin");
    talk.close().await;
}

fn request(cam: &FakeCamera, o: &Options, password: &str, pin: Option<&str>) -> ConnectRequest {
    let mut options = json!({ "mainUrl": cam.url("/stream1"), "subUrl": cam.url("/stream0") });
    if let Some(p) = pin {
        options[TLS_PIN] = json!(p);
    }
    ConnectRequest {
        host: String::new(),
        username: o.username.clone(),
        password: password.into(),
        options,
    }
}

#[tokio::test]
async fn an_rtsps_camera_is_added_with_its_certificate() {
    let o = Options::default();
    let cam = FakeCamera::start(o.clone()).await;
    let (_, info) = RtspFactory.connect(&request(&cam, &o, &o.password, None)).await.unwrap();
    assert_eq!(info.extra[TLS_PIN], cam.fingerprint(), "trusted when it's added");
    assert_eq!(info.extra["mainUrl"], cam.url("/stream1"));
    let codecs: Vec<_> = info.streams.iter().map(|s| (s.id, s.codec.as_str(), s.width, s.height)).collect();
    assert_eq!(
        codecs,
        [
            (camstead_core::api::StreamId::Main, "h265", 640, 360),
            (camstead_core::api::StreamId::Sub, "h264", 640, 360)
        ],
        "sizes from the SDP's parameter sets"
    );
    assert_eq!(info.name, "Camera 127.0.0.1");
    // With the pin it has: the same.
    let (_, again) = RtspFactory
        .connect(&request(&cam, &o, &o.password, Some(&cam.fingerprint())))
        .await
        .unwrap();
    assert_eq!(again.extra[TLS_PIN], cam.fingerprint());
}

#[tokio::test]
async fn a_pinned_certificate_is_checked_before_any_login() {
    let o = Options::default();
    let cam = FakeCamera::start(o.clone()).await;
    let old = cam.fingerprint();
    cam.change_certificate();
    match RtspFactory.connect(&request(&cam, &o, &o.password, Some(&old))).await {
        Err(DriverError::Offline(m)) => assert!(m.contains("certificate changed"), "{m}"),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("added with another certificate"),
    }
    assert_eq!(cam.seen().describes, 0, "no login went to it");
}

#[tokio::test]
async fn describe_tells_its_answers_apart_over_tls() {
    let o = Options::default();
    let cam = FakeCamera::start(o.clone()).await;
    assert_eq!(
        describe(&cam.url("/stream0"), &o.username, "wrong").await,
        Err(DescribeError::AuthFailed)
    );
    assert_eq!(cam.seen().refused, 1);
    assert_eq!(
        describe(&cam.url("/nothing"), &o.username, &o.password).await,
        Err(DescribeError::NotFound(404))
    );
    let d = describe(&cam.url("/stream1"), &o.username, &o.password).await.unwrap();
    assert_eq!(d.video.as_deref(), Some("h265"));
    // TLS spoken to a plain RTSP server.
    let plain = FakeCamera::start(Options { plain: true, ..o.clone() }).await;
    let tls_to_plain = cam.url("/stream0").replace(&cam.port().to_string(), &plain.port().to_string());
    assert!(
        matches!(describe(&tls_to_plain, &o.username, &o.password).await, Err(DescribeError::Tls(_))),
        "a TLS failure, not a login"
    );
    assert!(plain.seen().requests.is_empty());
    // Nothing listening.
    assert!(matches!(
        describe("rtsps://127.0.0.1:9/x", "u", "p").await,
        Err(DescribeError::Unreachable(_))
    ));
}
