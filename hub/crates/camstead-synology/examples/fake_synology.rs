//! The fake Surveillance Station on a port, for QA (`docs/qa/2026-10-23-bridges`):
//!
//! ```text
//! cargo run -p camstead-synology --features fake --example fake_synology -- \
//!     --port 19740 --rtsp-port 19741 [--password …] [--tls] [--key-ttl 60] [--path-form …]
//! ```
//!
//! Its cameras: 1 "Driveway", 4 "Garden", 9 "Old shed" (disabled). Live
//! view paths name 192.0.2.10 (the NAS's other network) on the RTSP port
//! given, with the account and a new stream key each time; mediamtx serves
//! them (`--path-form Sms_{id}.unicast`: mediamtx takes no `=` in a path,
//! where Surveillance Station's are `Sms={id}.unicast`) and asks the fake about each
//! login (`authMethod: http`, `POST /_fake/rtsp-auth`). Controls: `POST
//! /_fake/motion/{camera}/{on|off}`, `POST /_fake/expire`, `GET /_fake/state`.

use std::time::Duration;

use camstead_synology::fake::{FakeSynology, Options};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let args: Vec<String> = std::env::args().collect();
    let mut opts = Options::default();
    if let Some(p) = arg(&args, "--password") {
        opts.password = p;
    }
    if let Some(p) = arg(&args, "--rtsp-port") {
        opts.rtsp_port = p.parse().expect("--rtsp-port");
    }
    if let Some(f) = arg(&args, "--path-form") {
        opts.path_form = f;
    }
    if let Some(s) = arg(&args, "--key-ttl") {
        opts.key_ttl = Duration::from_secs(s.parse().expect("--key-ttl"));
    }
    opts.tls = args.iter().any(|a| a == "--tls");
    let port: u16 = arg(&args, "--port").map_or(19740, |p| p.parse().expect("--port"));
    let fake = FakeSynology::start_on(format!("127.0.0.1:{port}").parse().expect("an address"), opts).await;
    match &fake.fingerprint {
        Some(f) => println!("fake Surveillance Station on https://{} (certificate {f})", fake.host()),
        None => println!("fake Surveillance Station on http://{}", fake.host()),
    }
    let _ = tokio::signal::ctrl_c().await;
    let s = fake.stats();
    println!(
        "refused {}, logins {}, live paths {}, snapshots {}",
        s.refused, s.logins, s.live_paths, s.snapshots
    );
}
