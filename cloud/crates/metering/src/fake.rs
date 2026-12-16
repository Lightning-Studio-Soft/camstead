//! A TURN provider that records what it issues and revokes (tests).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use async_trait::async_trait;
use camstead_domain::turn::IceServer;
use camstead_platform::error::ApiError;
use camstead_relay::turn::TurnProvider;

pub const FAKE_TURN_URL: &str = "turn:turn.fake.test:3478?transport=udp";

#[derive(Default)]
pub struct FakeTurn {
    next: AtomicU64,
    failing: AtomicBool,
    /// `(identifier, username, ttl)` per credential issued.
    issued: Mutex<Vec<(String, String, u32)>>,
    revoked: Mutex<Vec<String>>,
}

impl FakeTurn {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes `credentials` fail (a provider outage).
    pub fn fail(&self, failing: bool) {
        self.failing.store(failing, Ordering::Relaxed);
    }

    pub fn issued(&self) -> Vec<(String, String, u32)> {
        self.issued.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn revoked(&self) -> Vec<String> {
        self.revoked.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

#[async_trait]
impl TurnProvider for FakeTurn {
    async fn credentials(
        &self,
        identifier: &str,
        ttl_secs: u32,
    ) -> Result<Vec<IceServer>, ApiError> {
        if self.failing.load(Ordering::Relaxed) {
            return Err(ApiError::provider("fake turn outage"));
        }
        let n = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let username = format!("fake-{n}");
        if let Ok(mut g) = self.issued.lock() {
            g.push((identifier.to_string(), username.clone(), ttl_secs));
        }
        Ok(vec![IceServer {
            urls: vec![FAKE_TURN_URL.to_string()],
            username: Some(username),
            credential: Some(format!("fake-credential-{n}")),
        }])
    }

    async fn revoke(&self, username: &str) -> Result<(), ApiError> {
        if let Ok(mut g) = self.revoked.lock() {
            g.push(username.to_string());
        }
        Ok(())
    }
}
