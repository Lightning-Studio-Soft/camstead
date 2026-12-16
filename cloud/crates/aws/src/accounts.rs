//! The homes service's view of accounts (`camstead_homes::Accounts`): an
//! account's email, read from the auth service's profile in the identity
//! table (`USER#<id>` / `PROFILE`). Read only; a deleted account has none.

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use camstead_homes::Accounts;
use camstead_platform::error::ApiError;

use crate::ddb::{get_bool, get_s, key, sdk_err};

pub struct DdbAccounts {
    client: Client,
    /// The identity table.
    table: String,
}

impl DdbAccounts {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }
}

#[async_trait]
impl Accounts for DdbAccounts {
    async fn email(&self, account_id: &str) -> Result<Option<String>, ApiError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(key(format!("USER#{account_id}"), "PROFILE")))
            .projection_expression("email, deleted")
            .send()
            .await
            .map_err(sdk_err("get account email"))?;
        Ok(out
            .item
            .filter(|it| !get_bool(it, "deleted"))
            .and_then(|it| get_s(&it, "email").map(str::to_string)))
    }
}
