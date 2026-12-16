//! Nothing secret in the SimpliSafe driver's log (rule 3): the sign-in
//! page's address and code, the tokens, LiveKit's and Kinesis's live-view
//! credentials, the TURN password. A test binary of its own: it captures
//! the log with a process-wide subscriber (`hub/agent-notes/rust.md`,
//! "Traps: tests").

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverFactory, MakerCloudError};
use camstead_media::{Source, SourceConfig};
use camstead_simplisafe::SimplisafeFactory;
use camstead_simplisafe::fake::{self, FakeSimplisafe, Options as FakeOptions};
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
        password: String::new(),
        options: json!({ "channel": channel, "oauth": { "code": code } }),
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
    let fake = FakeSimplisafe::start(FakeOptions {
        rotate: true,
        ..FakeOptions::default()
    })
    .await;
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    let f = SimplisafeFactory::new(opts);
    let Err(DriverError::MakerCloud {
        error: MakerCloudError::ConsentNeeded(url),
        ..
    }) = f.connect(&req(None, None)).await
    else {
        panic!("SimpliSafe's page");
    };
    let back = fake.browser(&url, fake::EMAIL, fake::PASSWORD).await.unwrap();
    let _ = f.connect(&req(Some(&back), None)).await;
    let (living, _) = f.connect(&req(None, Some(0))).await.unwrap();
    let (yard, _) = f.connect(&req(None, Some(2))).await.unwrap();
    let (hall, _) = f.connect(&req(None, Some(3))).await.unwrap();
    for cam in [&living, &yard, &hall] {
        cam.set_cloud_video(true);
        play(cam.as_ref(), 10).await;
    }
    fake.expire();
    let _ = living.snapshot(StreamId::Sub).await;
    let _ = living.snapshot(StreamId::Sub).await;
    for cam in [living, yard, hall] {
        cam.close().await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;

    let text = String::from_utf8_lossy(&logs.0.lock().unwrap()).to_string();
    assert!(
        text.contains("SimpliSafe camera added") && text.contains("LiveKit"),
        "the log was captured"
    );
    let code = back.split("code=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let challenge = url.split("code_challenge=").nth(1).unwrap().split('&').next().unwrap().to_string();
    for secret in [
        fake::PASSWORD,
        code.as_str(),
        challenge.as_str(),
        "fake-ss-code",
        "fake-ss-rt",
        "fake-ss-at",
        "fake-ss-live",
        "fake-turn-",
        "fake-login-session",
        "X-Amz-Signature",
        "access_token",
    ] {
        assert!(!text.contains(secret), "{secret} in the logs");
    }
}
