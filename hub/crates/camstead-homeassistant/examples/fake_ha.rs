//! The fake Home Assistant on a port, for QA (`docs/qa/2026-10-23-bridges`):
//!
//! ```text
//! cargo run -p camstead-homeassistant --features fake --example fake_ha -- \
//!     --port 19700 [--token …] [--tls] [--pcma]
//! ```
//!
//! Its cameras: `camera.front_door` (a Reolink doorbell's device, with a
//! person and a motion sensor and a ring event), `camera.garden` (no
//! device, its motion sensor named after it) and `camera.porch_snapshots`
//! (no WebRTC). Controls (no token): `POST /_fake/state/{entity}/{state}`,
//! `POST /_fake/ring/{entity}`, `POST /_fake/drop`, `GET /_fake/state`.

use camstead_homeassistant::fake::{FakeHa, Options, Sound};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let args: Vec<String> = std::env::args().collect();
    let mut opts = Options::default();
    if let Some(t) = arg(&args, "--token") {
        opts.token = t;
    }
    opts.tls = args.iter().any(|a| a == "--tls");
    if args.iter().any(|a| a == "--pcma") {
        opts.sound = Sound::Pcma;
    }
    let port: u16 = arg(&args, "--port").map_or(19700, |p| p.parse().expect("--port"));
    let fake = FakeHa::start_on(format!("127.0.0.1:{port}").parse().expect("an address"), opts).await;
    match &fake.fingerprint {
        Some(f) => println!("fake Home Assistant on https://{} (certificate {f})", fake.host()),
        None => println!("fake Home Assistant on http://{}", fake.host()),
    }
    let _ = tokio::signal::ctrl_c().await;
    let s = fake.stats();
    println!(
        "refused {}, logins {}, offers {}, frames {}",
        s.refused, s.logins, s.offers, s.frames_sent
    );
}
