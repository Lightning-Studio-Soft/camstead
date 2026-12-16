//! The fake Kasa camera on ports of its own, for QA (`docs/qa/2026-10-23-bridges`):
//!
//! ```text
//! cargo run -p camstead-kasa --features fake --example fake_kasa -- \
//!     --bind 127.0.0.1 --stream-port 19790 --info-port 19791 [--password …] [--plain]
//! ```
//!
//! Run the hub with `CAMSTEAD_KASA_PORTS=stream=19790,info=19791`. `--plain`
//! answers without chunks (the KC200's way).

use camstead_kasa::fake::{FakeKasa, Options};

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
    opts.chunked = !args.iter().any(|a| a == "--plain");
    let ip = arg(&args, "--bind").unwrap_or_else(|| "127.0.0.1".into()).parse().expect("--bind");
    let stream: u16 = arg(&args, "--stream-port").map_or(19790, |p| p.parse().expect("--stream-port"));
    let info: u16 = arg(&args, "--info-port").map_or(19791, |p| p.parse().expect("--info-port"));
    let fake = FakeKasa::start_on(ip, stream, info, opts).await;
    println!(
        "fake Kasa camera on {ip}: stream {} (certificate {}), info {}",
        fake.stream_port, fake.fingerprint, fake.info_port
    );
    let _ = tokio::signal::ctrl_c().await;
    let s = &fake.stats;
    println!(
        "refused {}, busy {}, streams {}",
        s.refused.load(std::sync::atomic::Ordering::Relaxed),
        s.busy.load(std::sync::atomic::Ordering::Relaxed),
        s.streams.load(std::sync::atomic::Ordering::Relaxed)
    );
}
