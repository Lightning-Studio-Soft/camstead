//! The fake Dahua device from the tests, on a port, for QA
//! (`docs/qa/2026-10-18-dahua`):
//!
//! ```text
//! cargo run -p camstead-dahua --example fake_dahua -- --port 18680 --rtsp-port 18682 \
//!     [--password …] [--class IPC|VTO] [--name <title>] [--main-codec H.265] [--snapshot picture.jpg] [--channels 1]
//! ```
//!
//! Its control routes (no login): `POST /_fake/event` with an event line
//! (`Code=SmartMotionHuman;action=Start;index=0`), `POST /_fake/drop` (ends
//! the event streams), `POST /_fake/silent?on=true`, `GET /_fake/state`.

#[allow(dead_code)]
#[path = "../tests/fake/mod.rs"]
mod fake;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut cfg = fake::Config::default();
    if let Some(p) = arg(&args, "--port") {
        cfg.port = p.parse().expect("--port");
    }
    if let Some(p) = arg(&args, "--rtsp-port") {
        cfg.rtsp_port = p.parse().expect("--rtsp-port");
    }
    if let Some(c) = arg(&args, "--class") {
        // `VTO` is a video doorbell: it reports rings too.
        cfg.class = c;
    }
    if let Some(n) = arg(&args, "--name") {
        cfg.machine_name = n;
    }
    if let Some(p) = arg(&args, "--password") {
        cfg.password = p;
    }
    if let Some(c) = arg(&args, "--main-codec") {
        cfg.main_codec = c;
    }
    if let Some(n) = arg(&args, "--channels") {
        let n: usize = n.parse().expect("--channels");
        if n > 1 {
            cfg.class = "NVR".into();
            cfg.channels = (1..=n).map(|i| format!("Channel {i}")).collect();
        }
    }
    if let Some(path) = arg(&args, "--snapshot") {
        cfg.snapshot = std::fs::read(path).expect("--snapshot");
    }
    let fake = fake::Fake::start(cfg).await;
    println!("fake Dahua listening on {}", fake.host());
    let _ = tokio::signal::ctrl_c().await;
    let s = fake.stats();
    println!(
        "failed logins {}, good logins {}, attaches {}",
        s.failed_logins, s.good_logins, s.attaches
    );
}
