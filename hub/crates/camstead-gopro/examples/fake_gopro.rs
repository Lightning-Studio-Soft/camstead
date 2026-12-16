//! A fake GoPro on a port, for QA (`docs/qa/2026-10-23-more-sources`):
//!
//! ```text
//! cargo run -p camstead-gopro --features fake --example fake_gopro -- --bind 127.0.0.1 --port 20010 [--old] [--no-webcam] [--hevc-preview]
//! ```
//!
//! `--old`: no `/gopro/camera/info` (HERO11 and older). `--no-webcam`: the
//! webcam answers 501 (HERO9 to HERO11 over Wi-Fi), so the preview plays.

use camstead_gopro::fake::{FakeGopro, Options};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let args: Vec<String> = std::env::args().collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    let opts = Options {
        model: if has("--old") { None } else { Some("HERO12 Black".into()) },
        webcam: !has("--no-webcam"),
        hevc_preview: has("--hevc-preview"),
    };
    let bind = arg(&args, "--bind").unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = arg(&args, "--port").map_or(20010, |p| p.parse().expect("--port"));
    let fake = FakeGopro::start_on(format!("{bind}:{port}").parse().expect("an address"), opts).await;
    println!("fake GoPro on {}", fake.host());
    let _ = tokio::signal::ctrl_c().await;
    let s = &fake.stats;
    let mut paths = fake.paths();
    paths.sort();
    paths.dedup();
    println!(
        "starts {}, stops {}, keep-alives {}, datagrams {}, paths {:?}",
        s.starts.load(std::sync::atomic::Ordering::SeqCst),
        s.stops.load(std::sync::atomic::Ordering::SeqCst),
        s.keep_alives.load(std::sync::atomic::Ordering::SeqCst),
        s.datagrams.load(std::sync::atomic::Ordering::SeqCst),
        paths
    );
}
