//! A fake Vivint cloud for QA (ADR 0072): the sign-in with its code, the
//! API's reads, PubNub's subscribe, and two RTSP servers on loopback (the
//! panel's proxy and the front door camera's own stream, a test pattern
//! and an Opus tone) behind logins it can turn over. It has no alarm.
//!
//! `cargo run -p camstead-vivint --features fake --example fake_vivint -- --port 19600 --panel-port 19601 --camera-port 19602 [--mfa sent|app|none] [--hold 20]`
//!
//! The account: `owner@example.com` / `Fake-vivint-pass-1`, code `246810`.
//! Point a QA hub (`--features qa`) at it with
//! `CAMSTEAD_QA_VIVINT_CLOUD=http://127.0.0.1:19600/`. Controls: `POST
//! /_fake/motion/{id}?person=1`, `/_fake/ding/{id}`,
//! `/_fake/privacy/{id}/{0|1}`, `/_fake/thumbnail/{id}`,
//! `/_fake/rotate[?notify=1]`, `/_fake/drop`, `/_fake/expire`, `/_fake/revoke`,
//! `/_fake/down`, `/_fake/up`, `/_fake/offline/{id}/{0|1}`,
//! `/_fake/mfa/{none|sent|app}`; `GET /_fake/state`.

use camstead_vivint::fake::{FakeVivint, Mfa, Options};

#[tokio::main]
async fn main() {
    let mut opts = Options::default();
    let (mut port, mut panel_port, mut camera_port) = (19600u16, 19601u16, 19602u16);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--panel-port" => panel_port = args.next().and_then(|p| p.parse().ok()).expect("--panel-port <n>"),
            "--camera-port" => camera_port = args.next().and_then(|p| p.parse().ok()).expect("--camera-port <n>"),
            "--hold" => {
                opts.hold = std::time::Duration::from_secs(args.next().and_then(|p| p.parse().ok()).expect("--hold <seconds>"));
            }
            "--mfa" => {
                opts.mfa = match args.next().as_deref() {
                    Some("none") => Mfa::None,
                    Some("app") => Mfa::App,
                    Some("sent") => Mfa::Sent,
                    _ => panic!("--mfa sent|app|none"),
                }
            }
            other => panic!("unknown argument {other}"),
        }
    }
    let fake = FakeVivint::start_on(opts, port, panel_port, camera_port).await;
    println!(
        "fake Vivint cloud on {} (the panel's RTSP on {}, the camera's own on {})",
        fake.url(),
        fake.panel_port(),
        fake.camera_port()
    );
    tokio::signal::ctrl_c().await.expect("ctrl-c");
}
