//! `camstead-helper`: the rendezvous and push relay, self-hosted (see lib.rs
//! and `cloud/selfhost/README.md`).
//!
//! Env: PORT (8787), BIND (0.0.0.0), DATA_DIR (./data),
//! FCM_SERVICE_ACCOUNT_FILE (your Firebase project's service-account JSON, for
//! your own build of the app; unset = no FCM), BEHIND_PROXY (1 = trust
//! X-Forwarded-For from your reverse proxy), RUST_LOG.

use std::net::SocketAddr;
use std::sync::Arc;

use camstead_relay::{FcmSender, HttpFcm, ServiceAccount};
use camstead_selfhost::{Config, Helper};

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    camstead_platform::logging::init();
    let port: u16 = env_or("PORT", "8787").parse()?;
    let bind = env_or("BIND", "0.0.0.0");
    let mut cfg = Config::new(env_or("DATA_DIR", "data"));
    cfg.behind_proxy = env_or("BEHIND_PROXY", "0") == "1";
    if let Ok(path) = std::env::var("FCM_SERVICE_ACCOUNT_FILE")
        && !path.trim().is_empty()
    {
        let account: ServiceAccount = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
        tracing::info!(project = %account.project_id, "push through your Firebase project");
        cfg.fcm = Some(Arc::new(HttpFcm::new(account)?) as Arc<dyn FcmSender>);
    } else {
        tracing::info!(
            "no FCM_SERVICE_ACCOUNT_FILE: FCM pushes answer failed (UnifiedPush doesn't need it)"
        );
    }
    let data = cfg.data_dir.clone();
    let helper = Helper::open(cfg)?;
    let listener = tokio::net::TcpListener::bind((bind.as_str(), port)).await?;
    tracing::info!(port, data = %data.display(), "camstead helper listening");
    axum::serve(
        listener,
        helper
            .router()
            .into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}
