//! Nothing secret in the Ivideon driver's log (rule 3): the account's
//! password, a wrong one, its access and refresh tokens (before and after
//! they're turned over or revoked), the live stream's address and its key.
//! A test binary of its own: it captures the log with a process-wide
//! subscriber (`hub/agent-notes/rust.md`, "Traps: tests").

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverFactory};
use camstead_ivideon::IvideonFactory;
use camstead_ivideon::fake::{EMAIL, FakeIvideon, Options as FakeOptions, PASSWORD};
use camstead_media::{Source, SourceConfig};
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
                .with_max_level(tracing::Level::TRACE)
                .with_writer(move || sink.clone())
                .with_ansi(false)
                .finish(),
        )
        .expect("one subscriber");
        logs
    })
}

fn req(password: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: EMAIL.into(),
        password: password.into(),
        options: json!({ "channel": channel }),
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
    for _ in 0..600 {
        if source.frames_total() >= frames {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(source.frames_total() >= frames, "{} frames", source.frames_total());
    source.release();
    source.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_secret_in_the_log() {
    let logs = logs();
    let fake = FakeIvideon::start(FakeOptions::default()).await;
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.list_fresh = Duration::from_millis(100);
    let f = IvideonFactory::new(opts);
    let wrong = "ivideon-wrong-password-should-not-show";
    let _ = f.connect(&req(wrong, None)).await;
    let (cam, info) = f.connect(&req(PASSWORD, Some(0))).await.unwrap();
    let kept = info.extra[camstead_core::driver::KEEP_AS_PASSWORD].as_str().unwrap().to_string();
    cam.set_cloud_video(true);
    play(cam.as_ref(), 20).await;
    let _ = cam.snapshot(StreamId::Main).await;
    fake.expire();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let _ = cam.refresh_info().await;
    play(cam.as_ref(), 20).await;
    fake.revoke();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let _ = cam.refresh_info().await;
    f.check_login(&req(PASSWORD, Some(0))).await.unwrap();
    let _ = cam.refresh_info().await;

    let text = logs.0.lock().unwrap().clone();
    let text = String::from_utf8_lossy(&text);
    assert!(text.contains("Ivideon camera added"), "the log was captured");
    let mut secrets = fake.secrets();
    secrets.push(PASSWORD.into());
    secrets.push(wrong.into());
    secrets.push(kept);
    assert!(secrets.len() > 6, "{} secrets", secrets.len());
    for s in secrets.iter().filter(|s| s.len() >= 8) {
        assert!(!text.contains(s.as_str()), "a secret in the log: {}…", &s[..6]);
    }
    for word in ["access_token=", "refresh_token", "/ws/fakeivws"] {
        assert!(!text.contains(word), "{word} in the log");
    }
}
