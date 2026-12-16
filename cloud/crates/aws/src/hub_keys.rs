//! Hub keys in DynamoDB (Camstead cloud and its local server, on DynamoDB
//! Local), for the rendezvous' [`HubKeys`] trait. Moved from
//! `camstead_rendezvous::hub_keys` (ADR 0025).
//!
//! Table `camstead-hubs-{env}`: pk `HUB#<hubId>`, sk `KEY`; attributes
//! `hubId`, `publicKey` (unpadded base64url), `createdAt`, `lastSeenAt`.
//! Keys never change: a hub that loses its key needs a new hub id.

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use camstead_platform::clock::rfc3339;
use camstead_platform::error::ApiError;
use camstead_rendezvous::{HubKeys, KeyCheck};

use crate::ddb;

pub fn hub_pk(hub_id: &str) -> String {
    format!("HUB#{hub_id}")
}

pub const KEY_SK: &str = "KEY";

#[derive(Clone)]
pub struct DdbHubKeys {
    client: Client,
    table: String,
}

impl DdbHubKeys {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }
}

fn time(secs: i64) -> String {
    chrono::DateTime::from_timestamp(secs, 0)
        .map(rfc3339)
        .unwrap_or_default()
}

#[async_trait]
impl HubKeys for DdbHubKeys {
    async fn register_or_check(
        &self,
        hub_id: &str,
        public_key: &str,
        now_secs: i64,
    ) -> Result<KeyCheck, ApiError> {
        let mut item = ddb::key(hub_pk(hub_id), KEY_SK);
        item.insert("hubId".into(), ddb::s(hub_id));
        item.insert("publicKey".into(), ddb::s(public_key));
        item.insert("createdAt".into(), ddb::s(time(now_secs)));
        item.insert("lastSeenAt".into(), ddb::s(time(now_secs)));
        let put = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .condition_expression("attribute_not_exists(pk)")
            .send()
            .await;
        match put {
            Ok(_) => return Ok(KeyCheck::Registered),
            Err(e) if ddb::is_conditional_failure(&e) => {}
            Err(e) => return Err(ApiError::internal(format!("register hub key: {e:?}"))),
        }
        let Some(stored) = self.get(hub_id).await? else {
            // Deleted between the two calls: treat as a conflict, the hub retries.
            return Ok(KeyCheck::Mismatch);
        };
        if !camstead_platform::ids::ct_eq(&stored, public_key) {
            return Ok(KeyCheck::Mismatch);
        }
        // Best effort: when the hub was last seen (ops, never auth).
        let _ = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(hub_pk(hub_id), KEY_SK)))
            .update_expression("SET lastSeenAt = :t")
            .expression_attribute_values(":t", ddb::s(time(now_secs)))
            .send()
            .await;
        Ok(KeyCheck::Matches)
    }

    async fn get(&self, hub_id: &str) -> Result<Option<String>, ApiError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(hub_pk(hub_id), KEY_SK)))
            .consistent_read(true)
            .send()
            .await
            .map_err(ddb::sdk_err("get hub key"))?;
        Ok(out
            .item
            .as_ref()
            .and_then(|i| ddb::get_s(i, "publicKey"))
            .map(str::to_string))
    }
}
