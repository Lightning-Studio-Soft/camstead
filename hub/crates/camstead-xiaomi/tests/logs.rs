//! No secret in a log line while a Xiaomi camera is added, played and
//! refused (ADR 0060 §3). A test binary of its own: tracing's per-thread
//! subscriber misses events while other tests run beside it.

mod common;

use std::sync::{Arc, Mutex};

use camstead_cloudkeys::VideoCodec;
use camstead_core::api::StreamId;
use camstead_core::driver::DriverFactory;
use camstead_media::audio::AudioCodec as EngineAudio;
use camstead_xiaomi::fake::{Outage, Sound};
use common::*;

/// Everything logged while adding, playing and refusing.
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
    let w = world(VideoCodec::H265, Sound::Opus, false, None).await;
    let req = request(PASSWORD, opted_in());
    assert!(!format!("{req:?}").contains(PASSWORD));
    let (driver, _) = w.factory.connect(&req).await.unwrap();
    plays(
        &driver,
        StreamId::Sub,
        camstead_media::VideoCodec::H265,
        Some((EngineAudio::Pcma, 16_000)),
    )
    .await;
    let _ = w.factory.connect(&request("wrong-password-9", opted_in())).await;
    w.cloud.set_outage(Outage::Error);
    let _ = w.factory.connect(&request("another-wrong-password", opted_in())).await;
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(
        text.contains("xiaomi: added"),
        "the logs were captured: {}",
        &text[..text.len().min(3000)]
    );
    for secret in [
        PASSWORD,
        "wrong-password-9",
        "another-wrong-password",
        USER,
        "serviceToken",
        "V1:pt",
        "100000001",
    ] {
        assert!(!text.contains(secret), "{secret} in the logs");
    }
}
