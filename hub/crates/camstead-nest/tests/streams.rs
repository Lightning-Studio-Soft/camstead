//! The Nest driver's streams kept past Google's lifetime by extending
//! them, and refused clients and subscriptions: a test binary apart from
//! `driver.rs`, which captures logs (hub/AGENTS.md, Traps).

mod common;

use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{DriverError, DriverFactory, MakerCloudError};
use camstead_nest::fake::{FakeNest, Options as FakeOptions};
use common::*;
use serde_json::Value;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_is_extended_while_watched() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let fake = FakeNest::start(FakeOptions {
        // Google's five minutes, shortened: the hub extends at 5 s.
        stream_lifetime: Duration::from_secs(8),
        ..FakeOptions::default()
    })
    .await;
    let f = factory(&fake);
    let url = consent_url(f.connect(&req(&fake, None, None)).await.err().unwrap());
    let back = fake.consent(&url).await.unwrap();
    // The WebRTC doorbell, then the RTSP camera.
    let (door, _) = f.connect(&req(&fake, Some(&back), Some(1))).await.unwrap();
    let (garage, _) = f.connect(&req(&fake, None, Some(0))).await.unwrap();
    for cam in [door, garage] {
        cam.set_cloud_video(true);
        let source = open(cam.as_ref(), StreamId::Sub);
        until("frames", || source.frames_total() >= 15).await;
        let before = source.frames_total();
        tokio::time::sleep(Duration::from_secs(11)).await;
        let st = fake.stats();
        assert!(st.extended >= 1, "extended: {st:?}");
        assert_eq!(st.expired, 0, "nothing ran out: {st:?}");
        assert!(source.frames_total() >= before + 100, "it kept playing past 8 s");
        source.release();
        source.stop();
        cam.close().await;
        until_fake(&fake, "stopped", |s| s.streams_now == 0).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bad_client_or_subscription_is_refused() {
    let fake = FakeNest::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let url = consent_url(f.connect(&req(&fake, None, None)).await.err().unwrap());
    let back = fake.consent(&url).await.unwrap();
    // A wrong secret: Google refuses the client.
    let mut wrong = req(&fake, Some(&back), None);
    wrong.password = "GOCSPX-not-the-secret".into();
    assert_eq!(f.connect(&wrong).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().bad_clients, 1);
    // A subscription that isn't a full name, a client id that isn't one, a
    // project id that isn't one.
    let mut bad = req(&fake, None, None);
    bad.options["oauth"]["subscription"] = Value::from("camstead-nest");
    assert!(matches!(f.connect(&bad).await, Err(DriverError::InvalidSetting(_))));
    let mut bad = req(&fake, None, None);
    bad.options["oauth"]["clientId"] = Value::from("not-a-client");
    assert!(matches!(f.connect(&bad).await, Err(DriverError::InvalidSetting(_))));
    let mut bad = req(&fake, None, None);
    bad.username = "../../x".into();
    assert!(matches!(f.connect(&bad).await, Err(DriverError::InvalidSetting(_))));
    // Google's cloud down: the maker's servers didn't answer, soon.
    fake.set_down(true);
    let started = std::time::Instant::now();
    let e = f.connect(&req(&fake, Some(&back), None)).await.err().unwrap();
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
    assert!(started.elapsed() < Duration::from_secs(15));
}
