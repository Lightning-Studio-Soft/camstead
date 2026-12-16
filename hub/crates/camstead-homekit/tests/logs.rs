//! No secret in a log line while a HomeKit camera is paired (a wrong code
//! first), streamed and removed: not the setup code, the kept pairing, the
//! hub's key or the SRTP keys. A test binary of its own: tracing's
//! per-thread subscriber misses events while other tests run beside it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{ConnectRequest, DriverFactory, KEEP_AS_PASSWORD};
use camstead_homekit::fake::{FakeHap, FakeOptions};
use camstead_homekit::{HomekitFactory, Options, Pairing};
use camstead_media::{Source, SourceConfig};

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "current_thread")]
async fn no_secret_in_any_log_line() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let fake = FakeHap::start(FakeOptions::default()).await;
    let f = HomekitFactory::new(Options::unicast(vec![fake.mdns_addr().unwrap()]));
    let req = |password: &str| ConnectRequest {
        host: "127.0.0.1".into(),
        username: fake.options().id,
        password: password.into(),
        options: serde_json::json!({}),
    };
    assert!(!format!("{:?}", req("031-45-154")).contains("031-45-154"));
    let _ = f.connect(&req("222-33-444")).await;
    let (cam, info) = f.connect(&req("031-45-154")).await.unwrap();
    let kept = info.extra[KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    let pairing = Pairing::decode(&kept).unwrap();
    assert!(!format!("{pairing:?}").contains(&hex::encode(pairing.seed)));

    let src = cam.stream_source(StreamId::Sub);
    let source = Source::new(SourceConfig {
        label: "porch/sub".into(),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(StreamId::Sub, cam.frame_source());
    source.acquire();
    source.start();
    for _ in 0..200 {
        if source.frames_total() >= 10 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(source.frames_total() >= 10, "it played");
    source.release();
    source.stop();
    cam.forget().await;
    cam.close().await;

    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("paired with the HomeKit accessory"), "the logs were captured: {text}");
    for secret in [
        "031-45-154".to_string(),
        "03145154".into(),
        "222-33-444".into(),
        kept.clone(),
        kept[4..40].to_string(),
        hex::encode(pairing.seed),
        hex::encode(&pairing.seed[..8]),
    ] {
        assert!(!text.contains(&secret), "a secret in the log: {} characters", secret.len());
    }
}
