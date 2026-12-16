//! A fake Google for Nest (ADR 0064 QA): the OAuth token endpoint, the
//! consent page (it sends the browser straight back with a code), the SDM
//! API with a WebRTC doorbell and an RTSP camera, a Pub/Sub subscription,
//! a WebRTC test-pattern sender, and an RTSPS one behind the fake's own
//! authority, written as DER to `--ca <file>` for the hub's QA build
//! (`CAMSTEAD_QA_NEST_CA`).
//!
//! `cargo run -p camstead-nest --features fake --example fake_nest -- --port 19190 --rtsps-port 19191 --ca <file> [--lifetime 300]`
//!
//! Its made-up project, client and devices: `camstead_nest::fake::Options`.
//! Controls: see `camstead_nest::fake`.

use camstead_nest::fake::{FakeNest, Options};

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tracing_subscriber::fmt().with_env_filter("info").init();
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let port: u16 = arg("--port").and_then(|p| p.parse().ok()).unwrap_or(19190);
    let rtsps: u16 = arg("--rtsps-port").and_then(|p| p.parse().ok()).unwrap_or(0);
    let mut opts = Options::default();
    if let Some(s) = arg("--lifetime").and_then(|s| s.parse().ok()) {
        opts.stream_lifetime = std::time::Duration::from_secs(s);
    }
    let fake = FakeNest::start_on(opts, port, rtsps).await;
    if let Some(path) = arg("--ca") {
        std::fs::write(&path, fake.ca_der()).expect("the CA file");
    }
    println!("fake Google for Nest on {} (RTSPS on {})", fake.url(), fake.rtsps_port());
    tokio::signal::ctrl_c().await.ok();
}
