//! A fake Creality K2 camera service on a port, for QA
//! (`docs/qa/2026-10-23-more-sources`):
//!
//! ```text
//! cargo run -p camstead-creality --features fake --example fake_creality -- --bind 127.0.0.1 --port 20030
//! ```

use std::sync::atomic::Ordering;

use camstead_creality::fake::FakeCreality;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let args: Vec<String> = std::env::args().collect();
    let bind = arg(&args, "--bind").unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = arg(&args, "--port").map_or(20030, |p| p.parse().expect("--port"));
    let fake = FakeCreality::start_on(format!("{bind}:{port}").parse().expect("an address")).await;
    println!("fake Creality K2 on {}", fake.host());
    let _ = tokio::signal::ctrl_c().await;
    let s = &fake.stats;
    println!(
        "calls {}, live {}, frames {}, offers with sound {}",
        s.calls.load(Ordering::SeqCst),
        s.live.load(Ordering::SeqCst),
        s.frames.load(Ordering::SeqCst),
        s.offers_with_audio.load(Ordering::SeqCst)
    );
}
