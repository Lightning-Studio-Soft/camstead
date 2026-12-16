//! Rate-limit counters on DynamoDB atomic counters, for
//! [`camstead_platform::rate_limit::RateLimiter`]. Moved from the platform
//! crate (ADR 0025). Items: `pk = RL#<scope>#<key>#<window>`, `sk = RL`,
//! `count`, and a `ttl` an hour after the window ends.

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::types::ReturnValue;
use camstead_platform::error::ApiError;
use camstead_platform::rate_limit::Counters;

use crate::ddb;

pub struct DdbCounters {
    client: Client,
    table: String,
}

impl DdbCounters {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }
}

#[async_trait]
impl Counters for DdbCounters {
    async fn add(
        &self,
        key: &str,
        n: u32,
        window_end: i64,
        _now_secs: i64,
    ) -> Result<u32, ApiError> {
        let out = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(key, "RL")))
            .update_expression("ADD #c :n SET #ttl = if_not_exists(#ttl, :ttl)")
            .expression_attribute_names("#c", "count")
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":n", ddb::n(n))
            .expression_attribute_values(":ttl", ddb::n(window_end + 3600))
            .return_values(ReturnValue::UpdatedNew)
            .send()
            .await
            .map_err(ddb::sdk_err("rate limit"))?;
        Ok(out
            .attributes()
            .and_then(|a| ddb::get_n(a, "count"))
            .unwrap_or(0))
    }
}
