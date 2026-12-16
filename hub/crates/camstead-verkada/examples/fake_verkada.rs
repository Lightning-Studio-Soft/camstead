//! A fake Verkada API for QA (ADR 0073): the API key and its token, the
//! organization's cameras a page at a time, the streaming token, live HLS
//! of fMP4 segments (a test pattern and an AAC tone; AES-128 if asked),
//! thumbnails and events. It takes no write.
//!
//! `cargo run -p camstead-verkada --features fake --example fake_verkada -- --port 19620 [--jwt-life 1800]`
//!
//! The organization: id `1f2e3d4c-0000-4000-8000-00000000fa4e`, API key
//! `vkd-fake-api-key-1-0123456789abcdef`. Point a QA hub (`--features qa`)
//! at it with `CAMSTEAD_QA_VERKADA_CLOUD=http://127.0.0.1:19620/`.
//! Controls: `POST /_fake/motion/{camera}?objects=person`, `/_fake/expire`,
//! `/_fake/expire_jwt`, `/_fake/revoke`, `/_fake/new_key`, `/_fake/down`,
//! `/_fake/up`, `/_fake/slow/{n}`, `/_fake/offline/{camera}/{0|1}`,
//! `/_fake/hevc_only/{0|1}`, `/_fake/encrypt/{0|1}`,
//! `/_fake/streaming/{0|1}`; `GET /_fake/state`.

use camstead_verkada::fake::{FakeVerkada, Options};

#[tokio::main]
async fn main() {
    let mut opts = Options::default();
    let mut port = 19620u16;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--jwt-life" => opts.jwt_life = args.next().and_then(|p| p.parse().ok()).expect("--jwt-life <seconds>"),
            other => panic!("unknown argument {other}"),
        }
    }
    let fake = FakeVerkada::start_on(opts, port).await;
    println!("fake Verkada API on {}", fake.url());
    tokio::signal::ctrl_c().await.expect("ctrl-c");
}
