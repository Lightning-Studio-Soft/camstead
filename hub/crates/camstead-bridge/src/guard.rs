//! **A refused login is sent once, and not again for half an hour.** A
//! server that refuses a token or password remembers the hub's address
//! too: Home Assistant bans an address after a few failed logins when its
//! `ip_ban_enabled` is on, a Synology's DSM blocks it after ten in five
//! minutes, Blue Iris and Frigate rate-limit or lock out. So the [`Guard`]
//! remembers a refusal by server and a hash of the login, and every later
//! call with it, from any camera of that server, fails at once without
//! reaching it; the hub's own retries (its event loop asks again every
//! minute after `auth_failed`) never become a retry loop against the
//! server. A new login (the owner's `PUT …/password`) is tried.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::time::Instant;

/// How long a refusal is held.
pub const HOLD: Duration = Duration::from_secs(30 * 60);

/// Held after a refusal: when, and how long is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub ago: Duration,
    pub left: Duration,
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "refused {} s ago; not sent again for {} s",
            self.ago.as_secs(),
            self.left.as_secs()
        )
    }
}

/// Logins a server refused, with when. Shared by every server a factory
/// made.
#[derive(Debug)]
pub struct Guard {
    hold: Duration,
    refused: Mutex<HashMap<String, Instant>>,
}

impl Default for Guard {
    fn default() -> Self {
        Self::new(HOLD)
    }
}

impl Guard {
    pub fn new(hold: Duration) -> Self {
        Self {
            hold,
            refused: Mutex::new(HashMap::new()),
        }
    }

    /// `Err` while `key` is held.
    pub fn check(&self, key: &str) -> Result<(), Held> {
        let now = Instant::now();
        let mut map = self.refused.lock().expect("poisoned");
        if let Some(at) = map.get(key).copied() {
            let ago = now.saturating_duration_since(at);
            let left = self.hold.saturating_sub(ago);
            if !left.is_zero() {
                return Err(Held { ago, left });
            }
            map.remove(key);
        }
        Ok(())
    }

    pub fn refuse(&self, key: &str) {
        self.refused.lock().expect("poisoned").insert(key.to_string(), Instant::now());
    }

    pub fn accepted(&self, key: &str) {
        self.refused.lock().expect("poisoned").remove(key);
    }

    /// Logins held now (tests).
    pub fn held(&self) -> usize {
        let now = Instant::now();
        self.refused
            .lock()
            .expect("poisoned")
            .values()
            .filter(|at| now.saturating_duration_since(**at) < self.hold)
            .count()
    }
}

/// The key a server and login are remembered by: never the login itself.
pub fn login_key(server: &str, user: &str, secret: &str) -> String {
    let mut h = Sha256::new();
    h.update(user.trim().to_lowercase().as_bytes());
    h.update([0]);
    h.update(secret.as_bytes());
    let hash = hex::encode(h.finalize());
    format!("{}|{}", server.to_ascii_lowercase(), &hash[..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins_are_remembered_by_a_hash() {
        let k = login_key("10.0.0.1:8123", "", "secret-token");
        assert!(!k.contains("secret-token"));
        assert_ne!(k, login_key("10.0.0.1:8123", "", "another"));
        assert_ne!(k, login_key("10.0.0.2:8123", "", "secret-token"));
        assert_eq!(login_key("NAS:5001", "Admin", "p"), login_key("nas:5001", "admin", "p"));
        assert!(k.starts_with("10.0.0.1:8123|"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_login_is_held_then_tried_again() {
        let g = Guard::default();
        assert!(g.check("k").is_ok());
        g.refuse("k");
        let held = g.check("k").unwrap_err();
        assert_eq!(held.left, HOLD);
        assert!(g.check("other").is_ok(), "another login is tried");
        assert_eq!(g.held(), 1);
        tokio::time::advance(HOLD + Duration::from_secs(1)).await;
        assert!(g.check("k").is_ok());
        assert_eq!(g.held(), 0);
        g.refuse("k");
        g.accepted("k");
        assert!(g.check("k").is_ok());
    }
}
