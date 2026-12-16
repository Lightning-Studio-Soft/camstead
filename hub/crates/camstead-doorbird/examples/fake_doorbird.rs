//! The fake DoorBird on a port, for QA (`docs/qa/2026-10-23-bridges`):
//!
//! ```text
//! cargo run -p camstead-doorbird --features fake --example fake_doorbird -- --bind 127.0.0.1 --port 19810 [--password …] [--tls]
//! ```
//!
//! Its user is `abcdef0001`. It has no RTSP of its own: the QA script
//! serves `/mpeg/720p/media.amp` and `/mpeg/media.amp` with mediamtx behind
//! the same user, and runs the hub with `CAMSTEAD_DOORBIRD_PORTS`.
//! Controls: `POST /_fake/ring`, `POST /_fake/motion/{on|off}`,
//! `GET /_fake/state`.

use camstead_doorbird::fake::{FakeDoorbird, Options};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let args: Vec<String> = std::env::args().collect();
    let mut opts = Options::default();
    if let Some(p) = arg(&args, "--password") {
        opts.password = p;
    }
    opts.tls = args.iter().any(|a| a == "--tls");
    let bind = arg(&args, "--bind").unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = arg(&args, "--port").map_or(19810, |p| p.parse().expect("--port"));
    let fake = FakeDoorbird::start_on(format!("{bind}:{port}").parse().expect("an address"), opts).await;
    match &fake.fingerprint {
        Some(f) => println!("fake DoorBird on https://{}:{} (certificate {f})", fake.host(), fake.port()),
        None => println!("fake DoorBird on http://{}:{}", fake.host(), fake.port()),
    }
    let _ = tokio::signal::ctrl_c().await;
    println!("{}", fake.stats().to_json());
}
