//! Fixed-window rate limits on counters kept by a [`Counters`] store:
//! DynamoDB atomic counters in Camstead cloud (`camstead_aws`), or memory
//! for the self-hosted helper (one process, so counters needn't be shared).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::error::ApiError;

/// Where the counters live.
#[async_trait]
pub trait Counters: Send + Sync {
    /// Adds `n` to the counter `key` and returns its new value. The counter
    /// belongs to a window that ends at `window_end` (unix seconds); a store
    /// may forget it once `now_secs` is past that.
    async fn add(&self, key: &str, n: u32, window_end: i64, now_secs: i64)
    -> Result<u32, ApiError>;
}

/// Counters in this process (self-hosted helper, tests).
#[derive(Default)]
pub struct MemoryCounters {
    /// Key → (count, window end in unix seconds).
    counts: Mutex<HashMap<String, (u32, i64)>>,
}

impl MemoryCounters {
    #[cfg(test)]
    fn len(&self) -> usize {
        self.counts.lock().map(|c| c.len()).unwrap_or(0)
    }
}

#[async_trait]
impl Counters for MemoryCounters {
    async fn add(
        &self,
        key: &str,
        n: u32,
        window_end: i64,
        now_secs: i64,
    ) -> Result<u32, ApiError> {
        let mut counts = self
            .counts
            .lock()
            .map_err(|_| ApiError::internal("rate limit lock"))?;
        counts.retain(|_, (_, end)| *end > now_secs);
        let entry = counts.entry(key.to_string()).or_insert((0, window_end));
        entry.0 = entry.0.saturating_add(n);
        Ok(entry.0)
    }
}

#[derive(Clone)]
pub struct RateLimiter {
    counters: Arc<dyn Counters>,
}

/// Result of [`RateLimiter::take`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    /// How many of the requested hits fit under the limit (`0..=n`).
    pub allowed: u32,
    /// Seconds until the current window ends.
    pub retry_after: u64,
}

impl RateLimiter {
    pub fn new(counters: Arc<dyn Counters>) -> Self {
        Self { counters }
    }

    /// Counters in this process (self-hosted helper, tests).
    pub fn memory() -> Self {
        Self::new(Arc::new(MemoryCounters::default()))
    }

    /// Adds `n` to the counter of `(scope, key)` in the current window and
    /// returns the new count.
    async fn add(
        &self,
        scope: &str,
        key: &str,
        n: u32,
        window_secs: i64,
        now_secs: i64,
    ) -> Result<u32, ApiError> {
        let window = now_secs / window_secs;
        let pk = format!("RL#{scope}#{key}#{window}");
        self.counters
            .add(&pk, n, (window + 1) * window_secs, now_secs)
            .await
    }

    fn retry_after(window_secs: i64, now_secs: i64) -> u64 {
        let window = now_secs / window_secs;
        ((window + 1) * window_secs - now_secs).max(1) as u64
    }

    /// Counts one hit for `(scope, key)` in the current window; `429` once
    /// more than `limit` hits land in it.
    pub async fn hit(
        &self,
        scope: &str,
        key: &str,
        limit: u32,
        window_secs: i64,
        now_secs: i64,
    ) -> Result<(), ApiError> {
        let count = self.add(scope, key, 1, window_secs, now_secs).await?;
        if count > limit {
            return Err(ApiError::rate_limited(Self::retry_after(
                window_secs,
                now_secs,
            )));
        }
        Ok(())
    }

    /// Counts `n` hits at once and says how many fit under `limit` (the
    /// first ones win). Refused hits still count, so a caller that keeps
    /// pushing stays limited until the window ends.
    pub async fn take(
        &self,
        scope: &str,
        key: &str,
        n: u32,
        limit: u32,
        window_secs: i64,
        now_secs: i64,
    ) -> Result<Taken, ApiError> {
        if n == 0 {
            return Ok(Taken {
                allowed: 0,
                retry_after: 0,
            });
        }
        let count = self.add(scope, key, n, window_secs, now_secs).await?;
        let before = count.saturating_sub(n);
        Ok(Taken {
            allowed: limit.saturating_sub(before).min(n),
            retry_after: Self::retry_after(window_secs, now_secs),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_counts_per_window_and_forgets_old_ones() {
        let counters = Arc::new(MemoryCounters::default());
        let rl = RateLimiter::new(counters.clone());
        for _ in 0..3 {
            rl.hit("s", "k", 3, 60, 1_000).await.unwrap();
        }
        assert!(rl.hit("s", "k", 3, 60, 1_010).await.is_err());
        // Another key, and the next window, start from zero.
        rl.hit("s", "other", 3, 60, 1_010).await.unwrap();
        rl.hit("s", "k", 3, 60, 1_020).await.unwrap();

        let t = rl.take("t", "k", 5, 4, 60, 1_000).await.unwrap();
        assert_eq!((t.allowed, t.retry_after), (4, 20));
        assert_eq!(rl.take("t", "k", 2, 4, 60, 1_001).await.unwrap().allowed, 0);
        let before = counters.len();
        rl.hit("s", "k", 3, 60, 5_000).await.unwrap();
        assert!(counters.len() < before);
    }
}
