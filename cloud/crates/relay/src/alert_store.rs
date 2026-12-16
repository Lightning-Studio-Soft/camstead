//! Where camera alert channels live ([`crate::alerts`]).
//!
//! - A JSON file for the self-hosted helper, rewritten whole through a
//!   temporary file and a rename.
//! - Memory, for tests.
//! - DynamoDB in Camstead cloud (`camstead_aws::DdbAlertChannels`).
//!
//! Only hashes of the camera's secret and of the management key are kept.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use camstead_domain::alerts::AlertTarget;
use camstead_platform::error::ApiError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertChannel {
    pub id: String,
    /// SHA-256 (hex) of the secret in the camera's address.
    pub token_hash: String,
    /// SHA-256 (hex) of the management key.
    pub key_hash: String,
    pub hub_id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub targets: Vec<AlertTarget>,
    pub created_at: String,
    pub updated_at: String,
    /// Unix seconds: gone from then on, unless it's used before
    /// ([`crate::alerts::KEEP_SECS`]). 0: kept from before channels expired,
    /// dated at its next use.
    #[serde(default)]
    pub expires_at: i64,
}

#[async_trait]
pub trait AlertChannels: Send + Sync {
    async fn get(&self, id: &str) -> Result<Option<AlertChannel>, ApiError>;
    async fn put(&self, channel: &AlertChannel) -> Result<(), ApiError>;
    async fn delete(&self, id: &str) -> Result<(), ApiError>;
    /// The channel was used: it's kept until `expires_at`. Nothing else
    /// changes, and a channel closed meanwhile stays closed.
    async fn keep(&self, id: &str, expires_at: i64) -> Result<(), ApiError>;
    /// The channels a hub opened.
    async fn of_hub(&self, hub_id: &str) -> Result<Vec<String>, ApiError>;
}

fn ids_of(channels: &HashMap<String, AlertChannel>, hub_id: &str) -> Vec<String> {
    channels
        .values()
        .filter(|c| c.hub_id == hub_id)
        .map(|c| c.id.clone())
        .collect()
}

#[derive(Default)]
pub struct MemoryAlertChannels {
    channels: Mutex<HashMap<String, AlertChannel>>,
}

impl MemoryAlertChannels {
    pub fn new() -> Self {
        Self::default()
    }
}

fn poisoned<T>(_: T) -> ApiError {
    ApiError::internal("alert channels lock")
}

#[async_trait]
impl AlertChannels for MemoryAlertChannels {
    async fn get(&self, id: &str) -> Result<Option<AlertChannel>, ApiError> {
        Ok(self.channels.lock().map_err(poisoned)?.get(id).cloned())
    }

    async fn put(&self, channel: &AlertChannel) -> Result<(), ApiError> {
        self.channels
            .lock()
            .map_err(poisoned)?
            .insert(channel.id.clone(), channel.clone());
        Ok(())
    }

    async fn delete(&self, id: &str) -> Result<(), ApiError> {
        self.channels.lock().map_err(poisoned)?.remove(id);
        Ok(())
    }

    async fn keep(&self, id: &str, expires_at: i64) -> Result<(), ApiError> {
        if let Some(c) = self.channels.lock().map_err(poisoned)?.get_mut(id) {
            c.expires_at = expires_at;
        }
        Ok(())
    }

    async fn of_hub(&self, hub_id: &str) -> Result<Vec<String>, ApiError> {
        Ok(ids_of(&*self.channels.lock().map_err(poisoned)?, hub_id))
    }
}

/// The self-hosted helper's channels, in a JSON file (a missing file is
/// empty; a damaged one is an error, never silently reset).
pub struct FileAlertChannels {
    path: std::path::PathBuf,
    channels: Mutex<HashMap<String, AlertChannel>>,
}

impl FileAlertChannels {
    pub fn open(path: impl Into<std::path::PathBuf>) -> Result<Self, ApiError> {
        let path = path.into();
        let channels = match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw)
                .map_err(|e| ApiError::internal(format!("{} is damaged: {e}", path.display())))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => {
                return Err(ApiError::internal(format!(
                    "reading {}: {e}",
                    path.display()
                )));
            }
        };
        Ok(Self {
            path,
            channels: Mutex::new(channels),
        })
    }

    fn save(&self, channels: &HashMap<String, AlertChannel>) -> Result<(), ApiError> {
        let raw = serde_json::to_vec_pretty(channels).map_err(ApiError::internal)?;
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, raw)
            .and_then(|()| std::fs::rename(&tmp, &self.path))
            .map_err(|e| ApiError::internal(format!("writing {}: {e}", self.path.display())))
    }
}

#[async_trait]
impl AlertChannels for FileAlertChannels {
    async fn get(&self, id: &str) -> Result<Option<AlertChannel>, ApiError> {
        Ok(self.channels.lock().map_err(poisoned)?.get(id).cloned())
    }

    async fn put(&self, channel: &AlertChannel) -> Result<(), ApiError> {
        let mut channels = self.channels.lock().map_err(poisoned)?;
        channels.insert(channel.id.clone(), channel.clone());
        self.save(&channels)
    }

    async fn delete(&self, id: &str) -> Result<(), ApiError> {
        let mut channels = self.channels.lock().map_err(poisoned)?;
        if channels.remove(id).is_some() {
            self.save(&channels)?;
        }
        Ok(())
    }

    async fn keep(&self, id: &str, expires_at: i64) -> Result<(), ApiError> {
        let mut channels = self.channels.lock().map_err(poisoned)?;
        if let Some(c) = channels.get_mut(id) {
            c.expires_at = expires_at;
            self.save(&channels)?;
        }
        Ok(())
    }

    async fn of_hub(&self, hub_id: &str) -> Result<Vec<String>, ApiError> {
        Ok(ids_of(&*self.channels.lock().map_err(poisoned)?, hub_id))
    }
}
