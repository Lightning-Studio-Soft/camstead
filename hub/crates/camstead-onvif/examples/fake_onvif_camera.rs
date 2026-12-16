//! The fake ONVIF camera of the driver's tests, served for a hub to add
//! (`docs/qa/2026-10-18-onvif-v2`, ADR 0051):
//! `cargo run -p camstead-onvif --example fake_onvif_camera -- <bind> [--h265] [--digest] [--rtsp rtsp://127.0.0.1:8564] [--events <secs>]`
//! Login `camstead` / `fake-camera-pw`. Its streams are wherever `--rtsp`
//! points (`/main`, `/sub`: a test pattern), its encoders say H.265 with
//! `--h265` until a switch, `--digest` wants HTTP Digest too, and every
//! `--events` seconds it sees a vehicle for 4 s, then a line crossed.
//! Prints `listening <host:port>` and runs until stopped.

#[path = "../tests/support/fake_onvif.rs"]
mod fake;

use std::time::Duration;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bind = args.first().cloned().unwrap_or_else(|| "127.0.0.1:0".into());
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let kind = fake::Kind {
        digest: args.iter().any(|a| a == "--digest"),
        refuse: false,
        h265: args.iter().any(|a| a == "--h265"),
        rtsp: value("--rtsp"),
        hold_pulls: true,
        preset_picture: false,
        refuse_picture: false,
    };
    let every = value("--events").and_then(|s| s.parse::<u64>().ok());
    let (cam, addr) = fake::start_on(kind, &bind).await;
    println!("listening {addr}");
    if let Some(secs) = every {
        loop {
            tokio::time::sleep(Duration::from_secs(secs)).await;
            cam.push(fake::tapo_message("IsVehicle", "true"));
            println!("event: vehicle on");
            tokio::time::sleep(Duration::from_secs(4)).await;
            cam.push(fake::tapo_message("IsVehicle", "false"));
            cam.push(fake::line_crossed());
            println!("event: vehicle off, a line crossed");
        }
    }
    std::future::pending::<()>().await;
}
