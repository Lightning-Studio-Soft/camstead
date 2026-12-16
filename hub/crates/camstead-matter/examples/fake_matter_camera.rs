//! The virtual Matter camera on its own, for QA (ADR 0063): rs-matter's
//! camera device with a test pattern over WebRTC, Opus sound, motion and a
//! doorbell button, in another admin's fabric already, on one address.
//! A small HTTP control port (loopback):
//!
//! - `POST /qa/motion?on=1` (or `on=0`), `POST /qa/ring`,
//!   `POST /qa/window` (the other app's "share" again);
//! - `GET /qa/state`: its fabrics, window, sessions and frames as JSON.
//!
//! `cargo run -p camstead-matter --features fake --example fake_matter_camera -- --bind 127.0.0.1 --port 5540 --control 18930`

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Json;
use axum::routing::{get, post};
use camstead_matter::fake::{FakeCamera, Options};
use clap::Parser;
use serde::Deserialize;

#[derive(Parser)]
struct Args {
    /// The one address the camera listens on.
    #[arg(long, default_value = "127.0.0.1")]
    bind: IpAddr,
    #[arg(long, default_value_t = 5540)]
    port: u16,
    /// The control port (loopback).
    #[arg(long, default_value_t = 18930)]
    control: u16,
    #[arg(long, default_value_t = 20202021)]
    passcode: u32,
    #[arg(long, default_value_t = 3840)]
    discriminator: u16,
    /// Start with no other admin (a camera commissioned by nobody yet).
    #[arg(long)]
    alone: bool,
}

#[derive(Deserialize)]
struct Motion {
    on: Option<u8>,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .with_ansi(false)
        .init();
    let args = Args::parse();
    let cam = Arc::new(FakeCamera::start(Options {
        bind: args.bind,
        port: args.port,
        passcode: args.passcode,
        discriminator: args.discriminator,
        other_admin: !args.alone,
        media: None,
    })?);
    println!("fake Matter camera on {}", cam.addr());
    println!("manual code {}", cam.manual_code());
    println!("qr {}", cam.qr_text());
    let app = Router::new()
        .route(
            "/qa/motion",
            post(|State(c): State<Arc<FakeCamera>>, Query(q): Query<Motion>| async move {
                c.motion(q.on.unwrap_or(1) == 1);
                StatusCode::NO_CONTENT
            }),
        )
        .route(
            "/qa/ring",
            post(|State(c): State<Arc<FakeCamera>>| async move {
                c.ring();
                StatusCode::NO_CONTENT
            }),
        )
        .route(
            "/qa/window",
            post(|State(c): State<Arc<FakeCamera>>| async move {
                c.open_window();
                StatusCode::NO_CONTENT
            }),
        )
        .route("/qa/state", get(|State(c): State<Arc<FakeCamera>>| async move { Json(c.state()) }))
        .with_state(Arc::clone(&cam));
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], args.control))).await?;
    axum::serve(listener, app).await
}
