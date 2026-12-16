//! A fake HAP camera for QA (ADR 0062): pairs with its setup code, streams
//! the test pattern over SRTP with a tone, answers mDNS queries sent to its
//! responder, and takes commands on a control port:
//!
//! - `POST /qa/motion?aid=1&on=1` (or `on=0`), `POST /qa/ring?aid=1`
//! - `POST /qa/drop` (every connection closes, as a reboot would)
//! - `GET /qa/state` (what it has seen, as JSON)
//!
//! ```text
//! cargo run -p camstead-homekit --features fake --example fake_hap -- \
//!   --bind 127.0.0.1 --port 51826 --mdns 127.0.0.1:15353 --control 18930 [--doorbell] [--cameras 2]
//! ```

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::routing::{get, post};
use camstead_homekit::fake::{FakeHap, FakeOptions};
use camstead_homekit::stream_config::{AudioChoice, AudioCodec};
use clap::Parser;

#[derive(Parser)]
struct Args {
    #[arg(long, default_value = "127.0.0.1")]
    bind: IpAddr,
    #[arg(long, default_value_t = 0)]
    port: u16,
    #[arg(long, default_value = "031-45-154")]
    code: String,
    #[arg(long, default_value = "0E:12:A7:C3:55:F0")]
    id: String,
    #[arg(long, default_value = "Fake Cam")]
    name: String,
    /// A doorbell (category 18, a Doorbell service).
    #[arg(long)]
    doorbell: bool,
    /// More than one: a bridge with this many cameras.
    #[arg(long, default_value_t = 1)]
    cameras: usize,
    /// Where its mDNS responder listens.
    #[arg(long)]
    mdns: Option<SocketAddr>,
    /// The control port (on the bind address).
    #[arg(long, default_value_t = 18930)]
    control: u16,
    /// The sound it offers: opus, pcma, pcmu, aac-eld (alone: video only at the hub).
    #[arg(long, default_value = "opus")]
    audio: String,
}

#[derive(serde::Deserialize)]
struct Which {
    #[serde(default = "one")]
    aid: u64,
    #[serde(default)]
    on: u8,
}

fn one() -> u64 {
    1
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let a = Args::parse();
    let choice = |codec, rate| AudioChoice {
        codec,
        channels: 1,
        bitrate_mode: 0,
        rate,
    };
    let audio = match a.audio.as_str() {
        "pcma" => vec![choice(AudioCodec::Pcma, 0)],
        "pcmu" => vec![choice(AudioCodec::Pcmu, 0)],
        "aac-eld" => vec![choice(AudioCodec::AacEld, 1)],
        _ => vec![choice(AudioCodec::AacEld, 1), choice(AudioCodec::Opus, 1)],
    };
    let fake = Arc::new(
        FakeHap::start(FakeOptions {
            code: a.code,
            id: a.id,
            name: a.name,
            category: if a.doorbell {
                18
            } else if a.cameras > 1 {
                2
            } else {
                17
            },
            bind: a.bind,
            port: a.port,
            cameras: a.cameras,
            doorbell: a.doorbell,
            audio,
            mdns: a.mdns,
            ..FakeOptions::default()
        })
        .await,
    );
    println!(
        "HAP {} mDNS {:?} setup payload {}",
        fake.addr(),
        fake.mdns_addr(),
        fake.setup_payload()
    );
    let app = Router::new()
        .route(
            "/qa/motion",
            post(|State(f): State<Arc<FakeHap>>, Query(w): Query<Which>| async move {
                f.motion(w.aid, w.on == 1);
                "ok"
            }),
        )
        .route(
            "/qa/ring",
            post(|State(f): State<Arc<FakeHap>>, Query(w): Query<Which>| async move {
                f.ring(w.aid);
                "ok"
            }),
        )
        .route(
            "/qa/drop",
            post(|State(f): State<Arc<FakeHap>>| async move {
                f.drop_connections();
                "ok"
            }),
        )
        .route(
            "/qa/state",
            get(|State(f): State<Arc<FakeHap>>| async move { axum::Json(f.stats()) }),
        )
        .with_state(Arc::clone(&fake));
    let listener = tokio::net::TcpListener::bind((a.bind, a.control)).await.expect("the control port");
    axum::serve(listener, app).await.expect("the control server");
}
