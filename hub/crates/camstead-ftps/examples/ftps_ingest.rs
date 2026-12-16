//! The FTPS ingest on its own, for local QA (and the shape of the cloud's
//! service): cameras from a JSON file, clips into a folder laid out like
//! the recording bucket.
//!
//!   cargo run -p camstead-ftps --example ftps_ingest -- <bind> <cert.pem> <key.pem> <cameras.json> <folder> [passive-ip]
//!
//! `cameras.json`: `[{"user","password","hubId","cameraId","prefix"}]`
//! (`prefix` null: the camera has no plan). Point a camera's FTP settings
//! at `<bind>` with "FTPS (explicit TLS)" and passive mode.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use camstead_ftps::bucket::BucketSink;
use camstead_ftps::{Accounts, Config, IngestCamera};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    user: String,
    password: String,
    hub_id: String,
    camera_id: String,
    prefix: Option<String>,
}

struct FileAccounts(HashMap<String, (String, IngestCamera)>);

/// Never the passwords: the FTP server logs its accounts at every connection.
impl std::fmt::Debug for FileAccounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileAccounts")
            .field("cameras", &self.0.len())
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl Accounts for FileAccounts {
    async fn login(&self, user: &str, password: &str) -> Option<IngestCamera> {
        self.0.get(user).filter(|(p, _)| p == password).map(|(_, c)| c.clone())
    }
    async fn camera(&self, user: &str) -> Option<IngestCamera> {
        self.0.get(user).map(|(_, c)| c.clone())
    }
}

#[tokio::main]
async fn main() -> Result<(), String> {
    tracing_subscriber_init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [bind, cert, key, cameras, folder, rest @ ..] = args.as_slice() else {
        return Err("usage: ftps_ingest <bind> <cert.pem> <key.pem> <cameras.json> <folder> [passive-ip]".into());
    };
    let entries: Vec<Entry> =
        serde_json::from_str(&std::fs::read_to_string(cameras).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let accounts = FileAccounts(
        entries
            .into_iter()
            .map(|e| {
                let camera = IngestCamera {
                    user: e.user.clone(),
                    hub_id: e.hub_id,
                    camera_id: e.camera_id,
                    prefix: e.prefix,
                };
                (e.user, (e.password, camera))
            })
            .collect(),
    );
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let store = object_store::local::LocalFileSystem::new_with_prefix(folder).map_err(|e| e.to_string())?;
    let sink = BucketSink::new(Arc::new(store), Arc::new(camstead_core::clock::SystemClock));
    let mut config = Config::new(bind.clone(), cert, key);
    config.passive_ip = rest.first().and_then(|ip| ip.parse().ok());
    camstead_ftps::serve(config, Arc::new(accounts), Arc::new(sink)).await
}

fn tracing_subscriber_init() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .try_init();
}
