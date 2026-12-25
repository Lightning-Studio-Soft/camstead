//! The homes service's store in DynamoDB (`camstead_homes::HomeStore`,
//! `contracts/homes.md`), on the hubs table. Records are JSON in `doc`;
//! what conditions read is beside it.
//!
//! | pk | sk | |
//! |---|---|---|
//! | `HUB#<hubId>` | `OWNER` | the link (`doc`, `account`) |
//! | `ACCT#<account>` | `HOME#<hubId>` | the link again, to list an account's homes |
//! | `HUB#<hubId>` | `MEMBER#<account>` | an account that belongs to the hub (`doc`) |
//! | `ACCT#<account>` | `MEMBER#<hubId>` | the member again, to list an account's homes |
//! | `LINKJTI#<jti>` | `JTI` | a spent link ticket, `ttl` |
//! | `CLAIM#<hash>` | `CLAIM` | the claim (`doc`, `account`) |
//! | `ACCT#<account>` | `CLAIM#<hash>` | the claim again |
//! | `JOIN#<id>` | `JOIN` | a join request, `ttl` a week after it expires |
//! | `ACCT#<account>` | `JOIN#<id>` | the request again, for its owner and its asker |
//! | `HUB#<hubId>` | `BACKUP` | the backup (`doc` without the bytes, `sealed`, `account`, `stamp`) |
//! | `ACCT#<account>` | `BACKUP#<hubId>` | its `doc` again |
//! | `BACKUP#INDEX` | `<hubId>` | its `doc` again, to list every backup (the daily sweep) |
//! | `SET#<account>` | `SETTINGS` | synced settings (`doc`, `revision`) |
//! | `HISTBIND#<stream>` | `HUB` | the hub a history stream belongs to, `ttl` 90 days after the last upload |
//! | `HUB#<hubId>` | `STREAM#<stream>` | the binding again, to find a hub's streams (same `ttl`) |
//! | `HIST#PURGE` | `<stream>` | a deleted account's stream, for the hourly purge pass |
//! | `HIST#<stream>` | `<ms, 15 digits>#<id>` | a sealed alert (`id`, `at`, `sealed`, `ttl`) |
//!
//! Every pair is written in one transaction, so an index never points at
//! something gone (or misses something there).

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::types::{
    AttributeValue, Delete, DeleteRequest, Put, TransactWriteItem, Update, WriteRequest,
};
use camstead_homes::store::{
    BackupRecord, Claim, HistoryPurge, HistoryRecord, HomeStore, JoinRecord, Link, Member,
    SettingsRecord,
};
use camstead_platform::error::ApiError;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::ddb::{
    Item, cancellation_reasons, get_n, get_s, is_conditional_failure, key, n, req_s, s, sdk_err,
};

pub struct DdbHomes {
    client: Client,
    table: String,
}

impl DdbHomes {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }

    fn put(&self, item: Item) -> Result<Put, ApiError> {
        Put::builder()
            .table_name(&self.table)
            .set_item(Some(item))
            .build()
            .map_err(ApiError::internal)
    }

    fn delete(&self, pk: String, sk: String) -> Result<Delete, ApiError> {
        Delete::builder()
            .table_name(&self.table)
            .set_key(Some(key(pk, sk)))
            .build()
            .map_err(ApiError::internal)
    }

    /// Runs a transaction; `Ok(false)` when a condition failed.
    async fn transact(&self, items: Vec<TransactWriteItem>, op: &str) -> Result<bool, ApiError> {
        match self
            .client
            .transact_write_items()
            .set_transact_items(Some(items))
            .send()
            .await
        {
            Ok(_) => Ok(true),
            Err(e)
                if cancellation_reasons(&e).is_some_and(|r| {
                    r.iter()
                        .any(|c| c.as_deref() == Some("ConditionalCheckFailed"))
                }) =>
            {
                Ok(false)
            }
            Err(e) => Err(sdk_err(op)(e)),
        }
    }

    async fn get(&self, pk: String, sk: &str) -> Result<Option<Item>, ApiError> {
        Ok(self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(key(pk, sk)))
            .consistent_read(true)
            .send()
            .await
            .map_err(sdk_err("get homes item"))?
            .item)
    }

    /// At most 25 writes; what DynamoDB leaves is tried again a few times.
    async fn batch_write(&self, mut requests: Vec<WriteRequest>, op: &str) -> Result<(), ApiError> {
        for _ in 0..5 {
            if requests.is_empty() {
                return Ok(());
            }
            let out = self
                .client
                .batch_write_item()
                .request_items(&self.table, requests)
                .send()
                .await
                .map_err(sdk_err(op))?;
            requests = out
                .unprocessed_items()
                .and_then(|m| m.get(&self.table))
                .cloned()
                .unwrap_or_default();
        }
        if requests.is_empty() {
            return Ok(());
        }
        Err(ApiError::internal(format!("{op}: unprocessed items")))
    }

    /// The deletions of a backup's two list entries.
    fn backup_lists(&self, b: &BackupRecord) -> Result<[TransactWriteItem; 2], ApiError> {
        Ok([
            delete_item(self.delete(acct_pk(&b.account_id), format!("BACKUP#{}", b.hub_id))?),
            delete_item(self.delete(BACKUPS_PK.into(), b.hub_id.clone())?),
        ])
    }

    /// Every item under `pk` whose sort key starts with `prefix` (all of
    /// them when it's empty).
    async fn query_prefix(&self, pk: String, prefix: &str) -> Result<Vec<Item>, ApiError> {
        let mut out = Vec::new();
        let mut start: Option<Item> = None;
        loop {
            let q = self.client.query().table_name(&self.table);
            let q = if prefix.is_empty() {
                q.key_condition_expression("pk = :pk")
            } else {
                q.key_condition_expression("pk = :pk AND begins_with(sk, :p)")
                    .expression_attribute_values(":p", s(prefix))
            };
            let page = q
                .expression_attribute_values(":pk", s(&pk))
                .consistent_read(true)
                .set_exclusive_start_key(start.take())
                .send()
                .await
                .map_err(sdk_err("query homes"))?;
            out.extend(page.items().iter().cloned());
            match page.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => break,
            }
        }
        Ok(out)
    }
}

fn doc<T: Serialize>(v: &T) -> Result<AttributeValue, ApiError> {
    Ok(s(serde_json::to_string(v).map_err(ApiError::internal)?))
}

fn read<T: DeserializeOwned>(item: &Item) -> Result<T, ApiError> {
    serde_json::from_str(&req_s(item, "doc")?)
        .map_err(|e| ApiError::internal(format!("homes item: {e}")))
}

fn item(pk: String, sk: impl Into<String>, attrs: Vec<(&str, AttributeValue)>) -> Item {
    let mut it = key(pk, sk);
    for (k, v) in attrs {
        it.insert(k.to_string(), v);
    }
    it
}

fn put_item(t: Put) -> TransactWriteItem {
    TransactWriteItem::builder().put(t).build()
}

fn delete_item(t: Delete) -> TransactWriteItem {
    TransactWriteItem::builder().delete(t).build()
}

fn hub_pk(hub: &str) -> String {
    format!("HUB#{hub}")
}

fn acct_pk(account: &str) -> String {
    format!("ACCT#{account}")
}

fn claim_pk(camera: &str) -> String {
    format!("CLAIM#{camera}")
}

fn join_pk(id: &str) -> String {
    format!("JOIN#{id}")
}

/// A join request is removed a week after it expires.
fn join_ttl(j: &JoinRecord) -> i64 {
    (j.expires_at + chrono::Duration::days(8)).timestamp()
}

/// Every backup's partition (the sweep's list).
const BACKUPS_PK: &str = "BACKUP#INDEX";
/// The deleted accounts' history streams.
const PURGES_PK: &str = "HIST#PURGE";
/// How much sooner than needed a stream's `ttl` is moved on, so most
/// uploads only read it.
const BIND_SLACK_SECS: i64 = 7 * 86_400;

fn backup_doc(b: &BackupRecord) -> BackupRecord {
    BackupRecord {
        sealed: String::new(),
        ..b.clone()
    }
}

#[async_trait]
impl HomeStore for DdbHomes {
    async fn put_link(&self, link: &Link) -> Result<(), ApiError> {
        let old = self.link(&link.hub_id).await?;
        let d = doc(link)?;
        let mut tx = vec![
            put_item(self.put(item(
                hub_pk(&link.hub_id),
                "OWNER",
                vec![("doc", d.clone()), ("account", s(&link.account_id))],
            ))?),
            put_item(self.put(item(
                acct_pk(&link.account_id),
                format!("HOME#{}", link.hub_id),
                vec![("doc", d)],
            ))?),
        ];
        if let Some(old) = old.filter(|o| o.account_id != link.account_id) {
            tx.push(delete_item(self.delete(
                acct_pk(&old.account_id),
                format!("HOME#{}", link.hub_id),
            )?));
        }
        self.transact(tx, "put link").await?;
        Ok(())
    }

    async fn link(&self, hub_id: &str) -> Result<Option<Link>, ApiError> {
        self.get(hub_pk(hub_id), "OWNER")
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    async fn links_of(&self, account_id: &str) -> Result<Vec<Link>, ApiError> {
        self.query_prefix(acct_pk(account_id), "HOME#")
            .await?
            .iter()
            .map(read)
            .collect()
    }

    async fn delete_link(&self, hub_id: &str) -> Result<Option<Link>, ApiError> {
        let Some(old) = self.link(hub_id).await? else {
            return Ok(None);
        };
        self.transact(
            vec![
                delete_item(self.delete(hub_pk(hub_id), "OWNER".into())?),
                delete_item(self.delete(acct_pk(&old.account_id), format!("HOME#{hub_id}"))?),
            ],
            "delete link",
        )
        .await?;
        Ok(Some(old))
    }

    async fn put_member(&self, member: &Member) -> Result<(), ApiError> {
        let d = doc(member)?;
        let tx = vec![
            put_item(self.put(item(
                hub_pk(&member.hub_id),
                format!("MEMBER#{}", member.account_id),
                vec![("doc", d.clone())],
            ))?),
            put_item(self.put(item(
                acct_pk(&member.account_id),
                format!("MEMBER#{}", member.hub_id),
                vec![("doc", d)],
            ))?),
        ];
        self.transact(tx, "put member").await?;
        Ok(())
    }

    async fn member(&self, hub_id: &str, account_id: &str) -> Result<Option<Member>, ApiError> {
        self.get(hub_pk(hub_id), &format!("MEMBER#{account_id}"))
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    async fn members_of(&self, hub_id: &str) -> Result<Vec<Member>, ApiError> {
        self.query_prefix(hub_pk(hub_id), "MEMBER#")
            .await?
            .iter()
            .map(read)
            .collect()
    }

    async fn memberships_of(&self, account_id: &str) -> Result<Vec<Member>, ApiError> {
        self.query_prefix(acct_pk(account_id), "MEMBER#")
            .await?
            .iter()
            .map(read)
            .collect()
    }

    async fn delete_member(&self, hub_id: &str, account_id: &str) -> Result<(), ApiError> {
        let tx = vec![
            delete_item(self.delete(hub_pk(hub_id), format!("MEMBER#{account_id}"))?),
            delete_item(self.delete(acct_pk(account_id), format!("MEMBER#{hub_id}"))?),
        ];
        self.transact(tx, "delete member").await?;
        Ok(())
    }

    async fn spend(&self, jti: &str, expires_at: i64, now: i64) -> Result<bool, ApiError> {
        let sent = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item(
                format!("LINKJTI#{jti}"),
                "JTI",
                vec![("ttl", n(expires_at))],
            )))
            .condition_expression("attribute_not_exists(pk) OR #ttl <= :now")
            .expression_attribute_names("#ttl", "ttl")
            .expression_attribute_values(":now", n(now))
            .send()
            .await;
        match sent {
            Ok(_) => Ok(true),
            Err(e) if is_conditional_failure(&e) => Ok(false),
            Err(e) => Err(sdk_err("spend ticket")(e)),
        }
    }

    async fn claim(&self, camera: &str) -> Result<Option<Claim>, ApiError> {
        self.get(claim_pk(camera), "CLAIM")
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    async fn swap_claim(&self, claim: &Claim, expected: Option<&str>) -> Result<bool, ApiError> {
        let d = doc(claim)?;
        let mut main = Put::builder().table_name(&self.table).set_item(Some(item(
            claim_pk(&claim.camera),
            "CLAIM",
            vec![("doc", d.clone()), ("account", s(&claim.account_id))],
        )));
        main = match expected {
            None => main.condition_expression("attribute_not_exists(pk)"),
            Some(a) => main
                .condition_expression("account = :expected")
                .expression_attribute_values(":expected", s(a)),
        };
        let mut tx = vec![
            put_item(main.build().map_err(ApiError::internal)?),
            put_item(self.put(item(
                acct_pk(&claim.account_id),
                format!("CLAIM#{}", claim.camera),
                vec![("doc", d)],
            ))?),
        ];
        if let Some(a) = expected.filter(|a| *a != claim.account_id) {
            tx.push(delete_item(
                self.delete(acct_pk(a), format!("CLAIM#{}", claim.camera))?,
            ));
        }
        self.transact(tx, "swap claim").await
    }

    async fn release_claim(&self, camera: &str, account_id: &str) -> Result<bool, ApiError> {
        let main = Delete::builder()
            .table_name(&self.table)
            .set_key(Some(key(claim_pk(camera), "CLAIM")))
            .condition_expression("account = :a")
            .expression_attribute_values(":a", s(account_id))
            .build()
            .map_err(ApiError::internal)?;
        self.transact(
            vec![
                delete_item(main),
                delete_item(self.delete(acct_pk(account_id), format!("CLAIM#{camera}"))?),
            ],
            "release claim",
        )
        .await
    }

    async fn claims_of(&self, account_id: &str) -> Result<Vec<Claim>, ApiError> {
        self.query_prefix(acct_pk(account_id), "CLAIM#")
            .await?
            .iter()
            .map(read)
            .collect()
    }

    async fn put_join(&self, join: &JoinRecord) -> Result<(), ApiError> {
        let d = doc(join)?;
        let ttl = n(join_ttl(join));
        let sk = format!("JOIN#{}", join.id);
        let mut tx = vec![
            put_item(self.put(item(
                join_pk(&join.id),
                "JOIN",
                vec![("doc", d.clone()), ("ttl", ttl.clone())],
            ))?),
            put_item(self.put(item(
                acct_pk(&join.owner_account),
                sk.clone(),
                vec![("doc", d.clone()), ("ttl", ttl.clone())],
            ))?),
        ];
        if join.asker_account != join.owner_account {
            tx.push(put_item(self.put(item(
                acct_pk(&join.asker_account),
                sk,
                vec![("doc", d), ("ttl", ttl)],
            ))?));
        }
        self.transact(tx, "put join request").await?;
        Ok(())
    }

    async fn join(&self, id: &str) -> Result<Option<JoinRecord>, ApiError> {
        self.get(join_pk(id), "JOIN")
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    async fn joins_of(&self, account_id: &str) -> Result<Vec<JoinRecord>, ApiError> {
        self.query_prefix(acct_pk(account_id), "JOIN#")
            .await?
            .iter()
            .map(read)
            .collect()
    }

    async fn delete_join(&self, id: &str) -> Result<(), ApiError> {
        let Some(j) = self.join(id).await? else {
            return Ok(());
        };
        let sk = format!("JOIN#{id}");
        let mut tx = vec![
            delete_item(self.delete(join_pk(id), "JOIN".into())?),
            delete_item(self.delete(acct_pk(&j.owner_account), sk.clone())?),
        ];
        if j.asker_account != j.owner_account {
            tx.push(delete_item(self.delete(acct_pk(&j.asker_account), sk)?));
        }
        self.transact(tx, "delete join request").await?;
        Ok(())
    }

    async fn put_backup(&self, backup: &BackupRecord) -> Result<(), ApiError> {
        let old = self.backup(&backup.hub_id).await?;
        let d = doc(&backup_doc(backup))?;
        let mut tx = vec![
            put_item(self.put(item(
                hub_pk(&backup.hub_id),
                "BACKUP",
                vec![
                    ("doc", d.clone()),
                    ("sealed", s(&backup.sealed)),
                    ("account", s(&backup.account_id)),
                    ("stamp", s(backup.stamp())),
                ],
            ))?),
            put_item(self.put(item(
                acct_pk(&backup.account_id),
                format!("BACKUP#{}", backup.hub_id),
                vec![("doc", d.clone())],
            ))?),
            put_item(self.put(item(BACKUPS_PK.into(), &backup.hub_id, vec![("doc", d)]))?),
        ];
        if let Some(old) = old.filter(|o| o.account_id != backup.account_id) {
            tx.push(delete_item(self.delete(
                acct_pk(&old.account_id),
                format!("BACKUP#{}", backup.hub_id),
            )?));
        }
        self.transact(tx, "put backup").await?;
        Ok(())
    }

    async fn backup(&self, hub_id: &str) -> Result<Option<BackupRecord>, ApiError> {
        let Some(it) = self.get(hub_pk(hub_id), "BACKUP").await? else {
            return Ok(None);
        };
        let mut rec: BackupRecord = read(&it)?;
        rec.sealed = get_s(&it, "sealed").unwrap_or_default().to_string();
        Ok(Some(rec))
    }

    async fn backups_of(&self, account_id: &str) -> Result<Vec<BackupRecord>, ApiError> {
        self.query_prefix(acct_pk(account_id), "BACKUP#")
            .await?
            .iter()
            .map(read)
            .collect()
    }

    async fn backups_page(
        &self,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BackupRecord>, ApiError> {
        self.client
            .query()
            .table_name(&self.table)
            .key_condition_expression("pk = :pk")
            .expression_attribute_values(":pk", s(BACKUPS_PK))
            .consistent_read(true)
            .limit(limit as i32)
            .set_exclusive_start_key(after.map(|a| key(BACKUPS_PK, a)))
            .send()
            .await
            .map_err(sdk_err("list backups"))?
            .items()
            .iter()
            .map(read)
            .collect()
    }

    async fn update_backup(
        &self,
        seen: &BackupRecord,
        next: &BackupRecord,
    ) -> Result<bool, ApiError> {
        let d = doc(&backup_doc(next))?;
        let main = Update::builder()
            .table_name(&self.table)
            .set_key(Some(key(hub_pk(&seen.hub_id), "BACKUP")))
            .update_expression("SET doc = :d, stamp = :next")
            .condition_expression("stamp = :seen")
            .expression_attribute_values(":d", d.clone())
            .expression_attribute_values(":next", s(next.stamp()))
            .expression_attribute_values(":seen", s(seen.stamp()))
            .build()
            .map_err(ApiError::internal)?;
        self.transact(
            vec![
                TransactWriteItem::builder().update(main).build(),
                put_item(self.put(item(
                    acct_pk(&seen.account_id),
                    format!("BACKUP#{}", seen.hub_id),
                    vec![("doc", d.clone())],
                ))?),
                put_item(self.put(item(BACKUPS_PK.into(), &seen.hub_id, vec![("doc", d)]))?),
            ],
            "date backup",
        )
        .await
    }

    async fn expire_backup(&self, seen: &BackupRecord) -> Result<bool, ApiError> {
        let main = Delete::builder()
            .table_name(&self.table)
            .set_key(Some(key(hub_pk(&seen.hub_id), "BACKUP")))
            .condition_expression("stamp = :seen")
            .expression_attribute_values(":seen", s(seen.stamp()))
            .build()
            .map_err(ApiError::internal)?;
        let [acct, index] = self.backup_lists(seen)?;
        self.transact(vec![delete_item(main), acct, index], "expire backup")
            .await
    }

    async fn delete_backup(&self, hub_id: &str) -> Result<(), ApiError> {
        let Some(old) = self.backup(hub_id).await? else {
            return Ok(());
        };
        let [acct, index] = self.backup_lists(&old)?;
        self.transact(
            vec![
                delete_item(self.delete(hub_pk(hub_id), "BACKUP".into())?),
                acct,
                index,
            ],
            "delete backup",
        )
        .await?;
        Ok(())
    }

    async fn settings(&self, account_id: &str) -> Result<Option<SettingsRecord>, ApiError> {
        self.get(format!("SET#{account_id}"), "SETTINGS")
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    async fn put_settings(&self, rec: &SettingsRecord, expected: u64) -> Result<bool, ApiError> {
        let mut put = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item(
                format!("SET#{}", rec.account_id),
                "SETTINGS",
                vec![("doc", doc(rec)?), ("revision", n(rec.revision))],
            )));
        put = if expected == 0 {
            put.condition_expression("attribute_not_exists(pk)")
        } else {
            put.condition_expression("revision = :r")
                .expression_attribute_values(":r", n(expected))
        };
        match put.send().await {
            Ok(_) => Ok(true),
            Err(e) if is_conditional_failure(&e) => Ok(false),
            Err(e) => Err(sdk_err("put settings")(e)),
        }
    }

    async fn delete_settings(&self, account_id: &str) -> Result<(), ApiError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(key(format!("SET#{account_id}"), "SETTINGS")))
            .send()
            .await
            .map_err(sdk_err("delete settings"))?;
        Ok(())
    }

    async fn bind_stream(
        &self,
        stream: &str,
        hub_id: &str,
        expires_at: i64,
    ) -> Result<bool, ApiError> {
        let pk = format!("HISTBIND#{stream}");
        let bound = self.get(pk.clone(), "HUB").await?;
        if let Some(it) = &bound {
            if get_s(it, "hub") != Some(hub_id) {
                return Ok(false);
            }
            if get_n::<i64>(it, "ttl").is_some_and(|t| t >= expires_at - BIND_SLACK_SECS) {
                return Ok(true);
            }
        }
        // New, or used again: until later, on both.
        let main = Put::builder()
            .table_name(&self.table)
            .set_item(Some(item(
                pk,
                "HUB",
                vec![("hub", s(hub_id)), ("ttl", n(expires_at))],
            )))
            .condition_expression("attribute_not_exists(pk) OR hub = :h")
            .expression_attribute_values(":h", s(hub_id))
            .build()
            .map_err(ApiError::internal)?;
        self.transact(
            vec![
                put_item(main),
                put_item(self.put(item(
                    hub_pk(hub_id),
                    format!("STREAM#{stream}"),
                    vec![("ttl", n(expires_at))],
                ))?),
            ],
            "bind history stream",
        )
        .await
    }

    async fn streams_of(&self, hub_id: &str) -> Result<Vec<String>, ApiError> {
        Ok(self
            .query_prefix(hub_pk(hub_id), "STREAM#")
            .await?
            .iter()
            .filter_map(|it| get_s(it, "sk")?.strip_prefix("STREAM#"))
            .map(str::to_string)
            .collect())
    }

    async fn queue_history_purge(&self, purge: &HistoryPurge) -> Result<(), ApiError> {
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item(
                PURGES_PK.into(),
                &purge.stream,
                vec![("doc", doc(purge)?)],
            )))
            .send()
            .await
            .map_err(sdk_err("queue history purge"))?;
        Ok(())
    }

    async fn history_purges(&self) -> Result<Vec<HistoryPurge>, ApiError> {
        self.query_prefix(PURGES_PK.into(), "")
            .await?
            .iter()
            .map(read)
            .collect()
    }

    async fn purge_history(&self, purge: &HistoryPurge) -> Result<u64, ApiError> {
        let pk = format!("HIST#{}", purge.stream);
        let mut gone = 0;
        loop {
            let page = self
                .client
                .query()
                .table_name(&self.table)
                .key_condition_expression("pk = :pk AND sk < :before")
                .expression_attribute_values(":pk", s(&pk))
                .expression_attribute_values(
                    ":before",
                    s(format!("{:015}", purge.before.timestamp_millis())),
                )
                .projection_expression("pk, sk")
                .consistent_read(true)
                .send()
                .await
                .map_err(sdk_err("read history to purge"))?;
            if page.items().is_empty() {
                break;
            }
            for chunk in page.items().chunks(25) {
                let requests = chunk
                    .iter()
                    .map(|k| {
                        let delete = DeleteRequest::builder()
                            .set_key(Some(k.clone()))
                            .build()
                            .map_err(ApiError::internal)?;
                        Ok(WriteRequest::builder().delete_request(delete).build())
                    })
                    .collect::<Result<_, ApiError>>()?;
                self.batch_write(requests, "purge history").await?;
                gone += chunk.len() as u64;
            }
        }
        // Something newer (the hub has another owner now): it stays bound.
        let newer = self
            .client
            .query()
            .table_name(&self.table)
            .key_condition_expression("pk = :pk")
            .expression_attribute_values(":pk", s(&pk))
            .consistent_read(true)
            .limit(1)
            .send()
            .await
            .map_err(sdk_err("read history left"))?;
        let mut tx = vec![delete_item(
            self.delete(PURGES_PK.into(), purge.stream.clone())?,
        )];
        if newer.items().is_empty() {
            tx.push(delete_item(
                self.delete(format!("HISTBIND#{}", purge.stream), "HUB".into())?,
            ));
            tx.push(delete_item(self.delete(
                hub_pk(&purge.hub_id),
                format!("STREAM#{}", purge.stream),
            )?));
        }
        self.transact(tx, "history purged").await?;
        Ok(gone)
    }

    async fn put_history(&self, stream: &str, entries: &[HistoryRecord]) -> Result<(), ApiError> {
        let pk = format!("HIST#{stream}");
        for chunk in entries.chunks(25) {
            let requests: Vec<WriteRequest> = chunk
                .iter()
                .map(|e| {
                    let it = item(
                        pk.clone(),
                        format!("{:015}#{}", e.at.timestamp_millis(), e.id),
                        vec![
                            ("id", s(&e.id)),
                            ("at", s(camstead_domain::relay::millis::format(&e.at))),
                            ("sealed", s(&e.sealed)),
                            ("ttl", n(e.expires_at)),
                        ],
                    );
                    let put = aws_sdk_dynamodb::types::PutRequest::builder()
                        .set_item(Some(it))
                        .build()
                        .map_err(ApiError::internal)?;
                    Ok(WriteRequest::builder().put_request(put).build())
                })
                .collect::<Result<_, ApiError>>()?;
            self.batch_write(requests, "put history").await?;
        }
        Ok(())
    }

    async fn history(
        &self,
        stream: &str,
        before_ms: Option<i64>,
        limit: usize,
        now: i64,
    ) -> Result<Vec<HistoryRecord>, ApiError> {
        let mut out = Vec::new();
        let mut start: Option<Item> = None;
        loop {
            let mut q = self
                .client
                .query()
                .table_name(&self.table)
                .expression_attribute_values(":pk", s(format!("HIST#{stream}")))
                .filter_expression("#ttl > :now")
                .expression_attribute_names("#ttl", "ttl")
                .expression_attribute_values(":now", n(now))
                .scan_index_forward(false)
                .limit(((limit - out.len()) * 2).clamp(10, 200) as i32)
                .set_exclusive_start_key(start.take());
            q = match before_ms {
                Some(b) => q
                    .key_condition_expression("pk = :pk AND sk < :before")
                    .expression_attribute_values(":before", s(format!("{b:015}"))),
                None => q.key_condition_expression("pk = :pk"),
            };
            let page = q.send().await.map_err(sdk_err("read history"))?;
            for it in page.items() {
                let at = chrono::DateTime::parse_from_rfc3339(&req_s(it, "at")?)
                    .map_err(ApiError::internal)?
                    .with_timezone(&chrono::Utc);
                out.push(HistoryRecord {
                    id: req_s(it, "id")?,
                    at,
                    sealed: req_s(it, "sealed")?,
                    expires_at: get_n(it, "ttl").unwrap_or(0),
                });
                if out.len() == limit {
                    return Ok(out);
                }
            }
            match page.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => return Ok(out),
            }
        }
    }
}
