//! DynamoDB helpers: client construction (AWS or DynamoDB Local), attribute
//! accessors, transaction-cancellation parsing and table definitions (used
//! to create tables locally; `template.yaml` mirrors them).

use std::collections::HashMap;

use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::error::SdkError;
use aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError;
use aws_sdk_dynamodb::types::{
    AttributeDefinition, AttributeValue, BillingMode, GlobalSecondaryIndex, KeySchemaElement,
    KeyType, Projection, ProjectionType, ScalarAttributeType, TimeToLiveSpecification,
};

use crate::config::Tables;
use camstead_platform::error::ApiError;

pub type Item = HashMap<String, AttributeValue>;

/// Primary key attribute names used by every table.
pub const PK: &str = "pk";
pub const SK: &str = "sk";
/// Secondary index (identity: sessions per user).
pub const GSI1: &str = "gsi1";
pub const GSI1_PK: &str = "gsi1pk";
pub const GSI1_SK: &str = "gsi1sk";
/// TTL attribute (epoch seconds).
pub const TTL: &str = "ttl";

/// A client for AWS, or for DynamoDB Local when `endpoint` is given.
pub async fn client(endpoint: Option<&str>) -> Client {
    match endpoint {
        Some(url) => {
            let creds =
                aws_sdk_dynamodb::config::Credentials::new("local", "local", None, None, "local");
            let conf = aws_sdk_dynamodb::Config::builder()
                .behavior_version(aws_sdk_dynamodb::config::BehaviorVersion::latest())
                .region(aws_sdk_dynamodb::config::Region::new("us-east-1"))
                .credentials_provider(creds)
                .endpoint_url(url)
                .build();
            Client::from_conf(conf)
        }
        None => Client::new(&crate::config::aws_config().await),
    }
}

// ---- attribute helpers -------------------------------------------------

pub fn s(v: impl Into<String>) -> AttributeValue {
    AttributeValue::S(v.into())
}

pub fn n(v: impl ToString) -> AttributeValue {
    AttributeValue::N(v.to_string())
}

pub fn b(v: bool) -> AttributeValue {
    AttributeValue::Bool(v)
}

pub fn ss(values: &[String]) -> AttributeValue {
    AttributeValue::L(
        values
            .iter()
            .map(|v| AttributeValue::S(v.clone()))
            .collect(),
    )
}

/// `{pk, sk}` key map.
pub fn key(pk: impl Into<String>, sk: impl Into<String>) -> Item {
    HashMap::from([(PK.to_string(), s(pk)), (SK.to_string(), s(sk))])
}

pub fn get_s<'a>(item: &'a Item, name: &str) -> Option<&'a str> {
    item.get(name)
        .and_then(|v| v.as_s().ok())
        .map(String::as_str)
}

pub fn req_s(item: &Item, name: &str) -> Result<String, ApiError> {
    get_s(item, name)
        .map(str::to_string)
        .ok_or_else(|| ApiError::internal(format!("item missing {name}")))
}

pub fn get_n<T: std::str::FromStr>(item: &Item, name: &str) -> Option<T> {
    item.get(name)
        .and_then(|v| v.as_n().ok())
        .and_then(|v| v.parse().ok())
}

pub fn get_bool(item: &Item, name: &str) -> bool {
    item.get(name)
        .and_then(|v| v.as_bool().ok())
        .copied()
        .unwrap_or(false)
}

/// A bool attribute, or `default` when the attribute is missing (older items).
pub fn get_bool_or(item: &Item, name: &str, default: bool) -> bool {
    item.get(name)
        .and_then(|v| v.as_bool().ok())
        .copied()
        .unwrap_or(default)
}

pub fn get_list_s(item: &Item, name: &str) -> Vec<String> {
    item.get(name)
        .and_then(|v| v.as_l().ok())
        .map(|l| l.iter().filter_map(|v| v.as_s().ok().cloned()).collect())
        .unwrap_or_default()
}

// ---- errors ------------------------------------------------------------

/// Maps any SDK error to a logged 500.
pub fn sdk_err<E: std::fmt::Debug>(op: &str) -> impl FnOnce(E) -> ApiError + '_ {
    move |e| ApiError::internal(format!("dynamodb {op}: {e:?}"))
}

/// True if a single-item write failed on its condition.
pub fn is_conditional_failure<E, R>(err: &SdkError<E, R>) -> bool
where
    E: aws_sdk_dynamodb::error::ProvideErrorMetadata,
{
    err.as_service_error().and_then(|e| e.code()) == Some("ConditionalCheckFailedException")
}

/// Per-item cancellation reason codes of a cancelled transaction
/// (`Some("ConditionalCheckFailed")`, `Some("None")`, …), or `None` if the
/// error isn't a cancellation.
pub fn cancellation_reasons<R>(
    err: &SdkError<TransactWriteItemsError, R>,
) -> Option<Vec<Option<String>>> {
    match err.as_service_error() {
        Some(TransactWriteItemsError::TransactionCanceledException(e)) => Some(
            e.cancellation_reasons()
                .iter()
                .map(|r| r.code().map(str::to_string))
                .collect(),
        ),
        _ => None,
    }
}

/// True for transient transaction failures worth retrying.
pub fn is_transaction_conflict<R>(err: &SdkError<TransactWriteItemsError, R>) -> bool {
    match err.as_service_error() {
        Some(TransactWriteItemsError::TransactionInProgressException(_)) => true,
        Some(TransactWriteItemsError::TransactionCanceledException(e)) => e
            .cancellation_reasons()
            .iter()
            .any(|r| r.code() == Some("TransactionConflict")),
        _ => false,
    }
}

// ---- table definitions ---------------------------------------------------

/// Shape of one table (for local creation and tests).
#[derive(Debug, Clone)]
pub struct TableSpec {
    pub name: String,
    pub gsi1: bool,
    pub ttl: bool,
}

pub fn table_specs(tables: &Tables) -> Vec<TableSpec> {
    vec![
        TableSpec {
            name: tables.identity.clone(),
            gsi1: true,
            ttl: true,
        },
        TableSpec {
            name: tables.hubs.clone(),
            gsi1: false,
            ttl: true,
        },
        TableSpec {
            name: tables.connections.clone(),
            gsi1: false,
            ttl: true,
        },
        TableSpec {
            name: tables.commerce.clone(),
            gsi1: false,
            ttl: true,
        },
    ]
}

fn attr(name: &str) -> Result<AttributeDefinition, ApiError> {
    AttributeDefinition::builder()
        .attribute_name(name)
        .attribute_type(ScalarAttributeType::S)
        .build()
        .map_err(ApiError::internal)
}

fn key_el(name: &str, kt: KeyType) -> Result<KeySchemaElement, ApiError> {
    KeySchemaElement::builder()
        .attribute_name(name)
        .key_type(kt)
        .build()
        .map_err(ApiError::internal)
}

/// Creates any missing tables (DynamoDB Local).
pub async fn ensure_tables(client: &Client, tables: &Tables) -> Result<(), ApiError> {
    let existing = client
        .list_tables()
        .send()
        .await
        .map_err(sdk_err("list_tables"))?;
    let existing: Vec<String> = existing.table_names().to_vec();
    for spec in table_specs(tables) {
        if existing.contains(&spec.name) {
            continue;
        }
        let mut req = client
            .create_table()
            .table_name(&spec.name)
            .billing_mode(BillingMode::PayPerRequest)
            .attribute_definitions(attr(PK)?)
            .attribute_definitions(attr(SK)?)
            .key_schema(key_el(PK, KeyType::Hash)?)
            .key_schema(key_el(SK, KeyType::Range)?);
        if spec.gsi1 {
            req = req
                .attribute_definitions(attr(GSI1_PK)?)
                .attribute_definitions(attr(GSI1_SK)?)
                .global_secondary_indexes(
                    GlobalSecondaryIndex::builder()
                        .index_name(GSI1)
                        .key_schema(key_el(GSI1_PK, KeyType::Hash)?)
                        .key_schema(key_el(GSI1_SK, KeyType::Range)?)
                        .projection(
                            Projection::builder()
                                .projection_type(ProjectionType::All)
                                .build(),
                        )
                        .build()
                        .map_err(ApiError::internal)?,
                );
        }
        match req.send().await {
            Ok(_) => {}
            Err(e)
                if e.as_service_error()
                    .is_some_and(|se| se.is_resource_in_use_exception()) => {}
            Err(e) => {
                return Err(ApiError::internal(format!(
                    "create_table {}: {e:?}",
                    spec.name
                )));
            }
        }
        if spec.ttl {
            // DynamoDB Local accepts but doesn't enforce TTL; fine for tests.
            let _ = client
                .update_time_to_live()
                .table_name(&spec.name)
                .time_to_live_specification(
                    TimeToLiveSpecification::builder()
                        .attribute_name(TTL)
                        .enabled(true)
                        .build()
                        .map_err(ApiError::internal)?,
                )
                .send()
                .await;
        }
    }
    Ok(())
}

/// Deletes tables (test cleanup).
pub async fn drop_tables(client: &Client, tables: &Tables) {
    for name in tables.all() {
        let _ = client.delete_table().table_name(name).send().await;
    }
}

/// Deletes every item under a partition key (account purge).
pub async fn delete_partition(client: &Client, table: &str, pk: &str) -> Result<usize, ApiError> {
    let mut deleted = 0;
    let mut start: Option<Item> = None;
    loop {
        let out = client
            .query()
            .table_name(table)
            .key_condition_expression("#pk = :pk")
            .expression_attribute_names("#pk", PK)
            .expression_attribute_values(":pk", s(pk))
            .projection_expression("#pk, sk")
            .set_exclusive_start_key(start.take())
            .send()
            .await
            .map_err(sdk_err("query"))?;
        for item in out.items() {
            let sk = req_s(item, SK)?;
            client
                .delete_item()
                .table_name(table)
                .set_key(Some(key(pk, sk)))
                .send()
                .await
                .map_err(sdk_err("delete_item"))?;
            deleted += 1;
        }
        match out.last_evaluated_key() {
            Some(k) if !k.is_empty() => start = Some(k.clone()),
            _ => break,
        }
    }
    Ok(deleted)
}

#[cfg(feature = "test-util")]
pub mod testing {
    //! Isolated table sets for integration tests against DynamoDB Local.
    use super::*;

    /// `DYNAMODB_ENDPOINT` (default `http://localhost:8000`).
    pub fn endpoint() -> String {
        std::env::var("DYNAMODB_ENDPOINT").unwrap_or_else(|_| "http://localhost:8000".into())
    }

    /// Fresh uniquely-named tables; call `drop_tables` when done.
    pub async fn isolated_tables() -> (Client, Tables) {
        let client = client(Some(&endpoint())).await;
        let tables = Tables::with_suffix(&format!(
            "it-{}",
            camstead_platform::ids::new_ulid().to_lowercase()
        ));
        ensure_tables(&client, &tables)
            .await
            .expect("create DynamoDB Local tables (is `make ddb-local` running?)");
        (client, tables)
    }
}
