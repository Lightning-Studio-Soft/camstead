//! The fake Protect console from the tests, on a port, for QA
//! (`docs/qa/2026-10-19-unifi`):
//!
//! ```text
//! cargo run -p camstead-unifi --example fake_protect -- --port 18700 \
//!     [--key …] [--snapshot picture.jpg] [--ptz] [--talk-port 18706]
//! ```
//!
//! HTTPS with a certificate made for this run (its SHA-256 is printed). It
//! has no RTSP of its own: the QA script serves the aliases with mediamtx
//! on 7447 (`QaDrivewayHigh01`, `QaDrivewayMed001`, `QaDoorHigh000001`,
//! `QaDoorMedium0001`, and with `--ptz` `QaYardHigh000001`,
//! `QaYardMedium0001`).
//!
//! Its control routes (no key): `POST /_fake/event` with a frame for the
//! events socket, `POST /_fake/device`, `POST /_fake/drop` (closes both
//! sockets), `POST /_fake/rotate/{camera}`, `POST
//! /_fake/state/{camera}/{state}`, `GET /_fake/state`.

#[allow(dead_code)]
#[path = "../tests/fake/mod.rs"]
mod fake;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut cfg = fake::Config {
        rtsp: false,
        ..fake::Config::default()
    };
    if let Some(p) = arg(&args, "--port") {
        cfg.port = p.parse().expect("--port");
    }
    if let Some(k) = arg(&args, "--key") {
        cfg.api_key = k;
    }
    if let Some(p) = arg(&args, "--talk-port") {
        cfg.talk_port = p.parse().expect("--talk-port");
    }
    if let Some(path) = arg(&args, "--snapshot") {
        cfg.snapshot = std::fs::read(path).expect("--snapshot");
    }
    if args.iter().any(|a| a == "--ptz") {
        cfg.cameras.push(fake::FakeCamera::ptz());
    }
    let fake = fake::Fake::start(cfg).await;
    println!("fake Protect console on https://{} (certificate {})", fake.host(), fake.fingerprint);
    let _ = tokio::signal::ctrl_c().await;
    let s = fake.stats();
    println!(
        "refused {}, requests {}, event sockets {}, device sockets {}",
        s.refused, s.requests, s.event_opens, s.device_opens
    );
}
