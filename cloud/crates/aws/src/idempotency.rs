//! Idempotent replies in DynamoDB, for
//! [`camstead_platform::idempotency::Idempotency`]. Moved from the platform
//! crate (ADR 0025). Items: `pk = IDEM#<scope>#<user>#<requestId>`,
//! `sk = IDEM`, `body` (JSON) and a `ttl` 7 days on.
//!
//! Money-moving handlers should include [`DdbReplies::put_request`] in the
//! same `TransactWriteItems` as the balance change, so the stored response
//! and the effect commit together. Read with `Idempotency::get` first and
//! return the stored response on a hit.

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::types::{Put, TransactWriteItem};
use camstead_platform::error::ApiError;
use camstead_platform::idempotency::{IDEMPOTENCY_TTL_SECS, Idempotency, Replies};
use serde::Serialize;

use crate::ddb::{self, Item};

pub struct DdbReplies {
    client: Client,
    table: String,
}

impl DdbReplies {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }

    /// The stored-response item, for inclusion in a transaction. Conditioned
    /// on not existing, so a concurrent duplicate cancels the whole
    /// transaction.
    pub fn put_request<T: Serialize>(
        &self,
        scope: &str,
        user_id: &str,
        request_id: &str,
        body: &T,
        now_secs: i64,
    ) -> Result<TransactWriteItem, ApiError> {
        let mut item: Item = ddb::key(Idempotency::key(scope, user_id, request_id), "IDEM");
        item.insert(
            "body".into(),
            ddb::s(serde_json::to_string(body).map_err(ApiError::internal)?),
        );
        item.insert(ddb::TTL.into(), ddb::n(now_secs + IDEMPOTENCY_TTL_SECS));
        let put = Put::builder()
            .table_name(&self.table)
            .set_item(Some(item))
            .condition_expression("attribute_not_exists(pk)")
            .build()
            .map_err(ApiError::internal)?;
        Ok(TransactWriteItem::builder().put(put).build())
    }
}

#[async_trait]
impl Replies for DdbReplies {
    async fn get(&self, key: &str) -> Result<Option<String>, ApiError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(key, "IDEM")))
            .consistent_read(true)
            .send()
            .await
            .map_err(ddb::sdk_err("get idempotency"))?;
        let Some(item) = out.item else {
            return Ok(None);
        };
        ddb::req_s(&item, "body").map(Some)
    }

    async fn put(
        &self,
        key: &str,
        body: String,
        expires_at: i64,
        _now_secs: i64,
    ) -> Result<(), ApiError> {
        let mut item: Item = ddb::key(key, "IDEM");
        item.insert("body".into(), ddb::s(body));
        item.insert(ddb::TTL.into(), ddb::n(expires_at));
        match self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .condition_expression("attribute_not_exists(pk)")
            .send()
            .await
        {
            Ok(_) => Ok(()),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(()),
            Err(e) => Err(ApiError::internal(format!("store idempotency: {e:?}"))),
        }
    }
}
