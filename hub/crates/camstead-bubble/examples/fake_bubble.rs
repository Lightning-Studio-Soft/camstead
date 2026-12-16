//! A fake bubble recorder on a port, for QA (`docs/qa/2026-10-23-bridges`):
//!
//! ```text
//! cargo run -p camstead-bubble --features fake --example fake_bubble -- --bind 127.0.0.1 --port 19830 [--password …] [--inputs 4] [--h265] [--plain-xml] [--livestream [--chunked]]
//! ```
//!
//! Its user is `admin`. With `--inputs 1` it's a camera. With
//! `--livestream` it's an ESeeCloud camera of the newer stream (ADR 0090).

use camstead_bubble::fake::{FakeBubble, Options};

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
    if let Some(n) = arg(&args, "--inputs") {
        opts.inputs = n.parse().expect("--inputs");
    }
    opts.h265_main = args.iter().any(|a| a == "--h265");
    opts.padded = !args.iter().any(|a| a == "--plain-xml");
    // ESeeCloud's newer stream (ADR 0090), its body in chunks or not.
    opts.livestream = args.iter().any(|a| a == "--livestream");
    opts.chunked = args.iter().any(|a| a == "--chunked");
    let bind = arg(&args, "--bind").unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = arg(&args, "--port").map_or(19830, |p| p.parse().expect("--port"));
    let fake = FakeBubble::start_on(format!("{bind}:{port}").parse().expect("an address"), opts).await;
    println!("fake bubble device on {}", fake.host());
    let _ = tokio::signal::ctrl_c().await;
    let s = &fake.stats;
    println!(
        "sessions {}, refused {}, too many {}, opened {:?}",
        s.sessions.load(std::sync::atomic::Ordering::SeqCst),
        s.refused.load(std::sync::atomic::Ordering::SeqCst),
        s.too_many.load(std::sync::atomic::Ordering::SeqCst),
        fake.opened()
    );
}
