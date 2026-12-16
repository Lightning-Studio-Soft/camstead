//! Nothing secret in the Vivint driver's log (rule 3): the account's
//! password and Vivint's code, the tokens, the PubNub channel, the panel's
//! and cameras' RTSP logins (before and after they turn over). A test
//! binary of its own: it captures the log with a process-wide subscriber
//! (`hub/agent-notes/rust.md`, "Traps: tests").

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use camstead_core::api::StreamId;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverFactory};
use camstead_media::{Source, SourceConfig};
use camstead_vivint::VivintFactory;
use camstead_vivint::fake::{CODE, EMAIL, FakeVivint, Options as FakeOptions, PASSWORD};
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
        username: EMAIL.into(),
        password: PASSWORD.into(),
        options: json!({ "makerCloud": true, "channel": channel, "makerCode": code }),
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
    for _ in 0..400 {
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
async fn nothing_secret_is_logged() {
    let logs = logs();
    let fake = FakeVivint::start(FakeOptions {
        hold: Duration::from_secs(1),
        ..FakeOptions::default()
    })
    .await;
    let mut secrets: Vec<String> = fake.rtsp_passwords();
    let mut opts = fake.driver_options();
    opts.cameras_fresh = Duration::from_millis(200);
    let f = VivintFactory::new(opts);
    let _ = f.connect(&req(None, None)).await;
    let _ = f.connect(&req(Some("135791"), None)).await;
    let _ = f.connect(&req(Some(CODE), None)).await;
    let (door, info) = f.connect(&req(None, Some(0))).await.unwrap();
    let (yard, _) = f.connect(&req(None, Some(1))).await.unwrap();
    let kept = info.extra["keepAsPassword"].as_str().unwrap().to_string();
    play(door.as_ref(), StreamId::Main, 10).await;
    play(yard.as_ref(), StreamId::Sub, 10).await;
    let mut events = door.events().await.unwrap();
    fake.motion(28, true);
    for _ in 0..3 {
        let _ = tokio::time::timeout(Duration::from_secs(5), events.next()).await;
    }
    fake.rotate(true);
    secrets.extend(fake.rtsp_passwords());
    play(door.as_ref(), StreamId::Main, 10).await;
    play(yard.as_ref(), StreamId::Sub, 10).await;
    fake.expire();
    let _ = door.snapshot(StreamId::Sub).await;
    let _ = door.refresh_info().await;
    fake.revoke();
    let _ = door.events().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(events);

    let text = String::from_utf8_lossy(&logs.0.lock().unwrap()).to_string();
    assert!(
        text.contains("Vivint camera added") && text.contains("stream plays on the home network"),
        "the log was captured"
    );
    let rt = camstead_vivint::Login::decode_kept(&kept).unwrap().rt;
    for s in &secrets {
        assert!(!text.contains(s.as_str()), "an RTSP password in the logs");
    }
    for secret in [
        PASSWORD,
        CODE,
        "135791",
        rt.as_str(),
        kept.as_str(),
        fake.mbc(),
        "vvtok-",
        "vvrfr-",
        "Bearer",
        "code_verifier",
        "oauth2_authentication_csrf",
        "stream1",
        "Video-28",
    ] {
        assert!(!text.contains(secret), "{secret} in the logs");
    }
}
