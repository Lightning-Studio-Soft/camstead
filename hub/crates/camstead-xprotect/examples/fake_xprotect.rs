//! A fake XProtect API Gateway on a port, for QA
//! (`docs/qa/2026-10-23-xprotect`):
//!
//! ```text
//! cargo run -p camstead-xprotect --features fake --example fake_xprotect -- --bind 127.0.0.1 --port 20200 [--tls] [--old] [--token-secs 3600]
//! ```
//!
//! Its basic user is `camstead-viewer` (`--password …`), its Windows user
//! `CORP\anna`. `--old` plays a server before 2025 R2 (no `deviceId`
//! sessions: video only). Controls: `POST /_fake/event` with
//! `{"camera", "type"}`, `POST /_fake/drop`, `GET /_fake/state`.

use camstead_xprotect::fake::{FakeXprotect, Options};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tracing_subscriber::fmt().with_env_filter("info").init();
    let args: Vec<String> = std::env::args().collect();
    let mut opts = Options::default();
    if let Some(p) = arg(&args, "--password") {
        opts.password = p;
    }
    if let Some(s) = arg(&args, "--token-secs") {
        opts.token_secs = s.parse().expect("--token-secs");
    }
    opts.tls = args.iter().any(|a| a == "--tls");
    opts.device_id = !args.iter().any(|a| a == "--old");
    let bind = arg(&args, "--bind").unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = arg(&args, "--port").map_or(20200, |p| p.parse().expect("--port"));
    let fake = FakeXprotect::start_on(format!("{bind}:{port}").parse().expect("an address"), opts).await;
    println!("fake XProtect on {} (certificate {:?})", fake.host(), fake.fingerprint);
    for i in 0..3 {
        let c = fake.camera(i);
        println!("camera {}: {} ({})", i + 1, c.id, c.name);
    }
    let _ = tokio::signal::ctrl_c().await;
    println!("stats {}", serde_json::to_string(&fake.stats()).unwrap_or_default());
}
