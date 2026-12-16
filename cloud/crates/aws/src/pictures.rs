//! Alert pictures in DynamoDB, for the relay's [`PictureStore`] trait.
//! Moved from `camstead_relay::pictures` (ADR 0025).
//!
//! On the hubs table: `pk = PIC#<id>`, `sk = P`, `hub`, `picture` (sealed,
//! base64url) and the table's `ttl` (the expiry).

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::types::AttributeValue;
use camstead_platform::error::ApiError;
use camstead_relay::pictures::{PictureStore, Put, StoredPicture, TTL_SECS};

use crate::ddb::{get_n, get_s, is_conditional_failure, key, n, s, sdk_err};

pub struct DdbPictures {
    client: Client,
    table: String,
}

impl DdbPictures {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }
}

fn pk(id: &str) -> String {
    format!("PIC#{id}")
}

#[async_trait]
impl PictureStore for DdbPictures {
    async fn put(&self, id: &str, picture: &StoredPicture) -> Result<Put, ApiError> {
        let now = picture.expires_at - TTL_SECS;
        let mut item = key(pk(id), "P");
        item.insert("hub".into(), s(&picture.hub_id));
        item.insert("picture".into(), s(&picture.picture));
        item.insert("ttl".into(), n(picture.expires_at));
        // New, or expired (the table's TTL deletes late).
        let sent = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .condition_expression("attribute_not_exists(pk) OR #ttl <= :now")
            .expression_attribute_names("#ttl", "ttl")
            .expression_attribute_values(":now", AttributeValue::N(now.to_string()))
            .send()
            .await;
        match sent {
            Ok(_) => Ok(Put::Stored),
            Err(e) if is_conditional_failure(&e) => Ok(match self.get(id, now).await? {
                Some(old) if old.hub_id == picture.hub_id => Put::Again,
                _ => Put::Taken,
            }),
            Err(e) => Err(sdk_err("put picture")(e)),
        }
    }

    async fn get(&self, id: &str, now: i64) -> Result<Option<StoredPicture>, ApiError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(key(pk(id), "P")))
            .consistent_read(true)
            .send()
            .await
            .map_err(sdk_err("get picture"))?;
        let Some(item) = out.item else {
            return Ok(None);
        };
        let expires_at: i64 = get_n(&item, "ttl").unwrap_or(0);
        if expires_at <= now {
            return Ok(None);
        }
        Ok(Some(StoredPicture {
            hub_id: get_s(&item, "hub").unwrap_or_default().to_string(),
            picture: get_s(&item, "picture").unwrap_or_default().to_string(),
            expires_at,
        }))
    }
}
