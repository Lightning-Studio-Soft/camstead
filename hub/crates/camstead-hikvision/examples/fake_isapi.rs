//! The fake Hikvision device of the crate's tests, on fixed ports, for a
//! real hub (`docs/qa/2026-10-18-hikvision/hikvision_qa.sh`):
//!
//! ```text
//! cargo run -p camstead-hikvision --example fake_isapi -- --http-port 18970 --https-port 18971 \
//!   --rtsp-port 18966 [--nvr] [--snapshot picture.jpg]
//! ```
//!
//! Its RTSP port (`adminAccesses`) points at a test pattern served
//! elsewhere (mediamtx at `/Streaming/Channels/101` and `102`). Controls
//! for the script, without a login, loopback only: `POST /qa/person?seconds=N`
//! (a person walking past: motion and a field detection each second),
//! `POST /qa/drop` (every alert stream dropped), `GET /qa/state` (the motor
//! position, presets, logins, alert streams, talk bytes; JSON).

#[path = "../tests/fake/mod.rs"]
mod fake;

use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;

#[derive(Parser)]
struct Args {
    #[arg(long, default_value_t = 18970)]
    http_port: u16,
    #[arg(long, default_value_t = 18971)]
    https_port: u16,
    /// Where the test pattern's RTSP is (what the device says its RTSP port is).
    #[arg(long, default_value_t = 554)]
    rtsp_port: u16,
    #[arg(long, default_value = "admin")]
    user: String,
    #[arg(long, env = "FAKE_ISAPI_PASSWORD", default_value = "Camstead-QA-2026")]
    password: String,
    /// An NVR with two channels instead of a camera.
    #[arg(long)]
    nvr: bool,
    /// The JPEG its snapshots answer with.
    #[arg(long)]
    snapshot: Option<PathBuf>,
    #[arg(long, default_value_t = 10)]
    heartbeat_secs: u64,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args = Args::parse();
    let jpeg = match &args.snapshot {
        Some(p) => std::fs::read(p)?,
        None => fake::TINY_JPEG.to_vec(),
    };
    let f = fake::Fake::start(fake::Options {
        kind: if args.nvr { fake::Kind::Nvr } else { fake::Kind::Camera },
        user: args.user,
        password: args.password,
        rtsp_port: args.rtsp_port,
        heartbeat: Duration::from_secs(args.heartbeat_secs),
        jpeg,
        http_port: args.http_port,
        https_port: args.https_port,
        ..fake::Options::default()
    })
    .await;
    println!(
        "fake ISAPI device: http {} https {} certificate sha256 {}",
        f.http,
        f.https.map(|a| a.to_string()).unwrap_or_default(),
        f.cert_sha256
    );
    tokio::signal::ctrl_c().await
}
