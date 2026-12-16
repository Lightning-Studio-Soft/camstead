//! Idempotent replays keyed by the client's `requestId`.
//!
//! Read with [`Idempotency::get`] first and return the stored response on a
//! hit; store the answer with [`Idempotency::store`]. Replies live in a
//! [`Replies`] store: DynamoDB in Camstead cloud (`camstead_aws`, which also
//! builds the item for a `TransactWriteItems` when a stored response and
//! its effect must commit together), memory in the self-hosted helper
//! ([`Idempotency::memory`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::ApiError;

/// Stored replies live for 7 days.
pub const IDEMPOTENCY_TTL_SECS: i64 = 7 * 24 * 3600;

/// Where replies live.
#[async_trait]
pub trait Replies: Send + Sync {
    /// The stored body for `key`, if any.
    async fn get(&self, key: &str) -> Result<Option<String>, ApiError>;
    /// Stores `body` for `key` until `expires_at` (unix seconds), unless a
    /// reply is already there (the first write wins).
    async fn put(
        &self,
        key: &str,
        body: String,
        expires_at: i64,
        now_secs: i64,
    ) -> Result<(), ApiError>;
}

/// Replies kept in this process (self-hosted helper, tests); lost on restart.
#[derive(Default)]
pub struct MemoryReplies {
    /// Key → (body JSON, expiry in unix seconds).
    replies: Mutex<HashMap<String, (String, i64)>>,
}

#[async_trait]
impl Replies for MemoryReplies {
    async fn get(&self, key: &str) -> Result<Option<String>, ApiError> {
        let m = self
            .replies
            .lock()
            .map_err(|_| ApiError::internal("idempotency lock"))?;
        Ok(m.get(key).map(|(body, _)| body.clone()))
    }

    async fn put(
        &self,
        key: &str,
        body: String,
        expires_at: i64,
        now_secs: i64,
    ) -> Result<(), ApiError> {
        let mut m = self
            .replies
            .lock()
            .map_err(|_| ApiError::internal("idempotency lock"))?;
        m.retain(|_, (_, expires)| *expires > now_secs);
        m.entry(key.to_string()).or_insert((body, expires_at));
        Ok(())
    }
}

#[derive(Clone)]
pub struct Idempotency {
    replies: Arc<dyn Replies>,
}

impl Idempotency {
    pub fn new(replies: Arc<dyn Replies>) -> Self {
        Self { replies }
    }

    /// Replies kept in this process (self-hosted helper, tests); lost on restart.
    pub fn memory() -> Self {
        Self::new(Arc::new(MemoryReplies::default()))
    }

    /// The store key of one request: `IDEM#<scope>#<user>#<requestId>`.
    pub fn key(scope: &str, user_id: &str, request_id: &str) -> String {
        format!("IDEM#{scope}#{user_id}#{request_id}")
    }

    /// A previously stored response body, if this request already ran.
    pub async fn get<T: DeserializeOwned>(
        &self,
        scope: &str,
        user_id: &str,
        request_id: &str,
    ) -> Result<Option<T>, ApiError> {
        let Some(body) = self
            .replies
            .get(&Self::key(scope, user_id, request_id))
            .await?
        else {
            return Ok(None);
        };
        serde_json::from_str(&body)
            .map(Some)
            .map_err(ApiError::internal)
    }

    /// Stores a response (best effort, first write wins).
    pub async fn store<T: Serialize>(
        &self,
        scope: &str,
        user_id: &str,
        request_id: &str,
        body: &T,
        now_secs: i64,
    ) -> Result<(), ApiError> {
        let json = serde_json::to_string(body).map_err(ApiError::internal)?;
        self.replies
            .put(
                &Self::key(scope, user_id, request_id),
                json,
                now_secs + IDEMPOTENCY_TTL_SECS,
                now_secs,
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_answers_the_first_reply_until_it_expires() {
        let idem = Idempotency::memory();
        assert_eq!(idem.get::<u32>("push", "h", "r").await.unwrap(), None);
        idem.store("push", "h", "r", &1u32, 1_000).await.unwrap();
        idem.store("push", "h", "r", &2u32, 1_001).await.unwrap();
        assert_eq!(idem.get::<u32>("push", "h", "r").await.unwrap(), Some(1));
        assert_eq!(idem.get::<u32>("push", "h", "other").await.unwrap(), None);
        // A store a week later drops it.
        idem.store("push", "h", "s", &3u32, 1_000 + IDEMPOTENCY_TTL_SECS)
            .await
            .unwrap();
        assert_eq!(idem.get::<u32>("push", "h", "r").await.unwrap(), None);
    }
}
