//! Ring's cloud down, gone, and a wrong password, against the fake Ring
//! cloud. Its own test binary: `driver.rs` captures logs (hub/AGENTS.md,
//! Traps).

use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverError, DriverFactory, MakerCloudError};
use camstead_ring::RingFactory;
use camstead_ring::driver::Options;
use camstead_ring::fake::{FakeRing, Options as FakeOptions};
use serde_json::json;

fn factory(fake: &FakeRing) -> RingFactory {
    RingFactory::new(Options::at(&fake.url()))
}

fn req(fake: &FakeRing, code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake.options().email.clone(),
        password: fake.options().password.clone(),
        options: json!({ "makerCode": code, "channel": channel }),
    }
}

fn unreachable(e: &DriverError) -> bool {
    matches!(
        e,
        DriverError::MakerCloud {
            error: MakerCloudError::Unreachable(_),
            ..
        }
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ring_s_cloud_down_is_a_short_offline_state() {
    let fake = FakeRing::start(FakeOptions::default()).await;
    let f = factory(&fake);
    f.connect(&req(&fake, None, None)).await.err().unwrap();
    let (cam, _) = f.connect(&req(&fake, Some("123456"), Some(0))).await.unwrap();
    fake.set_down(true);
    let started = std::time::Instant::now();
    let e = cam.events().await.err().unwrap();
    assert!(unreachable(&e), "{e:?}");
    assert!(started.elapsed() < Duration::from_secs(15));
    // Gone altogether: the same, quickly.
    drop(fake);
    let started = std::time::Instant::now();
    let e = cam.snapshot(StreamId::Sub).await.err().unwrap();
    assert!(unreachable(&e), "{e:?}");
    assert!(started.elapsed() < Duration::from_secs(15));
    cam.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_password_is_a_refused_login_not_a_code() {
    let fake = FakeRing::start(FakeOptions::default()).await;
    let f = factory(&fake);
    let mut bad = req(&fake, None, None);
    bad.password = "wrong".into();
    assert_eq!(f.connect(&bad).await.err().unwrap(), DriverError::AuthFailed);
    assert_eq!(fake.stats().codes_sent, 0);
}
