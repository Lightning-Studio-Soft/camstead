//! The fake Frigate on a port, for QA (`docs/qa/2026-10-23-bridges`):
//!
//! ```text
//! cargo run -p camstead-frigate --features fake --example fake_frigate -- \
//!     --port 19750 --rtsp-port 19751 [--password …] [--rtsp-password …] [--tls] [--open]
//! ```
//!
//! Its cameras: `front_door` (main and a sub stream, person, car, dog,
//! sound), `yard`, `garage` (no restream) and `attic` (off); its go2rtc
//! restream on the RTSP port given, with a login it checks for mediamtx
//! (`POST /_fake/rtsp-auth`). Controls: `POST /_fake/event`, `POST
//! /_fake/motion/{camera}/{ON|OFF}`, `POST /_fake/drop`, `GET /_fake/state`.

use camstead_frigate::fake::{FakeFrigate, Options};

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
    if let Some(p) = arg(&args, "--rtsp-password") {
        opts.rtsp_password = p;
    }
    if let Some(p) = arg(&args, "--rtsp-port") {
        opts.rtsp_port = p.parse().expect("--rtsp-port");
    }
    opts.tls = args.iter().any(|a| a == "--tls");
    opts.open = args.iter().any(|a| a == "--open");
    let port: u16 = arg(&args, "--port").map_or(19750, |p| p.parse().expect("--port"));
    let fake = FakeFrigate::start_on(format!("127.0.0.1:{port}").parse().expect("an address"), opts).await;
    match &fake.fingerprint {
        Some(f) => println!("fake Frigate on https://{} (certificate {f})", fake.host()),
        None => println!("fake Frigate on http://{}", fake.host()),
    }
    let _ = tokio::signal::ctrl_c().await;
    let s = fake.stats();
    println!("refused {}, logins {}, snapshots {}", s.refused, s.logins, s.snapshots);
}
