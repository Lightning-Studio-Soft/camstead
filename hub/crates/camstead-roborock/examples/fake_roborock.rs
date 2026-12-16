//! A fake Roborock cloud and its vacuums, for QA
//! (`docs/qa/2026-10-23-more-sources`):
//!
//! ```text
//! cargo run -p camstead-roborock --features fake --example fake_roborock -- --port 20040 --broker-port 20041 --ca-out <file>
//! ```
//!
//! The account is `owner@example.com`, its code `123456`; the first
//! vacuum's camera pattern is `1235`. A QA hub built with `--features qa`
//! takes `CAMSTEAD_QA_ROBOROCK_CLOUD=http://127.0.0.1:20040` and
//! `CAMSTEAD_QA_ROBOROCK_CA=<file>`.

use camstead_roborock::fake::{FakeRoborock, Options};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tracing_subscriber::fmt().with_env_filter("info").init();
    let args: Vec<String> = std::env::args().collect();
    let port: u16 = arg(&args, "--port").map_or(20040, |p| p.parse().expect("--port"));
    let broker: u16 = arg(&args, "--broker-port").map_or(20041, |p| p.parse().expect("--broker-port"));
    let fake = FakeRoborock::start_on(
        format!("127.0.0.1:{port}").parse().expect("an address"),
        format!("127.0.0.1:{broker}").parse().expect("an address"),
        Options::default(),
    )
    .await;
    if let Some(path) = arg(&args, "--ca-out") {
        std::fs::write(&path, fake.ca_pem()).expect("the authority's file");
    }
    println!("fake Roborock cloud on {} (broker {})", fake.base(), fake.broker);
    let _ = tokio::signal::ctrl_c().await;
    let s = fake.stats();
    let mut methods: Vec<String> = s.methods.iter().map(|(_, m)| m.clone()).collect();
    methods.sort();
    methods.dedup();
    // The hub's candidates: address and kind (`a=candidate:… <ip> <port> typ <kind>`).
    let candidates: Vec<String> = s
        .hub_candidates
        .iter()
        .filter_map(|c| {
            let f: Vec<&str> = c.split_whitespace().collect();
            let at = f.iter().position(|x| *x == "typ")?;
            Some(format!("{} {}", f.get(at.checked_sub(2)?)?, f.get(at + 1)?))
        })
        .collect();
    println!("hub candidates {candidates:?}");
    println!(
        "codes {}, logins {}, wrong codes {}, home reads {}, previews {}, stops {}, frames {}, methods {:?}",
        s.codes_sent, s.logins, s.wrong_codes, s.home_reads, s.previews, s.stops, s.frames, methods
    );
}
