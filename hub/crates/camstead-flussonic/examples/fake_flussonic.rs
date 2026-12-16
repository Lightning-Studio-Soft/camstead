//! A fake Flussonic Media Server on a port, for QA
//! (`docs/qa/2026-10-23-more-sources`):
//!
//! ```text
//! cargo run -p camstead-flussonic --features fake --example fake_flussonic -- --bind 127.0.0.1 --port 20020 [--password …] [--tls]
//! ```
//!
//! Its user is `flussonic`. Controls: `POST /_fake/motion/{stream}/{on|off}?type=motion|face|vehicle`,
//! `POST /_fake/drop`, `GET /_fake/state`.

use camstead_flussonic::fake::{FakeFlussonic, Options};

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
    opts.tls = args.iter().any(|a| a == "--tls");
    let bind = arg(&args, "--bind").unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = arg(&args, "--port").map_or(20020, |p| p.parse().expect("--port"));
    let fake = FakeFlussonic::start_on(format!("{bind}:{port}").parse().expect("an address"), opts).await;
    println!("fake Flussonic on {} (certificate {:?})", fake.host(), fake.pin);
    let _ = tokio::signal::ctrl_c().await;
    let s = fake.stats();
    println!(
        "refused {}, lists {}, sessions {}, fragments {}, previews {}, episode polls {}",
        s.refused, s.lists, s.sessions, s.fragments, s.previews, s.episode_polls
    );
}
