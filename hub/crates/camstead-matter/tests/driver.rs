//! The driver against the virtual camera: added with its code, restored
//! from its kept login, motion and the doorbell as detections, removed.

use std::collections::BTreeSet;
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::driver::{ConnectRequest, DriverError, DriverEvent, DriverFactory, KEEP_AS_PASSWORD};
use camstead_matter::fake::{FakeCamera, Options as FakeOptions};
use camstead_matter::{MatterFactory, Options};
use futures::StreamExt;
use serde_json::json;

fn factory(port: u16) -> MatterFactory {
    MatterFactory::new(Options {
        port,
        poll_every: Duration::from_millis(200),
        ..Options::default()
    })
}

fn request(host: &str, code: &str) -> ConnectRequest {
    ConnectRequest {
        host: host.into(),
        username: String::new(),
        password: String::new(),
        options: json!({ "matterCode": code }),
    }
}

async fn detections(events: &mut futures::stream::BoxStream<'static, DriverEvent>, want: &BTreeSet<Detection>) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(4), events.next()).await {
            Ok(Some(DriverEvent::Detections(d))) if &d == want => return true,
            Ok(Some(_)) => {}
            _ => return false,
        }
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_matter_camera_is_added_watched_restored_and_removed() {
    let cam = FakeCamera::start(FakeOptions {
        bind: [127, 0, 0, 1].into(),
        ..FakeOptions::default()
    })
    .unwrap();
    let f = factory(cam.addr().port());
    let (driver, info) = f.connect(&request("127.0.0.1", &cam.manual_code())).await.unwrap();
    assert_eq!(info.name, "Virtual Camera");
    assert_eq!(info.model.as_deref(), Some("Camstead QA Virtual Camera"));
    assert_eq!(info.serial.as_deref(), Some("FAKE-MATTER-0001"));
    assert_eq!(info.capabilities.detections, vec![Detection::Motion, Detection::Visitor]);
    assert!(info.capabilities.snapshot, "the fake has the Snapshot feature");
    let picture = driver.snapshot(camstead_core::api::StreamId::Sub).await.unwrap();
    assert_eq!(&picture[..], camstead_matter::fake::PICTURE, "CaptureSnapshot's JPEG");
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    assert!(kept.starts_with("matter1:"));
    assert!(!kept.contains("34970112332") && !info.extra.to_string().contains("20202021"));
    assert_eq!(
        driver.stream_source(camstead_core::api::StreamId::Main).url,
        "matter://127.0.0.1/main"
    );

    let mut events = driver.events().await.unwrap();
    assert_eq!(events.next().await, Some(DriverEvent::Detections(BTreeSet::new())));
    cam.motion(true);
    assert!(detections(&mut events, &BTreeSet::from([Detection::Motion])).await, "motion");
    cam.motion(false);
    assert!(detections(&mut events, &BTreeSet::new()).await, "motion ended");
    // A start and its end in one read (200 ms apart at most) still start.
    cam.motion(true);
    cam.motion(false);
    assert!(
        detections(&mut events, &BTreeSet::from([Detection::Motion])).await,
        "a short motion"
    );
    assert!(detections(&mut events, &BTreeSet::new()).await, "the short motion ended");
    cam.ring();
    assert!(detections(&mut events, &BTreeSet::from([Detection::Visitor])).await, "the doorbell");
    drop(events);
    driver.close().await;

    // The hub restarts: the camera comes back from its kept login.
    let f2 = factory(cam.addr().port());
    let mut extra = info.extra.clone();
    extra.as_object_mut().unwrap().remove(KEEP_AS_PASSWORD);
    let restored = f2.restore("127.0.0.1", "", &kept, &extra).unwrap();
    let mut events = restored.events().await.unwrap();
    assert_eq!(events.next().await, Some(DriverEvent::Detections(BTreeSet::new())));
    cam.ring();
    assert!(
        detections(&mut events, &BTreeSet::from([Detection::Visitor])).await,
        "the doorbell after a restore"
    );
    drop(events);

    // Removed here: the hub's fabric leaves the camera; the other app stays.
    restored.forget().await;
    restored.close().await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(cam.state().fabrics, vec!["Other app".to_string()]);
    assert!(matches!(
        f2.restore("127.0.0.1", "", "a password", &extra),
        Err(DriverError::AuthFailed)
    ));
}

/// rs-matter 0.4.1 keeps a finished PASE session and reuses it for the next
/// commissioning at the same address; the driver's PASE runs on a node of
/// its own, so a second camera at that address (a replaced camera, a reused
/// lease) is still commissioned.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_camera_at_the_same_address_is_commissioned() {
    let first = FakeCamera::start(FakeOptions::default()).unwrap();
    let addr = first.addr();
    let f = factory(addr.port());
    let (one, _) = f.connect(&request("127.0.0.1", &first.manual_code())).await.unwrap();
    one.close().await;
    drop(first);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let second = FakeCamera::start(FakeOptions {
        port: addr.port(),
        passcode: 24681357,
        discriminator: 1234,
        ..FakeOptions::default()
    })
    .unwrap();
    let (two, info) = f.connect(&request("127.0.0.1", &second.manual_code())).await.unwrap();
    assert_eq!(info.name, "Virtual Camera");
    assert_eq!(second.state().fabrics, vec!["Other app".to_string(), "Camstead".to_string()]);
    two.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codes_and_addresses_that_dont_work() {
    let cam = FakeCamera::start(FakeOptions::default()).unwrap();
    let f = factory(cam.addr().port());
    let r = f.connect(&request("127.0.0.1", "12345")).await;
    assert!(matches!(r, Err(DriverError::InvalidSetting(_))), "{:?}", r.err());
    // A code of another camera: PASE fails.
    let r = f.connect(&request("127.0.0.1", "00000000000")).await;
    assert!(r.is_err());
    let other = FakeCamera::start(FakeOptions {
        passcode: 12341234,
        ..FakeOptions::default()
    })
    .unwrap();
    let r = f.connect(&request("127.0.0.1", &other.manual_code())).await;
    assert!(matches!(r, Err(DriverError::AuthFailed)), "{:?}", r.err());
    // Nothing listens there.
    let silent = factory(9);
    let r = silent.connect(&request("127.0.0.1", &cam.manual_code())).await;
    assert!(matches!(r, Err(DriverError::Offline(_))), "{:?}", r.err());
    assert_eq!(cam.state().fabrics, vec!["Other app".to_string()]);
}
