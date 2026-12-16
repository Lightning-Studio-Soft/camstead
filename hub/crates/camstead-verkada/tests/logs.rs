//! Nothing secret in the Verkada driver's log (rule 3): the organization's
//! API key, its API tokens and streaming tokens (before and after they
//! lapse), a revoked key and the new one. A test binary of its own: it
//! captures the log with a process-wide subscriber (`hub/agent-notes/rust.md`,
//! "Traps: tests").

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverFactory};
use camstead_media::{Source, SourceConfig};
use camstead_verkada::VerkadaFactory;
use camstead_verkada::fake::{API_KEY, FakeVerkada, ORG_ID, Options as FakeOptions};
use futures::StreamExt;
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

fn req(key: &str, channel: Option<u8>) -> ConnectRequest {
    ConnectRequest {
        host: String::new(),
        username: ORG_ID.into(),
        password: key.into(),
        options: json!({ "channel": channel }),
    }
}

async fn play(cam: &dyn CameraDriver, stream: StreamId, frames: u64) {
    let src = cam.stream_source(stream);
    let source = Source::new(SourceConfig {
        label: "logs".into(),
        url: src.url,
        username: src.username,
        password: src.password,
    });
    source.set_frame_source(stream, cam.frame_source());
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
    let fake = FakeVerkada::start(FakeOptions::default()).await;
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.poll_every = Duration::from_millis(200);
    opts.cameras_fresh = Duration::from_millis(100);
    let f = VerkadaFactory::new(opts);
    let _ = f.connect(&req("vkd-wrong-key-should-not-show", None)).await;
    let (cam, _) = f.connect(&req(API_KEY, Some(0))).await.unwrap();
    cam.set_cloud_video(true);
    play(cam.as_ref(), StreamId::Main, 20).await;
    fake.set_encrypt(true);
    fake.expire();
    fake.expire_jwt();
    play(cam.as_ref(), StreamId::Sub, 20).await;
    let mut events = cam.events().await.unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(2), events.next()).await;
    fake.motion(&fake.options().cameras[0].id, &["person"]);
    let _ = tokio::time::timeout(Duration::from_secs(5), events.next()).await;
    // Revoked, then a new key.
    let old = fake.secrets();
    fake.revoke();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let _ = cam.refresh_info().await;
    let key = fake.new_key();
    f.check_login(&req(&key, Some(0))).await.unwrap();
    let _ = cam.snapshot(StreamId::Main).await;

    let text = logs.0.lock().unwrap().clone();
    let text = String::from_utf8_lossy(&text);
    assert!(text.contains("Verkada camera added"), "the log was captured");
    let mut secrets = old;
    secrets.extend(fake.secrets());
    secrets.push(key);
    secrets.push("vkd-wrong-key-should-not-show".into());
    for s in secrets.iter().filter(|s| s.len() >= 8) {
        assert!(!text.contains(s.as_str()), "a secret in the log: {}…", &s[..6]);
    }
    for word in ["jwt=", "x-api-key", "x-verkada-auth"] {
        assert!(!text.contains(word), "{word} in the log");
    }
}
