//! Nothing secret in the Wyze driver's log (rule 3): the account's
//! password, the developer API key, Wyze's code and its session ids, the
//! tokens, the Kinesis channel's signature and the thumbnails' presigned
//! links. A test binary of its own: it captures the log with a process-wide
//! subscriber (`hub/agent-notes/rust.md`, "Traps: tests").

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverFactory};
use camstead_media::{Source, SourceConfig};
use camstead_wyze::WyzeFactory;
use camstead_wyze::fake::{self, FakeWyze, Options as FakeOptions};
use serde_json::json;

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn logs() -> &'static Logs {
    static LOGS: OnceLock<Logs> = OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = Logs::default();
        let sink = logs.clone();
        tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::DEBUG)
                .with_writer(move || sink.clone())
                .with_ansi(false)
                .finish(),
        )
        .expect("one subscriber");
        logs
    })
}

fn req(code: Option<&str>, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: fake::EMAIL.into(),
        password: fake::PASSWORD.into(),
        options: json!({ "channel": channel, "makerCode": code, "makerKey": { "keyId": fake::KEY_ID, "apiKey": fake::API_KEY } }),
    }
}

async fn play(cam: &dyn CameraDriver, frames: u64) {
    let src = cam.stream_source(StreamId::Main);
    let source = Source::new(SourceConfig {
        label: "logs".into(),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(StreamId::Main, cam.frame_source());
    source.acquire();
    source.start();
    for _ in 0..400 {
        if source.frames_total() >= frames {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(source.frames_total() >= frames);
    source.release();
    source.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_secret_is_logged() {
    let logs = logs();
    let fake = FakeWyze::start(FakeOptions::default()).await;
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.list_fresh = Duration::from_millis(100);
    let f = WyzeFactory::new(opts);
    let _ = f.connect(&req(None, None)).await;
    let _ = f.connect(&req(Some("000000"), None)).await;
    let _ = f.connect(&req(Some(fake::CODE), None)).await;
    let (cam, _) = f.connect(&req(None, Some(2))).await.unwrap();
    let (door, _) = f.connect(&req(None, Some(1))).await.unwrap();
    let _ = cam.snapshot(StreamId::Main).await.unwrap();
    for c in [&cam, &door] {
        c.set_cloud_video(true);
        play(c.as_ref(), 10).await;
    }
    let mut events = cam.events().await.unwrap();
    fake.motion(fake::CAM, true);
    let _ = tokio::time::timeout(Duration::from_secs(5), futures::StreamExt::next(&mut events)).await;
    fake.expire();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let _ = cam.refresh_info().await;
    fake.revoke();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let _ = cam.refresh_info().await;
    drop(events);
    cam.close().await;
    door.close().await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let text = String::from_utf8_lossy(&logs.0.lock().unwrap()).to_string();
    assert!(
        text.contains("Wyze camera added") && text.contains("live view: Kinesis"),
        "the log was captured"
    );
    for secret in [
        fake::PASSWORD,
        fake::API_KEY,
        fake::CODE,
        "fakesmssession",
        "fakecodesession",
        "faketok",
        "fakerfr",
        "fakekvssig",
        "fakethumbsig",
        "fakepicsig",
        "X-Amz-Signature",
        "X-Amz-Credential",
        "access_token",
    ] {
        assert!(!text.contains(secret), "{secret} in the logs");
    }
}
