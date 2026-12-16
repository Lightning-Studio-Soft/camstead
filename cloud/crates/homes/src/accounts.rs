//! Where an account's email comes from (the auth service's profiles). The
//! homes service only reads it: to email an owner, and to show an owner
//! who asked (masked).

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use camstead_platform::error::ApiError;

#[async_trait]
pub trait Accounts: Send + Sync {
    /// The account's email, if it has one and still exists.
    async fn email(&self, account_id: &str) -> Result<Option<String>, ApiError>;
}

/// Emails set by hand (tests).
#[derive(Default)]
pub struct MemoryAccounts(Mutex<HashMap<String, String>>);

impl MemoryAccounts {
    pub fn set(&self, account_id: &str, email: &str) {
        if let Ok(mut m) = self.0.lock() {
            m.insert(account_id.to_string(), email.to_string());
        }
    }
}

#[async_trait]
impl Accounts for MemoryAccounts {
    async fn email(&self, account_id: &str) -> Result<Option<String>, ApiError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| ApiError::internal("accounts lock"))?
            .get(account_id)
            .cloned())
    }
}
