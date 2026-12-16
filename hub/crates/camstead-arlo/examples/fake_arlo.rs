//! A fake Arlo cloud for QA (ADR 0065): the sign-in with its code and the
//! trusted browser, a SmartHub (`FAKEBS0001`) with two cameras
//! (`FAKECAM0001`, `FAKECAM0002`) and a doorbell on Wi-Fi alone
//! (`FAKEDB0001`), the MQTT event broker, the stream commands and an RTSPS
//! media server (a test pattern and a tone) behind its own authority.
//!
//! `cargo run -p camstead-arlo --features fake --example fake_arlo -- --port 19210 --media-port 19211 --ca-out <file> [--no-mfa]`
//!
//! The account: `owner@example.com`, password `Fake-arlo-pass-1`, code
//! `246810`. Point a QA hub (`--features qa`) at it with
//! `CAMSTEAD_QA_ARLO_CLOUD=http://127.0.0.1:19210/`,
//! `CAMSTEAD_QA_ARLO_CA=<file>` and `CAMSTEAD_QA_ARLO_DOMAIN=arlo.test`.
//! Controls: `POST /_fake/motion/{id}?on=1&person=1`, `/_fake/ding/{id}`,
//! `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`,
//! `/_fake/offline/{id}/1`, `/_fake/mfa/0`; `GET /_fake/state`.

use camstead_arlo::fake::{FakeArlo, Options};

#[tokio::main]
async fn main() {
    let mut opts = Options::default();
    let (mut port, mut media_port) = (19210u16, 19211u16);
    let mut ca_out = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--media-port" => media_port = args.next().and_then(|p| p.parse().ok()).expect("--media-port <n>"),
            "--ca-out" => ca_out = Some(args.next().expect("--ca-out <file>")),
            "--no-mfa" => opts.mfa = false,
            other => panic!("unknown argument {other}"),
        }
    }
    let fake = FakeArlo::start_on(opts, port, media_port).await;
    if let Some(path) = ca_out {
        std::fs::write(&path, &fake.authority().ca_pem).expect("the authority's file");
    }
    println!("fake Arlo cloud on {} (media server on {})", fake.url(), fake.media_port());
    tokio::signal::ctrl_c().await.expect("ctrl-c");
}
