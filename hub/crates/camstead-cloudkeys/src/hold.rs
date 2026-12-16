//! A refused account login is sent once (ADR 0060 §4). Makers lock
//! accounts and add captchas after a few wrong passwords, and a hub that
//! retried every few seconds would get there fast: the refusal is held 30
//! minutes for that account and password, and answered from here. A
//! different password (the owner fixed it) is tried at once.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use camstead_core::driver::DriverError;
use sha2::{Digest, Sha256};

/// How long a refused login is held.
pub const HOLD: Duration = Duration::from_secs(30 * 60);

#[derive(Default)]
pub struct LoginHold {
    hold: Option<Duration>,
    /// Account (lower case) → when it was refused, and the password's hash.
    refused: Mutex<HashMap<String, (Instant, [u8; 32])>>,
}

impl LoginHold {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tests: a shorter hold.
    pub fn with_hold(hold: Duration) -> Self {
        Self {
            hold: Some(hold),
            ..Self::default()
        }
    }

    fn key(account: &str) -> String {
        account.trim().to_lowercase()
    }

    fn hash(password: &str) -> [u8; 32] {
        Sha256::digest(password.as_bytes()).into()
    }

    /// `AuthFailed` while this account's login with this password was
    /// refused less than the hold ago; nothing to send then.
    pub fn check(&self, account: &str, password: &str) -> Result<(), DriverError> {
        let hold = self.hold.unwrap_or(HOLD);
        let mut refused = self.refused.lock().expect("poisoned");
        let key = Self::key(account);
        match refused.get(&key) {
            Some((at, hash)) if at.elapsed() < hold && *hash == Self::hash(password) => Err(DriverError::AuthFailed),
            Some(_) => {
                refused.remove(&key);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// The maker refused this login: hold it.
    pub fn refused(&self, account: &str, password: &str) {
        self.refused
            .lock()
            .expect("poisoned")
            .insert(Self::key(account), (Instant::now(), Self::hash(password)));
    }

    /// The maker took it: nothing held.
    pub fn accepted(&self, account: &str) {
        self.refused.lock().expect("poisoned").remove(&Self::key(account));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_held_for_that_password_only() {
        let h = LoginHold::new();
        assert!(h.check("A@b.c", "one").is_ok());
        h.refused("A@b.c", "one");
        assert_eq!(h.check("a@b.c", "one"), Err(DriverError::AuthFailed));
        // A new password is tried (and forgets the old refusal).
        assert!(h.check("a@b.c", "two").is_ok());
        assert!(h.check("a@b.c", "one").is_ok());
        h.refused("a@b.c", "one");
        h.accepted("a@b.c");
        assert!(h.check("a@b.c", "one").is_ok());
    }

    #[test]
    fn the_hold_ends() {
        let h = LoginHold::with_hold(Duration::from_millis(20));
        h.refused("a", "p");
        assert!(h.check("a", "p").is_err());
        std::thread::sleep(Duration::from_millis(30));
        assert!(h.check("a", "p").is_ok());
    }
}
