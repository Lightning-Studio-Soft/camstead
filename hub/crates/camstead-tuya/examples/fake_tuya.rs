//! A fake Tuya cloud for QA (ADR 0067): one data center with the signed
//! token and business APIs (signatures checked), a linked account with a
//! wired camera (`fakevdevo0000000cam1`), a battery doorbell
//! (`fakevdevo0000000door`) and a plug, the message service over WebSocket
//! (Pulsar's consumer, AES-GCM) and an RTSPS media server (a test pattern
//! and a G.711 tone, a Digest login per link) behind its own authority.
//!
//! `cargo run -p camstead-tuya --features fake --example fake_tuya -- --port 19310 --media-port 19311 --ca-out <file> [--expire 7200]`
//!
//! The project: Access ID `fakeaccessid00000001`, secret
//! `not-a-real-tuya-secret-000000001` (after `/_fake/revoke`:
//! `not-a-real-tuya-secret-000000002`). Point a QA hub (`--features qa`) at
//! it with `CAMSTEAD_QA_TUYA_CLOUD=http://127.0.0.1:19310/`,
//! `CAMSTEAD_QA_TUYA_CA=<file>` and `CAMSTEAD_QA_TUYA_DOMAIN=tuya.test`.
//! Controls: `POST /_fake/motion/{id}?person=1`, `/_fake/ding/{id}`,
//! `/_fake/expire`, `/_fake/revoke`, `/_fake/down`, `/_fake/up`,
//! `/_fake/offline/{id}/1`, `/_fake/unlink/1`, `/_fake/plan/1`;
//! `GET /_fake/state`.

use camstead_tuya::fake::{FakeTuya, Options};

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let mut opts = Options::default();
    let (mut port, mut media_port) = (19310u16, 19311u16);
    let mut ca_out = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--media-port" => media_port = args.next().and_then(|p| p.parse().ok()).expect("--media-port <n>"),
            "--ca-out" => ca_out = Some(args.next().expect("--ca-out <file>")),
            "--expire" => opts.expire_time = args.next().and_then(|p| p.parse().ok()).expect("--expire <seconds>"),
            other => panic!("unknown argument {other}"),
        }
    }
    let fake = FakeTuya::start_on(opts, port, media_port).await;
    if let Some(path) = ca_out {
        std::fs::write(&path, &fake.authority().ca_pem).expect("the authority's file");
    }
    println!("fake Tuya cloud on {} (media server on {})", fake.url(), fake.media_port());
    tokio::signal::ctrl_c().await.expect("ctrl-c");
}
