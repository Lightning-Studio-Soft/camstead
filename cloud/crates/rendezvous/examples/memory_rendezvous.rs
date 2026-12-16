//! The rendezvous alone, all in memory (hub keys included): for QA and
//! local experiments without DynamoDB. A restart forgets every hub key, so
//! this is not a self-hosted deployment.
//!
//!   cargo run -p camstead-rendezvous --features local --example memory_rendezvous -- 127.0.0.1:8787

use std::sync::Arc;

use camstead_platform::clock::SystemClock;
use camstead_rendezvous::local::LocalRendezvous;
use camstead_rendezvous::{Limits, MemoryHubKeys};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:8787".into());
    let rv = LocalRendezvous::new(
        Arc::new(MemoryHubKeys::new()),
        Arc::new(SystemClock),
        Limits::default(),
    );
    rv.spawn_sweeper();
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("rendezvous on ws://{addr} (/v1/hub, /v1/device), keys in memory");
    axum::serve(listener, rv.router()).await?;
    Ok(())
}
