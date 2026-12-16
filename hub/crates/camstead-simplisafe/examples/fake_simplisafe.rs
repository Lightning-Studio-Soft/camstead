//! A fake SimpliSafe cloud for QA (ADR 0068): Auth0's sign-in page and
//! token endpoint, the subscriptions with two systems' cameras (a SimpliCam
//! and a Video Doorbell Pro on FLV, an Outdoor Camera on LiveKit and a
//! Wireless Indoor Camera on Kinesis at home, an outdoor camera on LiveKit
//! at the cabin), the media server, the app hub's live views, a LiveKit
//! server and a Kinesis channel behind a TURN server, the event socket. No
//! alarm: nothing can be armed or disarmed.
//!
//! `cargo run -p camstead-simplisafe --features fake --example fake_simplisafe -- --port 19400 --turn-port 19401 [--livekit-seconds 600] [--rotate] [--direct]`
//!
//! The account: `owner@example.com`, password `Fake-simplisafe-pass-1`
//! (typed on the fake's page: `GET /authorize…`, `POST /u/login`). Point a
//! QA hub (`--features qa`) at it with
//! `CAMSTEAD_QA_SIMPLISAFE_CLOUD=http://127.0.0.1:19400/`. Controls:
//! `POST /_fake/motion/{uuid}`, `/_fake/ding/{uuid}`,
//! `/_fake/shutter/{uuid}/{0|1}`, `/_fake/expire`, `/_fake/revoke`,
//! `/_fake/down`, `/_fake/up`, `/_fake/offline/{uuid}/{0|1}`; `GET
//! /_fake/state`.

use camstead_simplisafe::fake::{FakeSimplisafe, Options};

#[tokio::main]
async fn main() {
    let mut opts = Options::default();
    let (mut port, mut turn_port) = (19400u16, 19401u16);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--turn-port" => turn_port = args.next().and_then(|p| p.parse().ok()).expect("--turn-port <n>"),
            "--livekit-seconds" => opts.livekit_seconds = args.next().and_then(|p| p.parse().ok()).expect("--livekit-seconds <s>"),
            "--rotate" => opts.rotate = true,
            "--direct" => opts.relay_only = false,
            other => panic!("unknown argument {other}"),
        }
    }
    let fake = FakeSimplisafe::start_on(opts, port, turn_port).await;
    println!("fake SimpliSafe cloud on {}", fake.url());
    for c in &fake.options().cameras {
        println!("  {} {} ({}, {}, system {})", c.uuid, c.name, c.model, c.provider, c.sid);
    }
    tokio::signal::ctrl_c().await.expect("ctrl-c");
}
