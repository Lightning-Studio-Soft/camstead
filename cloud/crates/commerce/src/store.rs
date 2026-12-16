//! Where purchases live: entitlement rows per account, who holds each store
//! purchase, top-up balances and what each hub's month charged to them,
//! and the Founder counter. DynamoDB in Camstead cloud, memory in tests.
//! No ledger: one conditional write per change.
//!
//! DynamoDB, `camstead-commerce-{env}`:
//!
//! | pk | sk | attributes |
//! |---|---|---|
//! | `ACCT#<accountId>` | `ENT#<store>#<originalId>` | an [`EntRow`] |
//! | `ACCT#<accountId>` | `TOPUP` | balanceBytes |
//! | `ACCT#<accountId>` | `PURCH#<store>#<originalId>` | a top-up: productId, bytes, state (`credited`/`refunded`), createdAt |
//! | `ACCT#<accountId>` | `CHARGE#<yyyy-mm>#<hubId>` | chargedBytes (top-ups the hub's month used), ttl |
//! | `ACCT#<accountId>` | `STRIPE` | customerId (the account's Stripe customer, ADR 0110), updatedAt |
//! | `TXN#<store>#<originalId>` | `TXN` | accountId (absent once released), productId, createdAt, updatedAt; a top-up also: creditedBytes, usedBytes (once released), refundedAt? |
//! | `EVT#<store>#<eventId>` | `EVT` | a store event already handled (Stripe's `evt_…`), ttl |
//! | `FOUNDER` | `COUNT` | count, openedAt |
//! | `RL#…` | | purchase rate limits |
//!
//! A purchase is held by one account at a time (`TXN#`, a conditional
//! write: the first binder wins). A top-up is credited once per account
//! (`PURCH#` written with the balance in one transaction), and what it was
//! worth and what was used of it stay on its `TXN#` row, which outlives the
//! account: deleting an account and restoring the purchase into another one
//! gives back what was left, never the whole top-up again.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use async_trait::async_trait;
use aws_sdk_dynamodb::Client;
use aws_sdk_dynamodb::types::{Put, ReturnValue, TransactWriteItem, Update};
use camstead_aws::ddb::{self, Item};
use camstead_platform::error::ApiError;

use crate::catalog::Kind;
use crate::rows::{EntRow, StoreName};

/// `CHARGE#` items are kept this long.
pub const CHARGE_KEEP_SECS: i64 = 400 * 86_400;

/// Handled store events are remembered this long (Stripe retries an
/// event for up to 3 days).
pub const EVENT_KEEP_SECS: i64 = 30 * 86_400;

/// Who holds a store purchase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxnOwner {
    /// `None` once released (the account was deleted): a restore may
    /// claim it.
    pub account_id: Option<String>,
    pub product_id: String,
}

/// Founder purchases so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FounderCount {
    pub count: u32,
    /// The first Founder sale.
    pub opened_at: Option<i64>,
}

#[async_trait]
pub trait CommerceStore: Send + Sync {
    /// The account's entitlement rows.
    async fn rows(&self, account: &str) -> Result<Vec<EntRow>, ApiError>;
    async fn put_row(&self, account: &str, row: &EntRow) -> Result<(), ApiError>;
    async fn delete_row(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
    ) -> Result<(), ApiError>;

    async fn owner(
        &self,
        store: StoreName,
        original_id: &str,
    ) -> Result<Option<TxnOwner>, ApiError>;
    /// Binds a purchase nobody holds (new, or released) to `account`;
    /// false when someone holds it.
    async fn bind(
        &self,
        store: StoreName,
        original_id: &str,
        account: &str,
        product_id: &str,
        now: i64,
    ) -> Result<bool, ApiError>;
    /// Moves a purchase from `from` to `to` (restore); false when `from`
    /// no longer holds it.
    async fn rebind(
        &self,
        store: StoreName,
        original_id: &str,
        from: &str,
        to: &str,
        now: i64,
    ) -> Result<bool, ApiError>;
    /// `account` lets go of a purchase (deleted): nobody holds it.
    async fn release(
        &self,
        store: StoreName,
        original_id: &str,
        account: &str,
        now: i64,
    ) -> Result<(), ApiError>;

    /// Top-up bytes left.
    async fn topups(&self, account: &str) -> Result<u64, ApiError>;
    /// Credits a top-up once: `bytes` the first time anyone gets it, what
    /// was left of it when the account that held it was deleted, nothing
    /// once refunded. True when something was credited now.
    async fn credit_topup(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
        product_id: &str,
        bytes: u64,
        now: i64,
    ) -> Result<bool, ApiError>;
    /// A refunded top-up: what's left of its bytes leaves the balance.
    /// `Some(taken)` when refunded now; `None` for an unknown or already
    /// refunded one.
    async fn refund_topup(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
        now: i64,
    ) -> Result<Option<u64>, ApiError>;
    /// A released top-up was refunded: a restore gives nothing any more.
    async fn void_topup(
        &self,
        store: StoreName,
        original_id: &str,
        now: i64,
    ) -> Result<(), ApiError>;
    /// The account's top-ups (store, original id), for purge.
    async fn topup_purchases(&self, account: &str) -> Result<Vec<(StoreName, String)>, ApiError>;

    /// Top-ups charged to this hub's month.
    async fn charged(&self, account: &str, month: &str, hub_id: &str) -> Result<u64, ApiError>;
    /// Moves the hub's month charge from `old` to `new`, taking the
    /// difference from the top-ups (or giving it back). False when another
    /// pass changed the charge first, or the top-ups don't cover it.
    async fn charge(
        &self,
        account: &str,
        month: &str,
        hub_id: &str,
        old: u64,
        new: u64,
        now: i64,
    ) -> Result<bool, ApiError>;

    async fn founder(&self) -> Result<FounderCount, ApiError>;
    /// One more Founder sale (the first one opens the window).
    async fn count_founder(&self, now: i64) -> Result<FounderCount, ApiError>;

    /// The account's Stripe customer (`cus_…`), made at its first Stripe
    /// Checkout (ADR 0110); the Customer Portal opens for it.
    async fn stripe_customer(&self, account: &str) -> Result<Option<String>, ApiError>;
    async fn set_stripe_customer(
        &self,
        account: &str,
        customer: &str,
        now: i64,
    ) -> Result<(), ApiError>;

    /// Whether a store event (Stripe's `evt_…`) was handled already.
    async fn event_handled(&self, store: StoreName, event_id: &str) -> Result<bool, ApiError>;
    /// Remembers a handled store event for [`EVENT_KEEP_SECS`].
    async fn event_done(&self, store: StoreName, event_id: &str, now: i64) -> Result<(), ApiError>;

    /// Deletes everything the account has here (rows, balance, charges);
    /// its purchases are released, never deleted.
    async fn purge(&self, account: &str, now: i64) -> Result<(), ApiError>;
}

// ---- memory ------------------------------------------------------------

#[derive(Default)]
struct Mem {
    /// account → (store, original id) → row.
    rows: HashMap<String, BTreeMap<(String, String), EntRow>>,
    txn: HashMap<(String, String), TxnOwner>,
    topups: HashMap<String, u64>,
    /// (account, store, original id) → what was credited there.
    purch: HashMap<(String, String, String), Credit>,
    /// (store, original id) → what a top-up was worth, whoever held it.
    worth: HashMap<(String, String), Worth>,
    charges: HashMap<(String, String, String), u64>,
    founder: FounderCount,
    /// account → Stripe customer.
    customers: HashMap<String, String>,
    /// (store, event id).
    events: std::collections::HashSet<(String, String)>,
}

/// A top-up as one account holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Credit {
    key: (StoreName, String),
    bytes: u64,
    refunded: bool,
    created_at: i64,
}

/// A top-up over all the accounts that held it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Worth {
    credited: u64,
    used: u64,
    refunded: bool,
}

/// What's left of each top-up when `balance` is left of all of them: the
/// oldest was used first, and a refunded one is worth nothing.
fn left_of(mut credits: Vec<Credit>, mut balance: u64) -> Vec<(Credit, u64)> {
    credits.sort_by(|a, b| {
        (b.created_at, &b.key.1)
            .cmp(&(a.created_at, &a.key.1))
            .then(b.key.0.as_str().cmp(a.key.0.as_str()))
    });
    credits
        .into_iter()
        .map(|c| {
            let left = if c.refunded { 0 } else { c.bytes.min(balance) };
            balance -= left;
            (c, left)
        })
        .collect()
}

/// In this process (tests, and the local server without DynamoDB).
#[derive(Default)]
pub struct MemoryCommerce(Mutex<Mem>);

impl MemoryCommerce {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Mem>, ApiError> {
        self.0
            .lock()
            .map_err(|_| ApiError::internal("commerce store lock"))
    }
}

fn k(store: StoreName, original_id: &str) -> (String, String) {
    (store.as_str().to_string(), original_id.to_string())
}

#[async_trait]
impl CommerceStore for MemoryCommerce {
    async fn rows(&self, account: &str) -> Result<Vec<EntRow>, ApiError> {
        Ok(self
            .lock()?
            .rows
            .get(account)
            .map(|r| r.values().cloned().collect())
            .unwrap_or_default())
    }

    async fn put_row(&self, account: &str, row: &EntRow) -> Result<(), ApiError> {
        self.lock()?
            .rows
            .entry(account.to_string())
            .or_default()
            .insert(k(row.store, &row.original_id), row.clone());
        Ok(())
    }

    async fn delete_row(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
    ) -> Result<(), ApiError> {
        if let Some(r) = self.lock()?.rows.get_mut(account) {
            r.remove(&k(store, original_id));
        }
        Ok(())
    }

    async fn owner(
        &self,
        store: StoreName,
        original_id: &str,
    ) -> Result<Option<TxnOwner>, ApiError> {
        Ok(self.lock()?.txn.get(&k(store, original_id)).cloned())
    }

    async fn bind(
        &self,
        store: StoreName,
        original_id: &str,
        account: &str,
        product_id: &str,
        _now: i64,
    ) -> Result<bool, ApiError> {
        let mut m = self.lock()?;
        let key = k(store, original_id);
        if m.txn.get(&key).is_some_and(|o| o.account_id.is_some()) {
            return Ok(false);
        }
        m.txn.insert(
            key,
            TxnOwner {
                account_id: Some(account.to_string()),
                product_id: product_id.to_string(),
            },
        );
        Ok(true)
    }

    async fn rebind(
        &self,
        store: StoreName,
        original_id: &str,
        from: &str,
        to: &str,
        _now: i64,
    ) -> Result<bool, ApiError> {
        let mut m = self.lock()?;
        match m.txn.get_mut(&k(store, original_id)) {
            Some(o) if o.account_id.as_deref() == Some(from) => {
                o.account_id = Some(to.to_string());
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn release(
        &self,
        store: StoreName,
        original_id: &str,
        account: &str,
        _now: i64,
    ) -> Result<(), ApiError> {
        if let Some(o) = self.lock()?.txn.get_mut(&k(store, original_id))
            && o.account_id.as_deref() == Some(account)
        {
            o.account_id = None;
        }
        Ok(())
    }

    async fn topups(&self, account: &str) -> Result<u64, ApiError> {
        Ok(self.lock()?.topups.get(account).copied().unwrap_or(0))
    }

    async fn credit_topup(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
        _product_id: &str,
        bytes: u64,
        now: i64,
    ) -> Result<bool, ApiError> {
        let mut m = self.lock()?;
        let key = (
            account.to_string(),
            store.as_str().to_string(),
            original_id.to_string(),
        );
        if m.purch.contains_key(&key) {
            return Ok(false);
        }
        let worth = m.worth.entry(k(store, original_id)).or_insert(Worth {
            credited: bytes,
            ..Worth::default()
        });
        let bytes = if worth.refunded {
            0
        } else {
            worth.credited.saturating_sub(worth.used)
        };
        m.purch.insert(
            key,
            Credit {
                key: (store, original_id.to_string()),
                bytes,
                refunded: false,
                created_at: now,
            },
        );
        *m.topups.entry(account.to_string()).or_default() += bytes;
        Ok(bytes > 0)
    }

    async fn void_topup(
        &self,
        store: StoreName,
        original_id: &str,
        _now: i64,
    ) -> Result<(), ApiError> {
        self.lock()?
            .worth
            .entry(k(store, original_id))
            .or_default()
            .refunded = true;
        Ok(())
    }

    async fn refund_topup(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
        _now: i64,
    ) -> Result<Option<u64>, ApiError> {
        let mut m = self.lock()?;
        let key = (
            account.to_string(),
            store.as_str().to_string(),
            original_id.to_string(),
        );
        let bytes = match m.purch.get_mut(&key) {
            Some(c) if !c.refunded => {
                c.refunded = true;
                c.bytes
            }
            _ => return Ok(None),
        };
        m.worth.entry(k(store, original_id)).or_default().refunded = true;
        let balance = m.topups.entry(account.to_string()).or_default();
        let taken = bytes.min(*balance);
        *balance -= taken;
        Ok(Some(taken))
    }

    async fn topup_purchases(&self, account: &str) -> Result<Vec<(StoreName, String)>, ApiError> {
        Ok(self
            .lock()?
            .purch
            .keys()
            .filter(|(a, _, _)| a == account)
            .filter_map(|(_, s, o)| Some((StoreName::parse(s)?, o.clone())))
            .collect())
    }

    async fn charged(&self, account: &str, month: &str, hub_id: &str) -> Result<u64, ApiError> {
        Ok(self
            .lock()?
            .charges
            .get(&(account.into(), month.into(), hub_id.into()))
            .copied()
            .unwrap_or(0))
    }

    async fn charge(
        &self,
        account: &str,
        month: &str,
        hub_id: &str,
        old: u64,
        new: u64,
        _now: i64,
    ) -> Result<bool, ApiError> {
        let mut m = self.lock()?;
        let key = (account.to_string(), month.to_string(), hub_id.to_string());
        if m.charges.get(&key).copied().unwrap_or(0) != old {
            return Ok(false);
        }
        let balance = m.topups.get(account).copied().unwrap_or(0);
        let after = if new >= old {
            match balance.checked_sub(new - old) {
                Some(b) => b,
                None => return Ok(false),
            }
        } else {
            balance + (old - new)
        };
        m.topups.insert(account.to_string(), after);
        m.charges.insert(key, new);
        Ok(true)
    }

    async fn founder(&self) -> Result<FounderCount, ApiError> {
        Ok(self.lock()?.founder)
    }

    async fn count_founder(&self, now: i64) -> Result<FounderCount, ApiError> {
        let mut m = self.lock()?;
        m.founder.count += 1;
        m.founder.opened_at.get_or_insert(now);
        Ok(m.founder)
    }

    async fn stripe_customer(&self, account: &str) -> Result<Option<String>, ApiError> {
        Ok(self.lock()?.customers.get(account).cloned())
    }

    async fn set_stripe_customer(
        &self,
        account: &str,
        customer: &str,
        _now: i64,
    ) -> Result<(), ApiError> {
        self.lock()?
            .customers
            .insert(account.to_string(), customer.to_string());
        Ok(())
    }

    async fn event_handled(&self, store: StoreName, event_id: &str) -> Result<bool, ApiError> {
        Ok(self.lock()?.events.contains(&k(store, event_id)))
    }

    async fn event_done(
        &self,
        store: StoreName,
        event_id: &str,
        _now: i64,
    ) -> Result<(), ApiError> {
        self.lock()?.events.insert(k(store, event_id));
        Ok(())
    }

    async fn purge(&self, account: &str, _now: i64) -> Result<(), ApiError> {
        let mut m = self.lock()?;
        m.customers.remove(account);
        let rows = m.rows.remove(account).unwrap_or_default();
        let mut keys: Vec<(String, String)> = rows.into_keys().collect();
        let credits: Vec<Credit> = m
            .purch
            .iter()
            .filter(|((a, _, _), _)| a == account)
            .map(|(_, c)| c.clone())
            .collect();
        let balance = m.topups.get(account).copied().unwrap_or(0);
        for (c, left) in left_of(credits, balance) {
            let key = k(c.key.0, &c.key.1);
            if let Some(w) = m.worth.get_mut(&key) {
                w.used = w.credited.saturating_sub(left);
            }
            keys.push(key);
        }
        for key in keys {
            if let Some(o) = m.txn.get_mut(&key)
                && o.account_id.as_deref() == Some(account)
            {
                o.account_id = None;
            }
        }
        m.purch.retain(|(a, _, _), _| a != account);
        m.charges.retain(|(a, _, _), _| a != account);
        m.topups.remove(account);
        Ok(())
    }
}

// ---- DynamoDB ----------------------------------------------------------

/// The commerce table (AWS, and the local server on DynamoDB Local).
#[derive(Clone)]
pub struct DdbCommerce {
    client: Client,
    table: String,
}

pub fn acct_pk(account: &str) -> String {
    format!("ACCT#{account}")
}

pub fn ent_sk(store: StoreName, original_id: &str) -> String {
    format!("ENT#{}#{original_id}", store.as_str())
}

pub fn txn_pk(store: StoreName, original_id: &str) -> String {
    format!("TXN#{}#{original_id}", store.as_str())
}

pub fn event_pk(store: StoreName, event_id: &str) -> String {
    format!("EVT#{}#{event_id}", store.as_str())
}

pub const TXN_SK: &str = "TXN";
pub const EVENT_SK: &str = "EVT";
pub const STRIPE_SK: &str = "STRIPE";
pub const TOPUP_SK: &str = "TOPUP";
pub const FOUNDER_PK: &str = "FOUNDER";
pub const FOUNDER_SK: &str = "COUNT";

pub fn purch_sk(store: StoreName, original_id: &str) -> String {
    format!("PURCH#{}#{original_id}", store.as_str())
}

pub fn charge_sk(month: &str, hub_id: &str) -> String {
    format!("CHARGE#{month}#{hub_id}")
}

fn opt_n(item: &mut Item, name: &str, v: Option<i64>) {
    if let Some(v) = v {
        item.insert(name.into(), ddb::n(v));
    }
}

fn row_item(account: &str, r: &EntRow) -> Item {
    let mut item = ddb::key(acct_pk(account), ent_sk(r.store, &r.original_id));
    item.insert("kind".into(), ddb::s(r.kind.as_str()));
    item.insert("productId".into(), ddb::s(&r.product_id));
    item.insert("store".into(), ddb::s(r.store.as_str()));
    item.insert("originalId".into(), ddb::s(&r.original_id));
    item.insert("startedAt".into(), ddb::n(r.started_at));
    opt_n(&mut item, "expiresAt", r.expires_at);
    item.insert("renews".into(), ddb::b(r.renews));
    item.insert("trial".into(), ddb::b(r.trial));
    opt_n(&mut item, "graceUntil", r.grace_until);
    opt_n(&mut item, "holdUntil", r.hold_until);
    opt_n(&mut item, "refundedAt", r.refunded_at);
    item.insert("replaced".into(), ddb::b(r.replaced));
    item.insert("sourceAt".into(), ddb::n(r.source_at));
    item.insert("updatedAt".into(), ddb::n(r.updated_at));
    if r.sandbox {
        item.insert("sandbox".into(), ddb::b(true));
    }
    item
}

fn row_from(item: &Item) -> Option<EntRow> {
    Some(EntRow {
        kind: Kind::parse(ddb::get_s(item, "kind")?)?,
        product_id: ddb::get_s(item, "productId")?.to_string(),
        store: StoreName::parse(ddb::get_s(item, "store")?)?,
        original_id: ddb::get_s(item, "originalId")?.to_string(),
        started_at: ddb::get_n(item, "startedAt").unwrap_or(0),
        expires_at: ddb::get_n(item, "expiresAt"),
        renews: ddb::get_bool(item, "renews"),
        trial: ddb::get_bool(item, "trial"),
        grace_until: ddb::get_n(item, "graceUntil"),
        hold_until: ddb::get_n(item, "holdUntil"),
        refunded_at: ddb::get_n(item, "refundedAt"),
        replaced: ddb::get_bool(item, "replaced"),
        source_at: ddb::get_n(item, "sourceAt").unwrap_or(0),
        updated_at: ddb::get_n(item, "updatedAt").unwrap_or(0),
        sandbox: ddb::get_bool(item, "sandbox"),
    })
}

/// `PURCH#<store>#<originalId>` → (store, original id).
fn credit_from(item: &Item) -> Option<Credit> {
    Some(Credit {
        key: purch_key(ddb::get_s(item, ddb::SK)?)?,
        bytes: ddb::get_n(item, "bytes").unwrap_or(0),
        refunded: ddb::get_s(item, "state") != Some("credited"),
        created_at: ddb::get_n(item, "createdAt").unwrap_or(0),
    })
}

/// What a top-up is worth to the next account that gets it, from its `TXN#`
/// row: `full` the first time.
fn worth_now(txn: Option<&Item>, full: u64) -> u64 {
    let Some(txn) = txn else { return full };
    let n = |name: &str| ddb::get_n::<u64>(txn, name);
    if n("refundedAt").is_some() {
        return 0;
    }
    match n("creditedBytes") {
        Some(credited) => credited.saturating_sub(n("usedBytes").unwrap_or(0)),
        // Released before these amounts were kept, then bound again: it
        // was credited once, and what was left of it isn't known.
        None if n("createdAt") != n("updatedAt") => 0,
        None => full,
    }
}

fn purch_key(sk: &str) -> Option<(StoreName, String)> {
    let rest = sk.strip_prefix("PURCH#")?;
    let (store, original_id) = rest.split_once('#')?;
    Some((StoreName::parse(store)?, original_id.to_string()))
}

impl DdbCommerce {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }

    pub fn table(&self) -> &str {
        &self.table
    }

    async fn get(&self, pk: String, sk: impl Into<String>) -> Result<Option<Item>, ApiError> {
        Ok(self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(pk, sk)))
            .consistent_read(true)
            .send()
            .await
            .map_err(ddb::sdk_err("commerce get"))?
            .item)
    }

    /// Every item under `pk` whose sort key starts with `prefix`.
    async fn query_prefix(&self, pk: &str, prefix: &str) -> Result<Vec<Item>, ApiError> {
        let mut items = Vec::new();
        let mut start: Option<Item> = None;
        loop {
            let out = self
                .client
                .query()
                .table_name(&self.table)
                .key_condition_expression("#pk = :pk AND begins_with(#sk, :p)")
                .expression_attribute_names("#pk", ddb::PK)
                .expression_attribute_names("#sk", ddb::SK)
                .expression_attribute_values(":pk", ddb::s(pk))
                .expression_attribute_values(":p", ddb::s(prefix))
                .consistent_read(true)
                .set_exclusive_start_key(start.take())
                .send()
                .await
                .map_err(ddb::sdk_err("commerce query"))?;
            items.extend(out.items().iter().cloned());
            match out.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => break,
            }
        }
        Ok(items)
    }

    /// Runs a transaction; `Ok(false)` when a condition failed.
    async fn transact(&self, items: Vec<TransactWriteItem>) -> Result<bool, ApiError> {
        match self
            .client
            .transact_write_items()
            .set_transact_items(Some(items))
            .send()
            .await
        {
            Ok(_) => Ok(true),
            Err(e) => match ddb::cancellation_reasons(&e) {
                Some(reasons)
                    if reasons
                        .iter()
                        .any(|r| r.as_deref() == Some("ConditionalCheckFailed")) =>
                {
                    Ok(false)
                }
                _ if ddb::is_transaction_conflict(&e) => Ok(false),
                _ => Err(ApiError::internal(format!("commerce transaction: {e:?}"))),
            },
        }
    }

    fn update(&self) -> aws_sdk_dynamodb::types::builders::UpdateBuilder {
        Update::builder().table_name(&self.table)
    }
}

impl DdbCommerce {
    /// [`CommerceStore::release`] for a top-up, keeping what was used of it.
    async fn release_topup(
        &self,
        c: &Credit,
        left: u64,
        account: &str,
        now: i64,
    ) -> Result<(), ApiError> {
        let (store, original_id) = &c.key;
        let res = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(txn_pk(*store, original_id), TXN_SK)))
            .update_expression(
                "SET creditedBytes = if_not_exists(creditedBytes, :b), \
                 usedBytes = if_not_exists(creditedBytes, :b) - :left, \
                 updatedAt = :now REMOVE accountId",
            )
            .condition_expression("accountId = :a")
            .expression_attribute_values(":a", ddb::s(account))
            .expression_attribute_values(":b", ddb::n(c.bytes))
            .expression_attribute_values(":left", ddb::n(left))
            .expression_attribute_values(":now", ddb::n(now))
            .send()
            .await;
        match res {
            Ok(_) => Ok(()),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(()),
            Err(e) => Err(ApiError::internal(format!(
                "commerce release top-up: {e:?}"
            ))),
        }
    }
}

fn twi_update(u: Result<Update, impl std::fmt::Display>) -> Result<TransactWriteItem, ApiError> {
    Ok(TransactWriteItem::builder()
        .update(u.map_err(ApiError::internal)?)
        .build())
}

#[async_trait]
impl CommerceStore for DdbCommerce {
    async fn rows(&self, account: &str) -> Result<Vec<EntRow>, ApiError> {
        Ok(self
            .query_prefix(&acct_pk(account), "ENT#")
            .await?
            .iter()
            .filter_map(row_from)
            .collect())
    }

    async fn put_row(&self, account: &str, row: &EntRow) -> Result<(), ApiError> {
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(row_item(account, row)))
            .send()
            .await
            .map_err(ddb::sdk_err("commerce put row"))?;
        Ok(())
    }

    async fn delete_row(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
    ) -> Result<(), ApiError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(acct_pk(account), ent_sk(store, original_id))))
            .send()
            .await
            .map_err(ddb::sdk_err("commerce delete row"))?;
        Ok(())
    }

    async fn owner(
        &self,
        store: StoreName,
        original_id: &str,
    ) -> Result<Option<TxnOwner>, ApiError> {
        Ok(self
            .get(txn_pk(store, original_id), TXN_SK)
            .await?
            .map(|item| TxnOwner {
                account_id: ddb::get_s(&item, "accountId").map(str::to_string),
                product_id: ddb::get_s(&item, "productId")
                    .unwrap_or_default()
                    .to_string(),
            }))
    }

    async fn bind(
        &self,
        store: StoreName,
        original_id: &str,
        account: &str,
        product_id: &str,
        now: i64,
    ) -> Result<bool, ApiError> {
        let res = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(txn_pk(store, original_id), TXN_SK)))
            .update_expression(
                "SET accountId = :a, productId = :p, updatedAt = :now, \
                 createdAt = if_not_exists(createdAt, :now)",
            )
            .condition_expression("attribute_not_exists(accountId)")
            .expression_attribute_values(":a", ddb::s(account))
            .expression_attribute_values(":p", ddb::s(product_id))
            .expression_attribute_values(":now", ddb::n(now))
            .send()
            .await;
        match res {
            Ok(_) => Ok(true),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(false),
            Err(e) => Err(ApiError::internal(format!("commerce bind: {e:?}"))),
        }
    }

    async fn rebind(
        &self,
        store: StoreName,
        original_id: &str,
        from: &str,
        to: &str,
        now: i64,
    ) -> Result<bool, ApiError> {
        let res = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(txn_pk(store, original_id), TXN_SK)))
            .update_expression("SET accountId = :to, updatedAt = :now")
            .condition_expression("accountId = :from")
            .expression_attribute_values(":to", ddb::s(to))
            .expression_attribute_values(":from", ddb::s(from))
            .expression_attribute_values(":now", ddb::n(now))
            .send()
            .await;
        match res {
            Ok(_) => Ok(true),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(false),
            Err(e) => Err(ApiError::internal(format!("commerce rebind: {e:?}"))),
        }
    }

    async fn release(
        &self,
        store: StoreName,
        original_id: &str,
        account: &str,
        now: i64,
    ) -> Result<(), ApiError> {
        let res = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(txn_pk(store, original_id), TXN_SK)))
            .update_expression("REMOVE accountId SET updatedAt = :now")
            .condition_expression("accountId = :a")
            .expression_attribute_values(":a", ddb::s(account))
            .expression_attribute_values(":now", ddb::n(now))
            .send()
            .await;
        match res {
            Ok(_) => Ok(()),
            Err(e) if ddb::is_conditional_failure(&e) => Ok(()),
            Err(e) => Err(ApiError::internal(format!("commerce release: {e:?}"))),
        }
    }

    async fn topups(&self, account: &str) -> Result<u64, ApiError> {
        Ok(self
            .get(acct_pk(account), TOPUP_SK)
            .await?
            .and_then(|i| ddb::get_n(&i, "balanceBytes"))
            .unwrap_or(0))
    }

    async fn credit_topup(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
        product_id: &str,
        bytes: u64,
        now: i64,
    ) -> Result<bool, ApiError> {
        let txn = self.get(txn_pk(store, original_id), TXN_SK).await?;
        let full = bytes;
        let bytes = worth_now(txn.as_ref(), full);
        let mut purch = ddb::key(acct_pk(account), purch_sk(store, original_id));
        purch.insert("productId".into(), ddb::s(product_id));
        purch.insert("bytes".into(), ddb::n(bytes));
        purch.insert("state".into(), ddb::s("credited"));
        purch.insert("createdAt".into(), ddb::n(now));
        let put = Put::builder()
            .table_name(&self.table)
            .set_item(Some(purch))
            .condition_expression("attribute_not_exists(pk)")
            .build()
            .map_err(ApiError::internal)?;
        let add = self
            .update()
            .set_key(Some(ddb::key(acct_pk(account), TOPUP_SK)))
            .update_expression("ADD balanceBytes :b")
            .expression_attribute_values(":b", ddb::n(bytes))
            .build();
        // What it was worth when read above still stands: it isn't released
        // or refunded meanwhile.
        let worth = self
            .update()
            .set_key(Some(ddb::key(txn_pk(store, original_id), TXN_SK)))
            .update_expression("SET creditedBytes = if_not_exists(creditedBytes, :full)")
            .condition_expression(
                "(attribute_not_exists(accountId) OR accountId = :a) AND \
                 (attribute_not_exists(refundedAt) OR :b = :zero)",
            )
            .expression_attribute_values(":a", ddb::s(account))
            .expression_attribute_values(":full", ddb::n(full))
            .expression_attribute_values(":b", ddb::n(bytes))
            .expression_attribute_values(":zero", ddb::n(0))
            .build();
        Ok(self
            .transact(vec![
                TransactWriteItem::builder().put(put).build(),
                twi_update(add)?,
                twi_update(worth)?,
            ])
            .await?
            && bytes > 0)
    }

    async fn void_topup(
        &self,
        store: StoreName,
        original_id: &str,
        now: i64,
    ) -> Result<(), ApiError> {
        self.client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(txn_pk(store, original_id), TXN_SK)))
            .update_expression("SET refundedAt = if_not_exists(refundedAt, :now)")
            .expression_attribute_values(":now", ddb::n(now))
            .send()
            .await
            .map_err(ddb::sdk_err("commerce void top-up"))?;
        Ok(())
    }

    async fn refund_topup(
        &self,
        account: &str,
        store: StoreName,
        original_id: &str,
        now: i64,
    ) -> Result<Option<u64>, ApiError> {
        for _ in 0..5 {
            let Some(purch) = self
                .get(acct_pk(account), purch_sk(store, original_id))
                .await?
            else {
                return Ok(None);
            };
            if ddb::get_s(&purch, "state") != Some("credited") {
                return Ok(None);
            }
            let bytes: u64 = ddb::get_n(&purch, "bytes").unwrap_or(0);
            let balance = self.topups(account).await?;
            let taken = bytes.min(balance);
            let mark = self
                .update()
                .set_key(Some(ddb::key(
                    acct_pk(account),
                    purch_sk(store, original_id),
                )))
                .update_expression("SET #st = :r, refundedAt = :now")
                .condition_expression("#st = :c")
                .expression_attribute_names("#st", "state")
                .expression_attribute_values(":r", ddb::s("refunded"))
                .expression_attribute_values(":c", ddb::s("credited"))
                .expression_attribute_values(":now", ddb::n(now))
                .build();
            let take = self
                .update()
                .set_key(Some(ddb::key(acct_pk(account), TOPUP_SK)))
                .update_expression("SET balanceBytes = :after")
                .condition_expression(
                    "(attribute_not_exists(balanceBytes) AND :before = :zero) \
                     OR balanceBytes = :before",
                )
                .expression_attribute_values(":after", ddb::n(balance - taken))
                .expression_attribute_values(":before", ddb::n(balance))
                .expression_attribute_values(":zero", ddb::n(0))
                .build();
            let void = self
                .update()
                .set_key(Some(ddb::key(txn_pk(store, original_id), TXN_SK)))
                .update_expression("SET refundedAt = if_not_exists(refundedAt, :now)")
                .expression_attribute_values(":now", ddb::n(now))
                .build();
            if self
                .transact(vec![
                    twi_update(mark)?,
                    twi_update(take)?,
                    twi_update(void)?,
                ])
                .await?
            {
                return Ok(Some(taken));
            }
        }
        Err(ApiError::internal(
            "commerce refund top-up: too many conflicts",
        ))
    }

    async fn topup_purchases(&self, account: &str) -> Result<Vec<(StoreName, String)>, ApiError> {
        Ok(self
            .query_prefix(&acct_pk(account), "PURCH#")
            .await?
            .iter()
            .filter_map(|i| purch_key(ddb::get_s(i, ddb::SK)?))
            .collect())
    }

    async fn charged(&self, account: &str, month: &str, hub_id: &str) -> Result<u64, ApiError> {
        Ok(self
            .get(acct_pk(account), charge_sk(month, hub_id))
            .await?
            .and_then(|i| ddb::get_n(&i, "chargedBytes"))
            .unwrap_or(0))
    }

    async fn charge(
        &self,
        account: &str,
        month: &str,
        hub_id: &str,
        old: u64,
        new: u64,
        now: i64,
    ) -> Result<bool, ApiError> {
        if old == new {
            return Ok(true);
        }
        let set = self
            .update()
            .set_key(Some(ddb::key(acct_pk(account), charge_sk(month, hub_id))))
            .update_expression("SET chargedBytes = :new, updatedAt = :now, #ttl = :ttl")
            .condition_expression(
                "(attribute_not_exists(chargedBytes) AND :old = :zero) OR chargedBytes = :old",
            )
            .expression_attribute_names("#ttl", ddb::TTL)
            .expression_attribute_values(":new", ddb::n(new))
            .expression_attribute_values(":old", ddb::n(old))
            .expression_attribute_values(":zero", ddb::n(0))
            .expression_attribute_values(":now", ddb::n(now))
            .expression_attribute_values(":ttl", ddb::n(now + CHARGE_KEEP_SECS))
            .build();
        let key = Some(ddb::key(acct_pk(account), TOPUP_SK));
        let balance = if new > old {
            self.update()
                .set_key(key)
                .update_expression("SET balanceBytes = balanceBytes - :d")
                .condition_expression("balanceBytes >= :d")
                .expression_attribute_values(":d", ddb::n(new - old))
                .build()
        } else {
            self.update()
                .set_key(key)
                .update_expression("ADD balanceBytes :d")
                .expression_attribute_values(":d", ddb::n(old - new))
                .build()
        };
        self.transact(vec![twi_update(set)?, twi_update(balance)?])
            .await
    }

    async fn founder(&self) -> Result<FounderCount, ApiError> {
        Ok(self
            .get(FOUNDER_PK.into(), FOUNDER_SK)
            .await?
            .map(|i| FounderCount {
                count: ddb::get_n(&i, "count").unwrap_or(0),
                opened_at: ddb::get_n(&i, "openedAt"),
            })
            .unwrap_or_default())
    }

    async fn count_founder(&self, now: i64) -> Result<FounderCount, ApiError> {
        let out = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(ddb::key(FOUNDER_PK, FOUNDER_SK)))
            .update_expression("ADD #c :one SET openedAt = if_not_exists(openedAt, :now)")
            .expression_attribute_names("#c", "count")
            .expression_attribute_values(":one", ddb::n(1))
            .expression_attribute_values(":now", ddb::n(now))
            .return_values(ReturnValue::AllNew)
            .send()
            .await
            .map_err(ddb::sdk_err("commerce founder"))?;
        let item = out.attributes.unwrap_or_default();
        Ok(FounderCount {
            count: ddb::get_n(&item, "count").unwrap_or(0),
            opened_at: ddb::get_n(&item, "openedAt"),
        })
    }

    async fn stripe_customer(&self, account: &str) -> Result<Option<String>, ApiError> {
        Ok(self
            .get(acct_pk(account), STRIPE_SK)
            .await?
            .and_then(|i| ddb::get_s(&i, "customerId").map(str::to_string)))
    }

    async fn set_stripe_customer(
        &self,
        account: &str,
        customer: &str,
        now: i64,
    ) -> Result<(), ApiError> {
        let mut item = ddb::key(acct_pk(account), STRIPE_SK);
        item.insert("customerId".into(), ddb::s(customer));
        item.insert("updatedAt".into(), ddb::n(now));
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .send()
            .await
            .map_err(ddb::sdk_err("commerce stripe customer"))?;
        Ok(())
    }

    async fn event_handled(&self, store: StoreName, event_id: &str) -> Result<bool, ApiError> {
        Ok(self
            .get(event_pk(store, event_id), EVENT_SK)
            .await?
            .is_some())
    }

    async fn event_done(&self, store: StoreName, event_id: &str, now: i64) -> Result<(), ApiError> {
        let mut item = ddb::key(event_pk(store, event_id), EVENT_SK);
        item.insert("createdAt".into(), ddb::n(now));
        item.insert(ddb::TTL.into(), ddb::n(now + EVENT_KEEP_SECS));
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item))
            .send()
            .await
            .map_err(ddb::sdk_err("commerce event"))?;
        Ok(())
    }

    async fn purge(&self, account: &str, now: i64) -> Result<(), ApiError> {
        for r in self.rows(account).await? {
            self.release(r.store, &r.original_id, account, now).await?;
        }
        let credits = self
            .query_prefix(&acct_pk(account), "PURCH#")
            .await?
            .iter()
            .filter_map(credit_from)
            .collect();
        for (c, left) in left_of(credits, self.topups(account).await?) {
            self.release_topup(&c, left, account, now).await?;
        }
        ddb::delete_partition(&self.client, &self.table, &acct_pk(account)).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Product;
    use crate::rows::tests::{NOW, row};

    /// Scenarios every store must pass.
    pub(crate) async fn store_scenarios(s: &dyn CommerceStore) {
        let a = uuid::Uuid::now_v7().to_string();
        let b = uuid::Uuid::now_v7().to_string();
        let oid = format!("o-{}", uuid::Uuid::now_v7());

        // Rows.
        assert!(s.rows(&a).await.unwrap().is_empty());
        let r = row(Product::PlusMonthly, &oid);
        s.put_row(&a, &r).await.unwrap();
        let mut l = row(Product::Lifetime, &format!("{oid}-l"));
        l.store = StoreName::Google;
        s.put_row(&a, &l).await.unwrap();
        let mut got = s.rows(&a).await.unwrap();
        got.sort_by(|x, y| x.original_id.cmp(&y.original_id));
        assert_eq!(got, vec![r.clone(), l.clone()]);
        s.delete_row(&a, StoreName::Google, &l.original_id)
            .await
            .unwrap();
        assert_eq!(s.rows(&a).await.unwrap(), vec![r.clone()]);

        // Owners: first binder wins; rebind moves; release frees.
        assert_eq!(s.owner(StoreName::Apple, &oid).await.unwrap(), None);
        assert!(
            s.bind(StoreName::Apple, &oid, &a, "plus.monthly", NOW)
                .await
                .unwrap()
        );
        assert!(
            !s.bind(StoreName::Apple, &oid, &b, "plus.monthly", NOW)
                .await
                .unwrap()
        );
        assert!(
            !s.bind(StoreName::Apple, &oid, &a, "plus.monthly", NOW)
                .await
                .unwrap()
        );
        let o = s.owner(StoreName::Apple, &oid).await.unwrap().unwrap();
        assert_eq!(
            (o.account_id.as_deref(), o.product_id.as_str()),
            (Some(a.as_str()), "plus.monthly")
        );
        assert!(!s.rebind(StoreName::Apple, &oid, &b, &a, NOW).await.unwrap());
        assert!(s.rebind(StoreName::Apple, &oid, &a, &b, NOW).await.unwrap());
        s.release(StoreName::Apple, &oid, &a, NOW).await.unwrap(); // not a's any more
        assert_eq!(
            s.owner(StoreName::Apple, &oid)
                .await
                .unwrap()
                .unwrap()
                .account_id
                .as_deref(),
            Some(b.as_str())
        );
        s.release(StoreName::Apple, &oid, &b, NOW).await.unwrap();
        assert_eq!(
            s.owner(StoreName::Apple, &oid)
                .await
                .unwrap()
                .unwrap()
                .account_id,
            None
        );
        assert!(
            s.bind(StoreName::Apple, &oid, &a, "plus.monthly", NOW)
                .await
                .unwrap()
        );

        // Top-ups: credited once, refunded once (what's left of them).
        let t1 = format!("{oid}-t1");
        let t2 = format!("{oid}-t2");
        assert_eq!(s.topups(&a).await.unwrap(), 0);
        assert!(
            s.credit_topup(&a, StoreName::Apple, &t1, "relay.topup.10", 10, NOW)
                .await
                .unwrap()
        );
        assert!(
            !s.credit_topup(&a, StoreName::Apple, &t1, "relay.topup.10", 10, NOW)
                .await
                .unwrap()
        );
        assert!(
            s.credit_topup(&a, StoreName::Google, &t2, "relay.topup.10", 10, NOW)
                .await
                .unwrap()
        );
        assert_eq!(s.topups(&a).await.unwrap(), 20);
        let mut tp = s.topup_purchases(&a).await.unwrap();
        tp.sort_by(|x, y| x.1.cmp(&y.1));
        assert_eq!(
            tp,
            vec![
                (StoreName::Apple, t1.clone()),
                (StoreName::Google, t2.clone())
            ]
        );

        // Charges move the balance both ways, never below zero, never twice.
        let m = "2026-10";
        assert_eq!(s.charged(&a, m, "h1").await.unwrap(), 0);
        assert!(s.charge(&a, m, "h1", 0, 12, NOW).await.unwrap());
        assert_eq!(
            (
                s.charged(&a, m, "h1").await.unwrap(),
                s.topups(&a).await.unwrap()
            ),
            (12, 8)
        );
        assert!(
            !s.charge(&a, m, "h1", 0, 12, NOW).await.unwrap(),
            "stale old"
        );
        assert!(
            !s.charge(&a, m, "h1", 12, 21, NOW).await.unwrap(),
            "not covered"
        );
        assert!(s.charge(&a, m, "h1", 12, 20, NOW).await.unwrap());
        assert_eq!(s.topups(&a).await.unwrap(), 0);
        assert!(
            s.charge(&a, m, "h1", 20, 5, NOW).await.unwrap(),
            "given back"
        );
        assert_eq!(
            (
                s.charged(&a, m, "h1").await.unwrap(),
                s.topups(&a).await.unwrap()
            ),
            (5, 15)
        );
        assert_eq!(s.charged(&a, "2026-11", "h1").await.unwrap(), 0);

        // A refund takes what's left of the top-up.
        assert_eq!(
            s.refund_topup(&a, StoreName::Apple, &t1, NOW)
                .await
                .unwrap(),
            Some(10)
        );
        assert_eq!(
            s.refund_topup(&a, StoreName::Apple, &t1, NOW)
                .await
                .unwrap(),
            None
        );
        assert_eq!(s.topups(&a).await.unwrap(), 5);
        assert_eq!(
            s.refund_topup(&a, StoreName::Google, &t2, NOW)
                .await
                .unwrap(),
            Some(5)
        );
        assert_eq!(s.topups(&a).await.unwrap(), 0);
        assert_eq!(
            s.refund_topup(&a, StoreName::Google, "nope", NOW)
                .await
                .unwrap(),
            None
        );

        // Founder.
        let before = s.founder().await.unwrap();
        let after = s.count_founder(NOW).await.unwrap();
        assert_eq!(after.count, before.count + 1);
        assert!(after.opened_at.is_some());
        let again = s.count_founder(NOW + 99).await.unwrap();
        assert_eq!(again.opened_at, after.opened_at, "opened once");

        // Stripe: the account's customer, and events handled once.
        assert_eq!(s.stripe_customer(&a).await.unwrap(), None);
        s.set_stripe_customer(&a, "cus_1", NOW).await.unwrap();
        assert_eq!(
            s.stripe_customer(&a).await.unwrap().as_deref(),
            Some("cus_1")
        );
        let evt = format!("evt_{oid}");
        assert!(!s.event_handled(StoreName::Stripe, &evt).await.unwrap());
        s.event_done(StoreName::Stripe, &evt, NOW).await.unwrap();
        assert!(s.event_handled(StoreName::Stripe, &evt).await.unwrap());
        assert!(!s.event_handled(StoreName::Apple, &evt).await.unwrap());

        // Purge: rows, balance, charges and the Stripe customer go;
        // purchases are released.
        s.purge(&a, NOW).await.unwrap();
        assert_eq!(s.stripe_customer(&a).await.unwrap(), None);
        assert!(s.rows(&a).await.unwrap().is_empty());
        assert_eq!(s.topups(&a).await.unwrap(), 0);
        assert_eq!(s.charged(&a, m, "h1").await.unwrap(), 0);
        assert_eq!(
            s.owner(StoreName::Apple, &oid)
                .await
                .unwrap()
                .unwrap()
                .account_id,
            None
        );
        assert_eq!(
            s.owner(StoreName::Apple, &t1)
                .await
                .unwrap()
                .and_then(|o| o.account_id),
            None
        );

        // A top-up keeps what was used of it from one account to the next:
        // three of them, 17 of 30 used, the oldest first.
        let acct = |n: u8| format!("acct-{n}-{oid}");
        let tops: Vec<String> = (0..3).map(|i| format!("top-{i}-{oid}")).collect();
        for (i, t) in (0i64..).zip(&tops) {
            let at = NOW + i;
            assert!(
                s.bind(StoreName::Google, t, &acct(1), "relay.topup.10", at)
                    .await
                    .unwrap()
            );
            assert!(
                s.credit_topup(&acct(1), StoreName::Google, t, "relay.topup.10", 10, at)
                    .await
                    .unwrap()
            );
        }
        assert!(s.charge(&acct(1), m, "h1", 0, 17, NOW).await.unwrap());
        s.purge(&acct(1), NOW + 10).await.unwrap();
        let restore = async |to: &str, t: &str, at: i64| {
            assert!(
                s.bind(StoreName::Google, t, to, "relay.topup.10", at)
                    .await
                    .unwrap()
            );
            let before = s.topups(to).await.unwrap();
            s.credit_topup(to, StoreName::Google, t, "relay.topup.10", 10, at)
                .await
                .unwrap();
            s.topups(to).await.unwrap() - before
        };
        for (t, left) in tops.iter().zip([0, 3, 10]) {
            assert_eq!(restore(&acct(2), t, NOW + 20).await, left);
        }
        assert!(s.charge(&acct(2), m, "h1", 0, 4, NOW).await.unwrap());
        s.purge(&acct(2), NOW + 30).await.unwrap();
        // Refunded while nobody held it: nothing comes back.
        s.void_topup(StoreName::Google, &tops[1], NOW + 31)
            .await
            .unwrap();
        assert_eq!(restore(&acct(3), &tops[1], NOW + 40).await, 0);
        assert_eq!(restore(&acct(3), &tops[2], NOW + 40).await, 9);
        assert_eq!(s.topups(&acct(3)).await.unwrap(), 9);
    }

    #[test]
    fn a_top_up_released_before_its_worth_was_kept_gives_nothing() {
        let row = |pairs: &[(&str, i64)]| -> Item {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), ddb::n(*v)))
                .collect()
        };
        assert_eq!(worth_now(None, 10), 10);
        let fresh = row(&[("createdAt", 5), ("updatedAt", 5)]);
        assert_eq!(worth_now(Some(&fresh), 10), 10);
        let again = row(&[("createdAt", 5), ("updatedAt", 9)]);
        assert_eq!(worth_now(Some(&again), 10), 0);
        let kept = row(&[
            ("createdAt", 5),
            ("updatedAt", 9),
            ("creditedBytes", 10),
            ("usedBytes", 4),
        ]);
        assert_eq!(worth_now(Some(&kept), 10), 6);
    }

    #[tokio::test]
    async fn memory_store() {
        store_scenarios(&MemoryCommerce::new()).await;
    }

    #[tokio::test]
    #[ignore = "needs DynamoDB Local (make test-integration)"]
    async fn ddb_store() {
        let (client, tables) = camstead_aws::ddb::testing::isolated_tables().await;
        let store = DdbCommerce::new(client.clone(), tables.commerce.clone());
        store_scenarios(&store).await;
        ddb::drop_tables(&client, &tables).await;
    }

    #[test]
    fn keys() {
        assert_eq!(ent_sk(StoreName::Google, "abc"), "ENT#google#abc");
        assert_eq!(
            purch_key("PURCH#apple#200#x"),
            Some((StoreName::Apple, "200#x".into()))
        );
        assert_eq!(purch_key("ENT#apple#1"), None);
        assert_eq!(charge_sk("2026-10", "h"), "CHARGE#2026-10#h");
    }
}
