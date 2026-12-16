//! A long-lived access token from a Home Assistant of the QA's own (part B
//! of `docs/qa/2026-10-23-bridges/homeassistant_qa.sh`): logs in to its
//! WebSocket with a short-lived token from the onboarding and asks for one
//! (`auth/long_lived_access_token`, as Home Assistant's profile page does),
//! printed on stdout. Never pointed at anyone's real Home Assistant.
//!
//! ```text
//! HA_TOKEN=<short-lived token> cargo run -p camstead-homeassistant --example ha_token -- ws://10.79.0.1:19720
//! ```

use std::sync::Arc;

use camstead_bridge::Trust;
use camstead_homeassistant::ws::{Conn, WsTiming};
use serde_json::json;

#[tokio::main]
async fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let base = std::env::args().nth(1).expect("the WebSocket base, ws://host:port");
    let token = std::env::var("HA_TOKEN").expect("HA_TOKEN: a short-lived access token");
    let tls = Arc::new(Trust::first_use().client_config().expect("TLS"));
    let conn = Conn::open(&base, &token, tls, WsTiming::default()).await.expect("logged in");
    let long = conn
        .call(json!({ "type": "auth/long_lived_access_token", "client_name": "Camstead QA", "lifespan": 1 }))
        .await
        .expect("a long-lived token");
    println!("{}", long.as_str().expect("a token"));
}
