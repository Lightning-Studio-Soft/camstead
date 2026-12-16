//! A fake Blink cloud for QA (ADR 0066): the OAuth sign-in with its PIN,
//! a network with a Sync Module and two cameras (101, 102), a Mini (201)
//! and a doorbell (301), clips, thumbnails, live-view commands and an immis
//! server (a test pattern and a tone) behind its own authority.
//!
//! `cargo run -p camstead-blink --features fake --example fake_blink -- --port 19220 --immis-port 19221 --ca-out <file> [--duration 300]`
//!
//! The account: `owner@example.com`, password `Fake-blink-pass-1`, PIN
//! `135790`. Point a QA hub (`--features qa`) at it with
//! `CAMSTEAD_QA_BLINK_CLOUD=http://127.0.0.1:19220/`,
//! `CAMSTEAD_QA_BLINK_CA=<file>` and `CAMSTEAD_QA_BLINK_DOMAIN=blink.test`.
//! Controls: `POST /_fake/motion/{id}`, `/_fake/ding/{id}`, `/_fake/expire`,
//! `/_fake/revoke`, `/_fake/down`, `/_fake/up`, `/_fake/offline/{id}/1`;
//! `GET /_fake/state`.

use camstead_blink::fake::{FakeBlink, Options};

#[tokio::main]
async fn main() {
    let mut opts = Options::default();
    let (mut port, mut immis_port) = (19220u16, 19221u16);
    let mut ca_out = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--immis-port" => immis_port = args.next().and_then(|p| p.parse().ok()).expect("--immis-port <n>"),
            "--ca-out" => ca_out = Some(args.next().expect("--ca-out <file>")),
            "--duration" => opts.duration = args.next().and_then(|p| p.parse().ok()).expect("--duration <s>"),
            other => panic!("unknown argument {other}"),
        }
    }
    let fake = FakeBlink::start_on(opts, port, immis_port).await;
    if let Some(path) = ca_out {
        std::fs::write(&path, &fake.authority().ca_pem).expect("the authority's file");
    }
    println!("fake Blink cloud on {} (live view on {})", fake.url(), fake.immis_port());
    tokio::signal::ctrl_c().await.expect("ctrl-c");
}
