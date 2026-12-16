//! A fake Ring cloud for QA (ADR 0061): Ring's OAuth with the two-step
//! code, two devices (a battery doorbell, id 30, and a spotlight camera,
//! id 12), snapshots, an event history, live-view tickets and the
//! signalling WebSocket with a test-pattern WebRTC sender that also hears
//! two-way talk and the speaker's `camera_options`.
//!
//! `cargo run -p camstead-ring --features fake --example fake_ring -- --port 18800 [--h264 <annex-b file>] [--fps 15] [--audio both|opus|pcmu]`
//!
//! The account: `owner@example.com`, password `Fake-ring-pass-1`, code
//! `123456`. Point a QA hub (`--features qa`) at it with
//! `CAMSTEAD_QA_RING_CLOUD=http://127.0.0.1:18800/`.
//! Controls: `POST /_fake/ding/30`, `/_fake/motion/30?person=1`,
//! `/_fake/revoke`, `/_fake/expire`, `/_fake/down`, `/_fake/up`,
//! `/_fake/offline/30/1`, `/_fake/talk/clear`; `GET /_fake/state`,
//! `GET /_fake/talk.wav` (what the speaker played, 8 kHz mono).

use camstead_ring::fake::{FakeRing, Options};

#[tokio::main]
async fn main() {
    let mut opts = Options::default();
    let mut port = 18800u16;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--h264" => {
                let path = args.next().expect("--h264 <file>");
                opts.h264 = std::fs::read(&path).expect("the H.264 file");
            }
            "--fps" => opts.fps = args.next().and_then(|p| p.parse().ok()).expect("--fps <n>"),
            "--audio" => opts.audio = args.next().and_then(|a| a.parse().ok()).expect("--audio both|opus|pcmu"),
            other => panic!("unknown argument {other}"),
        }
    }
    let fake = FakeRing::start_on(opts, port).await;
    println!("fake Ring cloud on {}", fake.url());
    tokio::signal::ctrl_c().await.expect("ctrl-c");
}
