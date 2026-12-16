//! Camera alert channels in DynamoDB, for the relay's [`AlertChannels`]
//! trait. Moved from `camstead_relay::alert_store` (ADR 0025).
//!
//! On the hubs table: `pk = ALERT#<id>`, `sk = CH`, the record as JSON in
//! `doc`, with `ttl` (its `expiresAt`, moved on as it's used); and
//! `pk = ALERT#HUB#<hubId>`, `sk = <id>`, the hub's channels (same `ttl`).
//! Only hashes of the camera's secret and of the management key are
//! kept.

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::types::ReturnValue;
use camstead_platform::error::ApiError;
use camstead_relay::alert_store::{AlertChannel, AlertChannels};

use crate::ddb::{TTL, get_n, get_s, is_conditional_failure, key, n, req_s, s, sdk_err};

pub struct DdbAlertChannels {
    client: Client,
    table: String,
}

impl DdbAlertChannels {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }
}

fn hub_pk(hub: &str) -> String {
    format!("ALERT#HUB#{hub}")
}

fn pk(id: &str) -> String {
    format!("ALERT#{id}")
}

#[async_trait]
impl AlertChannels for DdbAlertChannels {
    async fn get(&self, id: &str) -> Result<Option<AlertChannel>, ApiError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(key(pk(id), "CH")))
            .consistent_read(true)
            .send()
            .await
            .map_err(sdk_err("get alert channel"))?;
        let Some(item) = out.item else {
            return Ok(None);
        };
        let doc = req_s(&item, "doc")?;
        let mut channel: AlertChannel = serde_json::from_str(&doc)
            .map_err(|e| ApiError::internal(format!("alert channel {id}: {e}")))?;
        channel.expires_at = get_n(&item, TTL).unwrap_or(0);
        Ok(Some(channel))
    }

    async fn put(&self, channel: &AlertChannel) -> Result<(), ApiError> {
        let doc = serde_json::to_string(channel).map_err(ApiError::internal)?;
        let ttl = n(channel.expires_at);
        let mut item = key(pk(&channel.id), "CH");
        item.insert("doc".into(), s(doc));
        item.insert(TTL.into(), ttl.clone());
        let mut index = key(hub_pk(&channel.hub_id), &channel.id);
        index.insert(TTL.into(), ttl);
        for it in [index, item] {
            self.client
                .put_item()
                .table_name(&self.table)
                .set_item(Some(it))
                .send()
                .await
                .map_err(sdk_err("put alert channel"))?;
        }
        Ok(())
    }

    async fn delete(&self, id: &str) -> Result<(), ApiError> {
        let gone = self
            .client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(key(pk(id), "CH")))
            .return_values(ReturnValue::AllOld)
            .send()
            .await
            .map_err(sdk_err("delete alert channel"))?;
        let hub = gone
            .attributes()
            .and_then(|it| get_s(it, "doc"))
            .and_then(|doc| serde_json::from_str::<AlertChannel>(doc).ok())
            .map(|c| c.hub_id);
        if let Some(hub) = hub {
            self.client
                .delete_item()
                .table_name(&self.table)
                .set_key(Some(key(hub_pk(&hub), id)))
                .send()
                .await
                .map_err(sdk_err("delete alert channel index"))?;
        }
        Ok(())
    }

    async fn keep(&self, id: &str, expires_at: i64) -> Result<(), ApiError> {
        let out = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(key(pk(id), "CH")))
            .update_expression("SET #ttl = :t")
            .condition_expression("attribute_exists(pk)")
            .expression_attribute_names("#ttl", TTL)
            .expression_attribute_values(":t", n(expires_at))
            .return_values(ReturnValue::AllNew)
            .send()
            .await;
        let item = match out {
            Ok(o) => o.attributes,
            // Closed meanwhile.
            Err(e) if is_conditional_failure(&e) => return Ok(()),
            Err(e) => return Err(sdk_err("keep alert channel")(e)),
        };
        let hub = item
            .as_ref()
            .and_then(|it| get_s(it, "doc"))
            .and_then(|doc| serde_json::from_str::<AlertChannel>(doc).ok())
            .map(|c| c.hub_id);
        if let Some(hub) = hub {
            let mut index = key(hub_pk(&hub), id);
            index.insert(TTL.into(), n(expires_at));
            self.client
                .put_item()
                .table_name(&self.table)
                .set_item(Some(index))
                .send()
                .await
                .map_err(sdk_err("keep alert channel index"))?;
        }
        Ok(())
    }

    async fn of_hub(&self, hub_id: &str) -> Result<Vec<String>, ApiError> {
        let mut out = Vec::new();
        let mut start = None;
        loop {
            let page = self
                .client
                .query()
                .table_name(&self.table)
                .key_condition_expression("pk = :pk")
                .expression_attribute_values(":pk", s(hub_pk(hub_id)))
                .set_exclusive_start_key(start)
                .send()
                .await
                .map_err(sdk_err("list alert channels"))?;
            out.extend(
                page.items()
                    .iter()
                    .filter_map(|it| get_s(it, "sk").map(str::to_string)),
            );
            match page.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => return Ok(out),
            }
        }
    }
}
