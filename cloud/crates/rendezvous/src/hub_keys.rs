//! `hubId → publicKey`, registered on a hub's first `hello` (trust on first
//! use) and read by the push relay to check hub signatures. Keys never
//! change: a hub that loses its key needs a new hub id.
//!
//! Stores here: a JSON file (the self-hosted helper) and memory (tests).
//! Camstead cloud keeps them in DynamoDB (`camstead_aws::DdbHubKeys`).

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use camstead_platform::clock::rfc3339;
use camstead_platform::error::ApiError;

/// Outcome of presenting a key for a hub id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCheck {
    /// First contact: the key is now registered.
    Registered,
    /// The registered key.
    Matches,
    /// Another key is registered for this hub id.
    Mismatch,
}

#[async_trait]
pub trait HubKeys: Send + Sync {
    /// Registers `public_key` (canonical form) for `hub_id` if it has none,
    /// else compares.
    async fn register_or_check(
        &self,
        hub_id: &str,
        public_key: &str,
        now_secs: i64,
    ) -> Result<KeyCheck, ApiError>;

    /// The registered key, if any.
    async fn get(&self, hub_id: &str) -> Result<Option<String>, ApiError>;
}

fn time(secs: i64) -> String {
    chrono::DateTime::from_timestamp(secs, 0)
        .map(rfc3339)
        .unwrap_or_default()
}

/// In memory (unit tests).
#[derive(Default)]
pub struct MemoryHubKeys(Mutex<HashMap<String, String>>);

impl MemoryHubKeys {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl HubKeys for MemoryHubKeys {
    async fn register_or_check(
        &self,
        hub_id: &str,
        public_key: &str,
        _now_secs: i64,
    ) -> Result<KeyCheck, ApiError> {
        let mut map = self
            .0
            .lock()
            .map_err(|_| ApiError::internal("hub keys lock"))?;
        Ok(match map.get(hub_id) {
            None => {
                map.insert(hub_id.to_string(), public_key.to_string());
                KeyCheck::Registered
            }
            Some(k) if k == public_key => KeyCheck::Matches,
            Some(_) => KeyCheck::Mismatch,
        })
    }

    async fn get(&self, hub_id: &str) -> Result<Option<String>, ApiError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| ApiError::internal("hub keys lock"))?
            .get(hub_id)
            .cloned())
    }
}

/// In a JSON file (the self-hosted helper): `{"<hubId>": {"publicKey",
/// "createdAt"}}`, rewritten whole through a temporary file and a rename, so a
/// crash never leaves half a file. Keys must survive restarts: they are
/// trusted on first use, so forgetting them would let anyone claim a hub id.
pub struct FileHubKeys {
    path: std::path::PathBuf,
    keys: Mutex<HashMap<String, FileKey>>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileKey {
    public_key: String,
    created_at: String,
}

impl FileHubKeys {
    /// Reads `path` (a missing file is empty; a damaged one is an error,
    /// never silently reset).
    pub fn open(path: impl Into<std::path::PathBuf>) -> Result<Self, ApiError> {
        let path = path.into();
        let keys = match std::fs::read(&path) {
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
            keys: Mutex::new(keys),
        })
    }

    pub fn len(&self) -> usize {
        self.keys.lock().map(|k| k.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn save(&self, keys: &HashMap<String, FileKey>) -> Result<(), ApiError> {
        let raw = serde_json::to_vec_pretty(keys).map_err(ApiError::internal)?;
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, raw)
            .and_then(|()| std::fs::rename(&tmp, &self.path))
            .map_err(|e| ApiError::internal(format!("writing {}: {e}", self.path.display())))
    }
}

#[async_trait]
impl HubKeys for FileHubKeys {
    async fn register_or_check(
        &self,
        hub_id: &str,
        public_key: &str,
        now_secs: i64,
    ) -> Result<KeyCheck, ApiError> {
        let mut keys = self
            .keys
            .lock()
            .map_err(|_| ApiError::internal("hub keys lock"))?;
        if let Some(stored) = keys.get(hub_id) {
            return Ok(
                if camstead_platform::ids::ct_eq(&stored.public_key, public_key) {
                    KeyCheck::Matches
                } else {
                    KeyCheck::Mismatch
                },
            );
        }
        keys.insert(
            hub_id.to_string(),
            FileKey {
                public_key: public_key.to_string(),
                created_at: time(now_secs),
            },
        );
        if let Err(e) = self.save(&keys) {
            // Not written means not registered: the hub retries later.
            keys.remove(hub_id);
            return Err(e);
        }
        Ok(KeyCheck::Registered)
    }

    async fn get(&self, hub_id: &str) -> Result<Option<String>, ApiError> {
        Ok(self
            .keys
            .lock()
            .map_err(|_| ApiError::internal("hub keys lock"))?
            .get(hub_id)
            .map(|k| k.public_key.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn file_keys_survive_a_restart_and_refuse_a_damaged_file() {
        let dir = std::env::temp_dir().join(format!("camstead-keys-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hub-keys.json");
        let keys = FileHubKeys::open(&path).unwrap();
        assert!(keys.is_empty());
        assert_eq!(
            keys.register_or_check("h1", "k1", 1_791_230_112)
                .await
                .unwrap(),
            KeyCheck::Registered
        );
        assert_eq!(
            keys.register_or_check("h1", "k1", 0).await.unwrap(),
            KeyCheck::Matches
        );
        assert_eq!(
            keys.register_or_check("h1", "k2", 0).await.unwrap(),
            KeyCheck::Mismatch
        );

        let again = FileHubKeys::open(&path).unwrap();
        assert_eq!(again.get("h1").await.unwrap().as_deref(), Some("k1"));
        assert_eq!(
            again.register_or_check("h1", "k2", 0).await.unwrap(),
            KeyCheck::Mismatch
        );
        assert!(!dir.join("hub-keys.tmp").exists());

        std::fs::write(&path, "{not json").unwrap();
        assert!(FileHubKeys::open(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
