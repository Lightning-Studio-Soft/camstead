//! [`AiStore`] on the hubs table (`cloud/agent-notes/layout.md`):
//!
//! | pk | sk | what |
//! |---|---|---|
//! | `AIHOME#<hubId>` | `SET` | the switch (`doc`) |
//! | `AIHOME#INDEX` | `<hubId>` | homes with AI on (the summary job) |
//! | `AIACCT#<account>` | `HOME#<hubId>` | an account's homes |
//! | `AIEVT#<hubId>` | `<at ms, 15 digits>#<eventId>` | a described event (`doc`, ttl 30 days) |
//! | `AISUM#<hubId>` | `<day>` | a summary (`doc`, ttl 30 days) |
//! | `AIUSE#<account>` | `<UTC day>` | usage counters (numbers, ttl 400 days) |
//! | `AIBATCH` | `<batchId>` | an open summary batch (`doc`, ttl 2 days) |
//!
//! Account deletion (`AiHooks`) deletes `AIHOME#`, `AIACCT#`, `AIEVT#`,
//! `AISUM#` and `AIUSE#` items: the auth Lambda's purge policy names them.

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::types::AttributeValue;
use camstead_aws::ddb::{self, Item};
use camstead_domain::ai::AiLimits;
use camstead_platform::error::ApiError;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::store::{AiEvent, AiStore, Counted, DayUsage, HomeAi, PendingBatch, StoredSummary};

const INDEX_PK: &str = "AIHOME#INDEX";
const BATCH_PK: &str = "AIBATCH";
const USAGE_DAYS: i64 = 400;
/// The usage attributes of busy kinds (ADR 0123 §4).
const BUSY: &str = "busyDescribed";
const BUSY_SPEND: &str = "busyNanoUsd";

pub struct DdbAiStore {
    client: Client,
    table: String,
}

fn home_pk(hub: &str) -> String {
    format!("AIHOME#{hub}")
}
fn acct_pk(account: &str) -> String {
    format!("AIACCT#{account}")
}
fn event_pk(hub: &str) -> String {
    format!("AIEVT#{hub}")
}
fn event_sk(at_ms: i64, id: &str) -> String {
    format!("{:015}#{id}", at_ms.max(0))
}
fn sum_pk(hub: &str) -> String {
    format!("AISUM#{hub}")
}
fn use_pk(account: &str) -> String {
    format!("AIUSE#{account}")
}

fn doc_of<T: DeserializeOwned>(item: &Item) -> Result<T, ApiError> {
    serde_json::from_str(&ddb::req_s(item, "doc")?).map_err(ApiError::internal)
}

impl DdbAiStore {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }

    async fn put_doc<T: Serialize>(
        &self,
        pk: String,
        sk: String,
        doc: &T,
        ttl: Option<i64>,
    ) -> Result<(), ApiError> {
        let mut item = ddb::key(pk, sk);
        item.insert(
            "doc".into(),
            ddb::s(serde_json::to_string(doc).map_err(ApiError::internal)?),
        );
        if let Some(t) = ttl {
            item.insert(ddb::TTL.into(), ddb::n(t));
        }
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .send()
            .await
            .map_err(ddb::sdk_err("ai put"))?;
        Ok(())
    }

    async fn get(&self, pk: String, sk: String) -> Result<Option<Item>, ApiError> {
        Ok(self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(pk, sk)))
            .consistent_read(true)
            .send()
            .await
            .map_err(ddb::sdk_err("ai get"))?
            .item)
    }

    async fn delete(&self, pk: String, sk: String) -> Result<(), ApiError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(pk, sk)))
            .send()
            .await
            .map_err(ddb::sdk_err("ai delete"))?;
        Ok(())
    }

    /// Every item of a partition (sort keys between `from` and `to` when
    /// given), newest first when `reverse`.
    async fn query(
        &self,
        pk: &str,
        range: Option<(String, String)>,
        reverse: bool,
        limit: usize,
    ) -> Result<Vec<Item>, ApiError> {
        let mut out = vec![];
        let mut start = None;
        loop {
            let mut q = self
                .client
                .query()
                .table_name(&self.table)
                .expression_attribute_names("#pk", ddb::PK)
                .expression_attribute_values(":pk", ddb::s(pk))
                .scan_index_forward(!reverse)
                .set_exclusive_start_key(start);
            q = match &range {
                Some((from, to)) => q
                    .key_condition_expression("#pk = :pk AND #sk BETWEEN :a AND :b")
                    .expression_attribute_names("#sk", ddb::SK)
                    .expression_attribute_values(":a", ddb::s(from))
                    .expression_attribute_values(":b", ddb::s(to)),
                None => q.key_condition_expression("#pk = :pk"),
            };
            let r = q.send().await.map_err(ddb::sdk_err("ai query"))?;
            out.extend(r.items.unwrap_or_default());
            start = r.last_evaluated_key;
            if start.is_none() || out.len() >= limit {
                break;
            }
        }
        out.truncate(limit);
        Ok(out)
    }
}

#[async_trait]
impl AiStore for DdbAiStore {
    async fn home(&self, hub_id: &str) -> Result<Option<HomeAi>, ApiError> {
        self.get(home_pk(hub_id), "SET".into())
            .await?
            .map(|i| doc_of(&i))
            .transpose()
    }

    async fn put_home(&self, home: &HomeAi) -> Result<(), ApiError> {
        if let Some(old) = self.home(&home.hub_id).await?
            && old.account != home.account
        {
            self.delete(acct_pk(&old.account), format!("HOME#{}", home.hub_id))
                .await?;
        }
        self.put_doc(home_pk(&home.hub_id), "SET".into(), home, None)
            .await?;
        self.put_doc(
            acct_pk(&home.account),
            format!("HOME#{}", home.hub_id),
            home,
            None,
        )
        .await?;
        if home.enabled {
            self.put_doc(INDEX_PK.into(), home.hub_id.clone(), home, None)
                .await
        } else {
            self.delete(INDEX_PK.into(), home.hub_id.clone()).await
        }
    }

    async fn enabled_homes(&self) -> Result<Vec<HomeAi>, ApiError> {
        let mut out = vec![];
        for i in self.query(INDEX_PK, None, false, usize::MAX).await? {
            if let Some(h) = self.home(ddb::get_s(&i, ddb::SK).unwrap_or("")).await?
                && h.enabled
            {
                out.push(h);
            }
        }
        Ok(out)
    }

    async fn homes_of(&self, account: &str) -> Result<Vec<HomeAi>, ApiError> {
        let mut out = vec![];
        for i in self.query(&acct_pk(account), None, false, 1000).await? {
            let hub = ddb::get_s(&i, ddb::SK)
                .unwrap_or("")
                .trim_start_matches("HOME#");
            if let Some(h) = self.home(hub).await?
                && h.account == account
            {
                out.push(h);
            }
        }
        Ok(out)
    }

    async fn add_event(&self, event: &AiEvent) -> Result<(), ApiError> {
        self.put_doc(
            event_pk(&event.hub_id),
            event_sk(event.at_ms, &event.event_id),
            event,
            Some(event.expires),
        )
        .await
    }

    async fn events(
        &self,
        hub_id: &str,
        from_ms: i64,
        to_ms: i64,
        limit: usize,
    ) -> Result<Vec<AiEvent>, ApiError> {
        if to_ms <= from_ms {
            return Ok(vec![]);
        }
        let range = (event_sk(from_ms, ""), event_sk(to_ms - 1, "~"));
        self.query(&event_pk(hub_id), Some(range), true, limit)
            .await?
            .iter()
            .map(doc_of)
            .collect()
    }

    async fn summary(&self, hub_id: &str, day: &str) -> Result<Option<StoredSummary>, ApiError> {
        self.get(sum_pk(hub_id), day.into())
            .await?
            .map(|i| doc_of(&i))
            .transpose()
    }

    async fn put_summary(&self, s: &StoredSummary) -> Result<(), ApiError> {
        self.put_doc(sum_pk(&s.hub_id), s.day.clone(), s, Some(s.expires))
            .await
    }

    async fn add_usage(
        &self,
        account: &str,
        day: &str,
        d: &DayUsage,
    ) -> Result<DayUsage, ApiError> {
        let ttl = usage_ttl(day)?;
        let fields: [(&str, u64); 10] = [
            ("described", d.described as u64),
            (BUSY, d.busy_described as u64),
            ("questions", d.questions as u64),
            ("summaries", d.summaries as u64),
            ("inputTokens", d.input_tokens),
            ("outputTokens", d.output_tokens),
            ("cacheReadTokens", d.cache_read_tokens),
            ("cacheWriteTokens", d.cache_write_tokens),
            ("nanoUsd", d.nano_usd),
            (BUSY_SPEND, d.busy_nano_usd),
        ];
        let mut expr = String::from("ADD ");
        let mut q = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(use_pk(account), day)));
        for (i, (name, v)) in fields.iter().enumerate() {
            if i > 0 {
                expr.push_str(", ");
            }
            expr.push_str(&format!("#f{i} :v{i}"));
            q = q
                .expression_attribute_names(format!("#f{i}"), *name)
                .expression_attribute_values(format!(":v{i}"), ddb::n(v));
        }
        expr.push_str(" SET #ttl = :ttl");
        let r = q
            .update_expression(expr)
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":ttl", ddb::n(ttl))
            .return_values(aws_sdk_dynamodb::types::ReturnValue::AllNew)
            .send()
            .await
            .map_err(ddb::sdk_err("ai usage"))?;
        Ok(usage_of(&r.attributes.unwrap_or_default()))
    }

    async fn usage(&self, account: &str, day: &str) -> Result<DayUsage, ApiError> {
        Ok(self
            .get(use_pk(account), day.into())
            .await?
            .map(|i| usage_of(&i))
            .unwrap_or_default())
    }

    async fn reserve(
        &self,
        account: &str,
        day: &str,
        what: Counted,
        limits: &AiLimits,
    ) -> Result<Option<DayUsage>, ApiError> {
        let cap = match what {
            Counted::Described { .. } => limits.descriptions,
            Counted::Question => limits.questions,
        };
        // `DayUsage::allows`, as a condition on the row.
        let mut update = String::from("ADD #c :one");
        let mut condition = String::from(
            "(attribute_not_exists(#c) OR #c < :cap) \
             AND (attribute_not_exists(#s) OR #s < :spend)",
        );
        let mut q = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(use_pk(account), day)))
            .expression_attribute_names("#c", what.field())
            .expression_attribute_names("#s", "nanoUsd")
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":one", ddb::n(1))
            .expression_attribute_values(":cap", ddb::n(cap))
            .expression_attribute_values(":spend", ddb::n(limits.spend_nano_usd))
            .expression_attribute_values(":ttl", ddb::n(usage_ttl(day)?));
        if what.busy() {
            update.push_str(", #b :one");
            condition.push_str(
                " AND (attribute_not_exists(#b) OR #b < :bcap) \
                 AND (attribute_not_exists(#bs) OR #bs < :bspend)",
            );
            q = q
                .expression_attribute_names("#b", BUSY)
                .expression_attribute_names("#bs", BUSY_SPEND)
                .expression_attribute_values(":bcap", ddb::n(limits.busy_descriptions()))
                .expression_attribute_values(":bspend", ddb::n(limits.busy_spend()));
        }
        update.push_str(" SET #ttl = :ttl");
        let r = q
            .update_expression(update)
            .condition_expression(condition)
            .return_values(aws_sdk_dynamodb::types::ReturnValue::AllNew)
            .send()
            .await;
        match r {
            Ok(r) => Ok(Some(usage_of(&r.attributes.unwrap_or_default()))),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(None),
            Err(e) => Err(ddb::sdk_err("ai reserve")(e)),
        }
    }

    async fn release(&self, account: &str, day: &str, what: Counted) -> Result<(), ApiError> {
        let (mut update, mut condition) = ("ADD #c :minus", "#c > :zero");
        let mut q = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(use_pk(account), day)))
            .expression_attribute_names("#c", what.field())
            .expression_attribute_values(":minus", ddb::n(-1))
            .expression_attribute_values(":zero", ddb::n(0));
        if what.busy() {
            update = "ADD #c :minus, #b :minus";
            condition = "#c > :zero AND #b > :zero";
            q = q.expression_attribute_names("#b", BUSY);
        }
        let r = q
            .update_expression(update)
            .condition_expression(condition)
            .send()
            .await;
        match r {
            Ok(_) => Ok(()),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(()),
            Err(e) => Err(ddb::sdk_err("ai release")(e)),
        }
    }

    async fn put_batch(&self, b: &PendingBatch) -> Result<(), ApiError> {
        let ttl = b.created_ms / 1000 + 2 * 86_400;
        self.put_doc(BATCH_PK.into(), b.id.clone(), b, Some(ttl))
            .await
    }

    async fn batches(&self) -> Result<Vec<PendingBatch>, ApiError> {
        self.query(BATCH_PK, None, false, 1000)
            .await?
            .iter()
            .map(doc_of)
            .collect()
    }

    async fn delete_batch(&self, id: &str) -> Result<(), ApiError> {
        self.delete(BATCH_PK.into(), id.into()).await
    }

    async fn purge_account(&self, account: &str) -> Result<(), ApiError> {
        for h in self.homes_of(account).await? {
            ddb::delete_partition(&self.client, &self.table, &event_pk(&h.hub_id)).await?;
            ddb::delete_partition(&self.client, &self.table, &sum_pk(&h.hub_id)).await?;
            self.delete(INDEX_PK.into(), h.hub_id.clone()).await?;
            self.delete(home_pk(&h.hub_id), "SET".into()).await?;
        }
        ddb::delete_partition(&self.client, &self.table, &acct_pk(account)).await?;
        ddb::delete_partition(&self.client, &self.table, &use_pk(account)).await?;
        Ok(())
    }
}

/// When a usage day may go: from the day counted, so no clock is read
/// here (AGENTS.md rule 8).
fn usage_ttl(day: &str) -> Result<i64, ApiError> {
    let day_start = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_err(|_| ApiError::bad_request("bad usage day"))?
        .and_hms_opt(0, 0, 0)
        .map(|t| t.and_utc().timestamp())
        .unwrap_or_default();
    Ok(day_start + (USAGE_DAYS + 1) * 86_400)
}

fn usage_of(i: &std::collections::HashMap<String, AttributeValue>) -> DayUsage {
    DayUsage {
        described: ddb::get_n(i, "described").unwrap_or(0),
        busy_described: ddb::get_n(i, BUSY).unwrap_or(0),
        questions: ddb::get_n(i, "questions").unwrap_or(0),
        summaries: ddb::get_n(i, "summaries").unwrap_or(0),
        input_tokens: ddb::get_n(i, "inputTokens").unwrap_or(0),
        output_tokens: ddb::get_n(i, "outputTokens").unwrap_or(0),
        cache_read_tokens: ddb::get_n(i, "cacheReadTokens").unwrap_or(0),
        cache_write_tokens: ddb::get_n(i, "cacheWriteTokens").unwrap_or(0),
        nano_usd: ddb::get_n(i, "nanoUsd").unwrap_or(0),
        busy_nano_usd: ddb::get_n(i, BUSY_SPEND).unwrap_or(0),
    }
}
