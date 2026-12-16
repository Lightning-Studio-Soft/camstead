//! The cloud's FTPS ingest (ADR 0034): cameras without a hub upload their
//! clips here; every login is checked with the cloud, which hands out
//! credentials for that camera's prefix only.
//!
//! Settings, from the environment:
//!
//! - `FTPS_BIND` (`0.0.0.0:21`), `FTPS_CERT` and `FTPS_KEY` (PEM chain and
//!   key, Let's Encrypt), `FTPS_PASSIVE_IP` (the public address passive
//!   replies name), `FTPS_PASSIVE_PORTS` (`50000-50100`);
//! - `CLOUD_URL` (`https://api.mycamstead.com`) and `FTPS_SERVER_TOKEN_FILE`
//!   (a file holding the token the cloud knows the hash of: SSM `ftps`).

use std::sync::Arc;

use camstead_ftps::cloud::Cloud;
use camstead_ftps::{Config, serve};

fn var(key: &str) -> Result<String, String> {
    std::env::var(key).map_err(|_| format!("{key} isn't set"))
}

#[tokio::main]
async fn main() -> Result<(), String> {
    // Two TLS backends are linked (the FTP server's and the HTTP client's):
    // rustls needs to be told which one, or the server can't start.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let _ = tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .try_init();
    let token_file = var("FTPS_SERVER_TOKEN_FILE")?;
    let token = std::fs::read_to_string(&token_file)
        .map_err(|e| format!("{token_file}: {e}"))?
        .trim()
        .to_string();
    if token.len() < 32 {
        return Err("the server token is too short".into());
    }
    let cloud = Arc::new(Cloud::new(&var("CLOUD_URL")?, token, Arc::new(camstead_core::clock::SystemClock))?);
    let mut config = Config::new(
        std::env::var("FTPS_BIND").unwrap_or_else(|_| "0.0.0.0:21".into()),
        var("FTPS_CERT")?,
        var("FTPS_KEY")?,
    );
    config.passive_ip = match std::env::var("FTPS_PASSIVE_IP") {
        Ok(ip) => Some(ip.parse().map_err(|_| format!("FTPS_PASSIVE_IP {ip}"))?),
        Err(_) => None,
    };
    if let Ok(range) = std::env::var("FTPS_PASSIVE_PORTS") {
        let (a, b) = range.split_once('-').ok_or("FTPS_PASSIVE_PORTS: first-last")?;
        let (a, b) = (a.parse().map_err(|_| "passive port")?, b.parse().map_err(|_| "passive port")?);
        config.passive_ports = a..=b;
    }
    serve(config, cloud.clone(), cloud).await
}
