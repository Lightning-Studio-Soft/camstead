//! A fake Ivideon for QA (ADR 0101): `cargo run -p camstead-ivideon
//! --features fake --example fake_ivideon -- --port 20350`. It prints its
//! address and runs until stopped. The account: `owner@example.com`,
//! `Fake-ivideon-pass-1`.

use camstead_ivideon::fake::{FakeIvideon, Options};

#[tokio::main]
async fn main() {
    let mut port = 20350u16;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).expect("--port <port>"),
            other => panic!("unknown argument {other}"),
        }
    }
    let fake = FakeIvideon::start_on(Options::default(), port).await;
    println!("fake Ivideon on {}", fake.url());
    tokio::signal::ctrl_c().await.expect("a signal");
}
