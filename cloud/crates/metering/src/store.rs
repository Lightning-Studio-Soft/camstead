//! Relay metering state: per hub per month (bytes used, when they were
//! read, the state the poller saw), the TURN credentials each hub was
//! given (for revocation), and per month the total and the budget guard.
//!
//! DynamoDB, in `camstead-hubs-{env}` (every key starts with `RELAY#`):
//!
//! | pk | sk | attributes |
//! |---|---|---|
//! | `RELAY#<yyyy-mm>` | `HUB#<hubId>` | hubId, usedBytes, readAt?, lastExpiry, state?, firstIssuedAt, issuedCount, ttl |
//! | `RELAY#<yyyy-mm>` | `MONTH` | paused, totalBytes, estimateMicroUsd, updatedAt, ttl |
//! | `RELAY#METER` | `READ` | readAt, settledAt? |
//! | `RELAY#HUB#<hubId>` | `CRED#<expiresAt, 12 digits>#<username>` | username, expiresAt, issuedAt, ttl |
//!
//! A hub's month item is created when it first gets credentials that
//! month, so the poller reads exactly the hubs that could have used the
//! relay. Credentials are keyed by hub (not month), so one issued on the
//! 31st can still be revoked on the 1st; DynamoDB's TTL removes them a day
//! after they expire. Month and hub items are kept 400 days.
//!
//! `RELAY#METER` says when a pass last read every hub's usage at once, so a
//! hub whose reading didn't change needs no write to be known as read.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use camstead_aws::ddb::{self, Item};
use camstead_domain::relay::RelayState;
use camstead_platform::error::ApiError;

/// How long month and hub items are kept.
pub const KEEP_SECS: i64 = 400 * 86_400;
/// Credential items outlive their expiry by this much (DynamoDB TTL).
pub const CRED_GRACE_SECS: i64 = 86_400;

/// One TURN credential handed out.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Issued {
    pub username: String,
    /// Unix seconds.
    pub expires_at: i64,
}

/// A hub's relay this month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubUsage {
    pub hub_id: String,
    pub used_bytes: u64,
    /// When `used_bytes` was read from the usage source (unix seconds).
    pub read_at: Option<i64>,
    /// The latest expiry of the credentials it got this month: after a
    /// read past it, its usage can't grow.
    pub last_expiry: i64,
    /// What the poller last computed (for operators; requests recompute).
    pub state: Option<RelayState>,
    /// Its first credentials this month (unix seconds).
    pub first_issued_at: Option<i64>,
}

/// When the meter last worked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeterState {
    /// The last pass that read every hub's usage.
    pub read_at: Option<i64>,
    /// The last pass that settled every hub's allowance.
    pub settled_at: Option<i64>,
}

/// The month as a whole.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MonthState {
    /// Free relay is paused for every free home (budget guard).
    pub paused: bool,
    pub total_bytes: u64,
    pub estimate_micro_usd: u64,
    pub updated_at: Option<i64>,
}

#[async_trait]
pub trait MeteringStore: Send + Sync {
    /// This hub's usage this month (`None` before its first credentials).
    async fn usage(&self, month: &str, hub_id: &str) -> Result<Option<HubUsage>, ApiError>;

    /// Every hub that got credentials this month.
    async fn hubs(&self, month: &str) -> Result<Vec<HubUsage>, ApiError>;

    /// Stores a fresh reading.
    async fn set_usage(
        &self,
        month: &str,
        hub_id: &str,
        used_bytes: u64,
        state: RelayState,
        now: i64,
    ) -> Result<(), ApiError>;

    /// The month's totals and guard (default when nothing was stored).
    async fn month(&self, month: &str) -> Result<MonthState, ApiError>;

    async fn set_month(&self, month: &str, state: &MonthState, now: i64) -> Result<(), ApiError>;

    /// When the meter last read and settled every hub.
    async fn meter(&self) -> Result<MeterState, ApiError>;

    async fn set_meter(&self, state: &MeterState) -> Result<(), ApiError>;

    /// Remembers credentials handed to a hub (and adds the hub to the
    /// month's list).
    async fn record_issued(
        &self,
        month: &str,
        hub_id: &str,
        issued: &[Issued],
        now: i64,
    ) -> Result<(), ApiError>;

    /// The hub's credentials that haven't expired yet.
    async fn live_credentials(&self, hub_id: &str, now: i64) -> Result<Vec<Issued>, ApiError>;

    /// Forgets a credential (after revoking it).
    async fn forget(&self, hub_id: &str, issued: &Issued) -> Result<(), ApiError>;
}

// ---- memory ------------------------------------------------------------

#[derive(Default)]
struct Mem {
    /// (month, hub) → usage.
    usage: BTreeMap<(String, String), HubUsage>,
    months: HashMap<String, MonthState>,
    meter: MeterState,
    /// hub → credentials.
    creds: HashMap<String, Vec<Issued>>,
}

/// In this process (tests).
#[derive(Default)]
pub struct MemoryStore(Mutex<Mem>);

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Mem>, ApiError> {
        self.0
            .lock()
            .map_err(|_| ApiError::internal("metering store lock"))
    }
}

#[async_trait]
impl MeteringStore for MemoryStore {
    async fn usage(&self, month: &str, hub_id: &str) -> Result<Option<HubUsage>, ApiError> {
        Ok(self
            .lock()?
            .usage
            .get(&(month.to_string(), hub_id.to_string()))
            .cloned())
    }

    async fn hubs(&self, month: &str) -> Result<Vec<HubUsage>, ApiError> {
        Ok(self
            .lock()?
            .usage
            .iter()
            .filter(|((m, _), _)| m == month)
            .map(|(_, u)| u.clone())
            .collect())
    }

    async fn set_usage(
        &self,
        month: &str,
        hub_id: &str,
        used_bytes: u64,
        state: RelayState,
        now: i64,
    ) -> Result<(), ApiError> {
        let mut m = self.lock()?;
        let u = m
            .usage
            .entry((month.to_string(), hub_id.to_string()))
            .or_insert_with(|| HubUsage {
                hub_id: hub_id.to_string(),
                used_bytes: 0,
                read_at: None,
                last_expiry: 0,
                state: None,
                first_issued_at: None,
            });
        u.used_bytes = used_bytes;
        u.read_at = Some(now);
        u.state = Some(state);
        Ok(())
    }

    async fn month(&self, month: &str) -> Result<MonthState, ApiError> {
        Ok(self.lock()?.months.get(month).cloned().unwrap_or_default())
    }

    async fn set_month(&self, month: &str, state: &MonthState, now: i64) -> Result<(), ApiError> {
        let mut state = state.clone();
        state.updated_at = Some(now);
        self.lock()?.months.insert(month.to_string(), state);
        Ok(())
    }

    async fn meter(&self) -> Result<MeterState, ApiError> {
        Ok(self.lock()?.meter)
    }

    async fn set_meter(&self, state: &MeterState) -> Result<(), ApiError> {
        self.lock()?.meter = *state;
        Ok(())
    }

    async fn record_issued(
        &self,
        month: &str,
        hub_id: &str,
        issued: &[Issued],
        now: i64,
    ) -> Result<(), ApiError> {
        let mut m = self.lock()?;
        let last = issued.iter().map(|i| i.expires_at).max().unwrap_or(0);
        let u = m
            .usage
            .entry((month.to_string(), hub_id.to_string()))
            .or_insert_with(|| HubUsage {
                hub_id: hub_id.to_string(),
                used_bytes: 0,
                read_at: None,
                last_expiry: 0,
                state: None,
                first_issued_at: None,
            });
        u.last_expiry = u.last_expiry.max(last);
        u.first_issued_at.get_or_insert(now);
        m.creds
            .entry(hub_id.to_string())
            .or_default()
            .extend(issued.iter().cloned());
        Ok(())
    }

    async fn live_credentials(&self, hub_id: &str, now: i64) -> Result<Vec<Issued>, ApiError> {
        let mut live: Vec<Issued> = self
            .lock()?
            .creds
            .get(hub_id)
            .map(|c| c.iter().filter(|i| i.expires_at > now).cloned().collect())
            .unwrap_or_default();
        live.sort_by_key(|i| i.expires_at);
        Ok(live)
    }

    async fn forget(&self, hub_id: &str, issued: &Issued) -> Result<(), ApiError> {
        if let Some(c) = self.lock()?.creds.get_mut(hub_id) {
            c.retain(|i| i != issued);
        }
        Ok(())
    }
}

// ---- DynamoDB ----------------------------------------------------------

/// On the hubs table (AWS, and the local server on DynamoDB Local).
#[derive(Clone)]
pub struct DdbStore {
    client: Client,
    table: String,
}

pub fn month_pk(month: &str) -> String {
    format!("RELAY#{month}")
}

pub fn hub_sk(hub_id: &str) -> String {
    format!("HUB#{hub_id}")
}

pub const MONTH_SK: &str = "MONTH";
pub const METER_PK: &str = "RELAY#METER";
pub const METER_SK: &str = "READ";

pub fn creds_pk(hub_id: &str) -> String {
    format!("RELAY#HUB#{hub_id}")
}

pub fn cred_sk(issued: &Issued) -> String {
    format!("CRED#{:012}#{}", issued.expires_at.max(0), issued.username)
}

/// The sort key every live credential is above at `now`.
fn live_from(now: i64) -> String {
    format!("CRED#{:012}#", now.max(0) + 1)
}

/// Month and hub items expire [`KEEP_SECS`] after they are first written.
fn keep_until(now: i64) -> i64 {
    now + KEEP_SECS
}

fn usage_from(item: &Item) -> Option<HubUsage> {
    Some(HubUsage {
        hub_id: ddb::get_s(item, "hubId")?.to_string(),
        used_bytes: ddb::get_n(item, "usedBytes").unwrap_or(0),
        read_at: ddb::get_n(item, "readAt"),
        last_expiry: ddb::get_n(item, "lastExpiry").unwrap_or(0),
        state: ddb::get_s(item, "state").and_then(RelayState::parse),
        first_issued_at: ddb::get_n(item, "firstIssuedAt"),
    })
}

impl DdbStore {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }

    async fn get(&self, pk: String, sk: &str) -> Result<Option<Item>, ApiError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(pk, sk)))
            .send()
            .await
            .map_err(ddb::sdk_err("relay get"))?;
        Ok(out.item)
    }

    /// Every item under `pk` whose sort key is in `[lo, hi]`.
    async fn query_between(&self, pk: &str, lo: &str, hi: &str) -> Result<Vec<Item>, ApiError> {
        let mut items = Vec::new();
        let mut start: Option<Item> = None;
        loop {
            let out = self
                .client
                .query()
                .table_name(&self.table)
                .key_condition_expression("#pk = :pk AND #sk BETWEEN :lo AND :hi")
                .expression_attribute_names("#pk", ddb::PK)
                .expression_attribute_names("#sk", ddb::SK)
                .expression_attribute_values(":pk", ddb::s(pk))
                .expression_attribute_values(":lo", ddb::s(lo))
                .expression_attribute_values(":hi", ddb::s(hi))
                .set_exclusive_start_key(start.take())
                .send()
                .await
                .map_err(ddb::sdk_err("relay query"))?;
            items.extend(out.items().iter().cloned());
            match out.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => break,
            }
        }
        Ok(items)
    }
}

#[async_trait]
impl MeteringStore for DdbStore {
    async fn usage(&self, month: &str, hub_id: &str) -> Result<Option<HubUsage>, ApiError> {
        Ok(self
            .get(month_pk(month), &hub_sk(hub_id))
            .await?
            .as_ref()
            .and_then(usage_from))
    }

    async fn hubs(&self, month: &str) -> Result<Vec<HubUsage>, ApiError> {
        Ok(self
            .query_between(&month_pk(month), "HUB#", "HUB#~")
            .await?
            .iter()
            .filter_map(usage_from)
            .collect())
    }

    async fn set_usage(
        &self,
        month: &str,
        hub_id: &str,
        used_bytes: u64,
        state: RelayState,
        now: i64,
    ) -> Result<(), ApiError> {
        self.client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(month_pk(month), hub_sk(hub_id))))
            .update_expression(
                "SET hubId = :h, usedBytes = :u, readAt = :now, #state = :s, \
                 lastExpiry = if_not_exists(lastExpiry, :zero), #ttl = if_not_exists(#ttl, :ttl)",
            )
            .expression_attribute_names("#state", "state")
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":h", ddb::s(hub_id))
            .expression_attribute_values(":u", ddb::n(used_bytes))
            .expression_attribute_values(":now", ddb::n(now))
            .expression_attribute_values(":s", ddb::s(state.as_str()))
            .expression_attribute_values(":zero", ddb::n(0))
            .expression_attribute_values(":ttl", ddb::n(keep_until(now)))
            .send()
            .await
            .map_err(ddb::sdk_err("relay set usage"))?;
        Ok(())
    }

    async fn month(&self, month: &str) -> Result<MonthState, ApiError> {
        Ok(match self.get(month_pk(month), MONTH_SK).await? {
            Some(item) => MonthState {
                paused: ddb::get_bool(&item, "paused"),
                total_bytes: ddb::get_n(&item, "totalBytes").unwrap_or(0),
                estimate_micro_usd: ddb::get_n(&item, "estimateMicroUsd").unwrap_or(0),
                updated_at: ddb::get_n(&item, "updatedAt"),
            },
            None => MonthState::default(),
        })
    }

    async fn set_month(&self, month: &str, state: &MonthState, now: i64) -> Result<(), ApiError> {
        let mut item = ddb::key(month_pk(month), MONTH_SK);
        item.insert("paused".into(), ddb::b(state.paused));
        item.insert("totalBytes".into(), ddb::n(state.total_bytes));
        item.insert("estimateMicroUsd".into(), ddb::n(state.estimate_micro_usd));
        item.insert("updatedAt".into(), ddb::n(now));
        item.insert(ddb::TTL.into(), ddb::n(keep_until(now)));
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .send()
            .await
            .map_err(ddb::sdk_err("relay set month"))?;
        Ok(())
    }

    async fn meter(&self) -> Result<MeterState, ApiError> {
        Ok(match self.get(METER_PK.into(), METER_SK).await? {
            Some(item) => MeterState {
                read_at: ddb::get_n(&item, "readAt"),
                settled_at: ddb::get_n(&item, "settledAt"),
            },
            None => MeterState::default(),
        })
    }

    async fn set_meter(&self, state: &MeterState) -> Result<(), ApiError> {
        let mut item = ddb::key(METER_PK, METER_SK);
        if let Some(at) = state.read_at {
            item.insert("readAt".into(), ddb::n(at));
        }
        if let Some(at) = state.settled_at {
            item.insert("settledAt".into(), ddb::n(at));
        }
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .send()
            .await
            .map_err(ddb::sdk_err("relay set meter"))?;
        Ok(())
    }

    async fn record_issued(
        &self,
        month: &str,
        hub_id: &str,
        issued: &[Issued],
        now: i64,
    ) -> Result<(), ApiError> {
        if issued.is_empty() {
            return Ok(());
        }
        // Credentials first: a hub on the month's list always has its
        // credentials on record for the poller.
        for i in issued {
            let mut item = ddb::key(creds_pk(hub_id), cred_sk(i));
            item.insert("username".into(), ddb::s(&i.username));
            item.insert("expiresAt".into(), ddb::n(i.expires_at));
            item.insert("issuedAt".into(), ddb::n(now));
            item.insert(ddb::TTL.into(), ddb::n(i.expires_at + CRED_GRACE_SECS));
            self.client
                .put_item()
                .table_name(&self.table)
                .set_item(Some(item))
                .send()
                .await
                .map_err(ddb::sdk_err("relay record credential"))?;
        }
        let last = issued.iter().map(|i| i.expires_at).max().unwrap_or(now);
        self.client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(month_pk(month), hub_sk(hub_id))))
            .update_expression(
                "SET hubId = :h, usedBytes = if_not_exists(usedBytes, :zero), \
                 firstIssuedAt = if_not_exists(firstIssuedAt, :now), \
                 #ttl = if_not_exists(#ttl, :ttl), lastExpiry = :last \
                 ADD issuedCount :n",
            )
            .condition_expression("attribute_not_exists(lastExpiry) OR lastExpiry <= :last")
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":h", ddb::s(hub_id))
            .expression_attribute_values(":zero", ddb::n(0))
            .expression_attribute_values(":now", ddb::n(now))
            .expression_attribute_values(":ttl", ddb::n(keep_until(now)))
            .expression_attribute_values(":last", ddb::n(last))
            .expression_attribute_values(":n", ddb::n(issued.len()))
            .send()
            .await
            .map(|_| ())
            .or_else(|e| {
                // A later expiry is already on record (a racing request).
                if ddb::is_conditional_failure(&e) {
                    Ok(())
                } else {
                    Err(ApiError::internal(format!("relay record issued: {e:?}")))
                }
            })
    }

    async fn live_credentials(&self, hub_id: &str, now: i64) -> Result<Vec<Issued>, ApiError> {
        Ok(self
            .query_between(&creds_pk(hub_id), &live_from(now), "CRED#~")
            .await?
            .iter()
            .filter_map(|item| {
                Some(Issued {
                    username: ddb::get_s(item, "username")?.to_string(),
                    expires_at: ddb::get_n(item, "expiresAt")?,
                })
            })
            .filter(|i| i.expires_at > now)
            .collect())
    }

    async fn forget(&self, hub_id: &str, issued: &Issued) -> Result<(), ApiError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(creds_pk(hub_id), cred_sk(issued))))
            .send()
            .await
            .map_err(ddb::sdk_err("relay forget credential"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_sdk_dynamodb::types::AttributeValue;

    fn n_attr(v: &AttributeValue) -> Option<i64> {
        v.as_n().ok().and_then(|s| s.parse().ok())
    }

    /// Scenarios every store must pass.
    pub(crate) async fn store_scenarios(store: &dyn MeteringStore) {
        let hub = uuid::Uuid::now_v7().to_string();
        let other = uuid::Uuid::now_v7().to_string();
        // Years ahead: DynamoDB Local deletes items past their real TTL.
        let now = 4_102_444_800; // 2100-01-01T00:00:00Z
        assert_eq!(store.usage("2026-10", &hub).await.unwrap(), None);
        assert_eq!(store.month("2026-10").await.unwrap(), MonthState::default());

        let a = Issued {
            username: "u-a".into(),
            expires_at: now + 86_400,
        };
        let b = Issued {
            username: "u-b".into(),
            expires_at: now + 3_600,
        };
        store
            .record_issued("2026-10", &hub, std::slice::from_ref(&a), now)
            .await
            .unwrap();
        store
            .record_issued("2026-10", &hub, std::slice::from_ref(&b), now)
            .await
            .unwrap();
        store
            .record_issued(
                "2026-10",
                &other,
                &[Issued {
                    username: "u-c".into(),
                    expires_at: now - 1,
                }],
                now - 90_000,
            )
            .await
            .unwrap();
        let u = store.usage("2026-10", &hub).await.unwrap().unwrap();
        assert_eq!((u.used_bytes, u.read_at, u.state), (0, None, None));
        assert_eq!(u.last_expiry, a.expires_at, "the later expiry wins");
        assert_eq!(u.first_issued_at, Some(now));
        assert_eq!(store.meter().await.unwrap(), MeterState::default());
        let meter = MeterState {
            read_at: Some(now),
            settled_at: Some(now - 60),
        };
        store.set_meter(&meter).await.unwrap();
        assert_eq!(store.meter().await.unwrap(), meter);

        let mut hubs: Vec<String> = store
            .hubs("2026-10")
            .await
            .unwrap()
            .into_iter()
            .map(|u| u.hub_id)
            .collect();
        hubs.sort();
        let mut want = vec![hub.clone(), other.clone()];
        want.sort();
        assert_eq!(hubs, want);
        assert!(store.hubs("2026-11").await.unwrap().is_empty());

        // Live credentials, soonest expiry first; expired ones are gone.
        assert_eq!(
            store.live_credentials(&hub, now).await.unwrap(),
            vec![b.clone(), a.clone()]
        );
        assert_eq!(
            store.live_credentials(&hub, now + 3_600).await.unwrap(),
            vec![a.clone()]
        );
        assert!(
            store
                .live_credentials(&other, now)
                .await
                .unwrap()
                .is_empty()
        );
        store.forget(&hub, &b).await.unwrap();
        assert_eq!(
            store.live_credentials(&hub, now).await.unwrap(),
            vec![a.clone()]
        );

        store
            .set_usage("2026-10", &hub, 820_000_000, RelayState::Warning, now + 60)
            .await
            .unwrap();
        let u = store.usage("2026-10", &hub).await.unwrap().unwrap();
        assert_eq!(
            (u.used_bytes, u.read_at, u.state, u.last_expiry),
            (
                820_000_000,
                Some(now + 60),
                Some(RelayState::Warning),
                a.expires_at
            )
        );

        let m = MonthState {
            paused: true,
            total_bytes: 2_100_000_000_000,
            estimate_micro_usd: 55_000_000,
            updated_at: None,
        };
        store.set_month("2026-10", &m, now + 60).await.unwrap();
        let got = store.month("2026-10").await.unwrap();
        assert_eq!(
            got,
            MonthState {
                updated_at: Some(now + 60),
                ..m
            }
        );
        assert!(!store.month("2026-11").await.unwrap().paused);
    }

    #[tokio::test]
    async fn memory_store() {
        store_scenarios(&MemoryStore::new()).await;
    }

    #[tokio::test]
    #[ignore = "needs DynamoDB Local (make test-integration)"]
    async fn ddb_store() {
        let (client, tables) = camstead_aws::ddb::testing::isolated_tables().await;
        let store = DdbStore::new(client.clone(), tables.hubs.clone());
        store_scenarios(&store).await;
        // TTLs are set on every item.
        let cred = store
            .client
            .query()
            .table_name(&tables.hubs)
            .key_condition_expression("pk = :pk")
            .expression_attribute_values(":pk", ddb::s("RELAY#2026-10"))
            .send()
            .await
            .unwrap();
        assert!(
            cred.items()
                .iter()
                .all(|i| i.get(ddb::TTL).and_then(n_attr).is_some())
        );
        ddb::drop_tables(&client, &tables).await;
    }

    #[test]
    fn keys_sort_by_expiry() {
        let early = cred_sk(&Issued {
            username: "zzz".into(),
            expires_at: 99,
        });
        let late = cred_sk(&Issued {
            username: "aaa".into(),
            expires_at: 1_791_590_400,
        });
        assert!(early < late);
        assert!(live_from(99) > early);
        assert!(live_from(98) < early);
        assert!(late.as_str() < "CRED#~");
    }
}
