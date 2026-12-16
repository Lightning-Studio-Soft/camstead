//! What Cloud AI keeps (ADR 0116 "Privacy"): per home the switch, per
//! described event its metadata and caption (30 days, never a picture),
//! per home and day the summary, per account and UTC day the usage, and
//! the open summary batches. DynamoDB on the cloud (`ddb.rs`), memory for
//! tests and the local server.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use async_trait::async_trait;
use camstead_domain::ai::AiLimits;
use camstead_platform::error::ApiError;
use serde::{Deserialize, Serialize};

use crate::anthropic::Usage;

/// A home's AI switch (owner only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeAi {
    pub hub_id: String,
    /// The account that turned it on; AI is off if the hub changed hands.
    pub account: String,
    pub enabled: bool,
    pub utc_offset_minutes: i32,
    pub updated_ms: i64,
}

/// A described event: metadata and the caption, nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiEvent {
    pub hub_id: String,
    pub account: String,
    pub event_id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub kind: String,
    pub at_ms: i64,
    /// `None` when the model declined or was down; the event still counts.
    pub caption: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The moment's other events: they share the caption, and this row is
    /// all that counts them (ADR 0123).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// The camera's events by kind since its last row that weren't sent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skipped: BTreeMap<String, u32>,
    /// When the store may forget it (epoch seconds).
    pub expires: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSummary {
    pub hub_id: String,
    /// The account it was written for (the hub's owner then). Only that
    /// account reads it; a row from before this field (empty) is nobody's.
    #[serde(default)]
    pub account: String,
    pub day: String,
    pub text: String,
    pub events: u32,
    pub updated_ms: i64,
    pub expires: i64,
}

/// One account's use on one UTC day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayUsage {
    pub described: u32,
    /// Of `described`, those of busy kinds (ADR 0123 §4).
    #[serde(default)]
    pub busy_described: u32,
    pub questions: u32,
    pub summaries: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// Billionths of a dollar.
    pub nano_usd: u64,
    /// Of `nano_usd`, what describing busy kinds cost.
    #[serde(default)]
    pub busy_nano_usd: u64,
}

impl DayUsage {
    pub fn tokens(&mut self, u: &Usage, batch: bool) {
        self.input_tokens += u.input_tokens;
        self.output_tokens += u.output_tokens;
        self.cache_read_tokens += u.cache_read_input_tokens;
        self.cache_write_tokens += u.cache_creation_input_tokens;
        self.nano_usd += u.nano_usd(batch);
    }

    pub fn add(&mut self, d: &DayUsage) {
        self.described += d.described;
        self.busy_described += d.busy_described;
        self.questions += d.questions;
        self.summaries += d.summaries;
        self.input_tokens += d.input_tokens;
        self.output_tokens += d.output_tokens;
        self.cache_read_tokens += d.cache_read_tokens;
        self.cache_write_tokens += d.cache_write_tokens;
        self.nano_usd += d.nano_usd;
        self.busy_nano_usd += d.busy_nano_usd;
    }

    /// Whether one more `what` stays within `limits`.
    pub fn allows(&self, what: Counted, limits: &AiLimits) -> bool {
        self.nano_usd < limits.spend_nano_usd
            && match what {
                Counted::Described { busy } => {
                    self.described < limits.descriptions
                        && (!busy
                            || (self.busy_described < limits.busy_descriptions()
                                && self.busy_nano_usd < limits.busy_spend()))
                }
                Counted::Question => self.questions < limits.questions,
            }
    }
}

/// What [`AiStore::reserve`] counts against a daily cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    /// A description; `busy`: of a busy kind, which may use only part of
    /// the day (ADR 0123 §4).
    Described {
        busy: bool,
    },
    Question,
}

impl Counted {
    /// The usage field (and its DynamoDB attribute).
    pub fn field(self) -> &'static str {
        match self {
            Counted::Described { .. } => "described",
            Counted::Question => "questions",
        }
    }

    pub fn busy(self) -> bool {
        self == Counted::Described { busy: true }
    }

    /// The counters it moves.
    fn of(self, u: &mut DayUsage) -> Vec<&mut u32> {
        match self {
            Counted::Described { busy: false } => vec![&mut u.described],
            Counted::Described { busy: true } => vec![&mut u.described, &mut u.busy_described],
            Counted::Question => vec![&mut u.questions],
        }
    }
}

/// A summary batch sent and not yet collected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingBatch {
    pub id: String,
    pub created_ms: i64,
    /// `custom_id` → (hub, day, account, events), to file each result.
    pub items: Vec<BatchItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchItem {
    pub custom_id: String,
    pub hub_id: String,
    pub account: String,
    pub day: String,
    pub events: u32,
}

#[async_trait]
pub trait AiStore: Send + Sync {
    async fn home(&self, hub_id: &str) -> Result<Option<HomeAi>, ApiError>;
    async fn put_home(&self, home: &HomeAi) -> Result<(), ApiError>;
    /// Every home with AI on (the summary job).
    async fn enabled_homes(&self) -> Result<Vec<HomeAi>, ApiError>;
    async fn homes_of(&self, account: &str) -> Result<Vec<HomeAi>, ApiError>;

    async fn add_event(&self, event: &AiEvent) -> Result<(), ApiError>;
    /// A hub's events with `from_ms <= at < to_ms`, newest first.
    async fn events(
        &self,
        hub_id: &str,
        from_ms: i64,
        to_ms: i64,
        limit: usize,
    ) -> Result<Vec<AiEvent>, ApiError>;

    async fn summary(&self, hub_id: &str, day: &str) -> Result<Option<StoredSummary>, ApiError>;
    async fn put_summary(&self, summary: &StoredSummary) -> Result<(), ApiError>;

    /// Adds `delta` to the account's day and returns the new total.
    async fn add_usage(
        &self,
        account: &str,
        day: &str,
        delta: &DayUsage,
    ) -> Result<DayUsage, ApiError>;
    async fn usage(&self, account: &str, day: &str) -> Result<DayUsage, ApiError>;
    /// Counts one `what` on the account's day only while `limits` allow it
    /// ([`DayUsage::allows`]), in one conditional write, so parallel calls
    /// never pass a cap. `None` when capped (nothing counted).
    async fn reserve(
        &self,
        account: &str,
        day: &str,
        what: Counted,
        limits: &AiLimits,
    ) -> Result<Option<DayUsage>, ApiError>;
    /// Gives back one `what` reserved on the day (the call it was for
    /// failed). Never below zero.
    async fn release(&self, account: &str, day: &str, what: Counted) -> Result<(), ApiError>;

    async fn put_batch(&self, batch: &PendingBatch) -> Result<(), ApiError>;
    async fn batches(&self) -> Result<Vec<PendingBatch>, ApiError>;
    async fn delete_batch(&self, id: &str) -> Result<(), ApiError>;

    /// Account deletion: its homes' switches, events and summaries, and
    /// its usage.
    async fn purge_account(&self, account: &str) -> Result<(), ApiError>;
}

#[derive(Default)]
struct Mem {
    homes: HashMap<String, HomeAi>,
    /// hub → (at_ms, event id) → event
    events: HashMap<String, BTreeMap<(i64, String), AiEvent>>,
    summaries: HashMap<(String, String), StoredSummary>,
    usage: HashMap<(String, String), DayUsage>,
    batches: BTreeMap<String, PendingBatch>,
}

#[derive(Default)]
pub struct MemoryAiStore(Mutex<Mem>);

impl MemoryAiStore {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Mem>, ApiError> {
        self.0
            .lock()
            .map_err(|_| ApiError::internal("ai store poisoned"))
    }
}

#[async_trait]
impl AiStore for MemoryAiStore {
    async fn home(&self, hub_id: &str) -> Result<Option<HomeAi>, ApiError> {
        Ok(self.lock()?.homes.get(hub_id).cloned())
    }

    async fn put_home(&self, home: &HomeAi) -> Result<(), ApiError> {
        self.lock()?.homes.insert(home.hub_id.clone(), home.clone());
        Ok(())
    }

    async fn enabled_homes(&self) -> Result<Vec<HomeAi>, ApiError> {
        let mut v: Vec<_> = self
            .lock()?
            .homes
            .values()
            .filter(|h| h.enabled)
            .cloned()
            .collect();
        v.sort_by(|a, b| a.hub_id.cmp(&b.hub_id));
        Ok(v)
    }

    async fn homes_of(&self, account: &str) -> Result<Vec<HomeAi>, ApiError> {
        let mut v: Vec<_> = self
            .lock()?
            .homes
            .values()
            .filter(|h| h.account == account)
            .cloned()
            .collect();
        v.sort_by(|a, b| a.hub_id.cmp(&b.hub_id));
        Ok(v)
    }

    async fn add_event(&self, event: &AiEvent) -> Result<(), ApiError> {
        let mut m = self.lock()?;
        let hub = m.events.entry(event.hub_id.clone()).or_default();
        hub.retain(|_, e| e.event_id != event.event_id);
        hub.insert((event.at_ms, event.event_id.clone()), event.clone());
        Ok(())
    }

    async fn events(
        &self,
        hub_id: &str,
        from_ms: i64,
        to_ms: i64,
        limit: usize,
    ) -> Result<Vec<AiEvent>, ApiError> {
        let m = self.lock()?;
        Ok(m.events
            .get(hub_id)
            .map(|h| {
                h.range((from_ms, String::new())..(to_ms, String::new()))
                    .rev()
                    .take(limit)
                    .map(|(_, e)| e.clone())
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn summary(&self, hub_id: &str, day: &str) -> Result<Option<StoredSummary>, ApiError> {
        Ok(self
            .lock()?
            .summaries
            .get(&(hub_id.to_string(), day.to_string()))
            .cloned())
    }

    async fn put_summary(&self, summary: &StoredSummary) -> Result<(), ApiError> {
        self.lock()?.summaries.insert(
            (summary.hub_id.clone(), summary.day.clone()),
            summary.clone(),
        );
        Ok(())
    }

    async fn add_usage(
        &self,
        account: &str,
        day: &str,
        delta: &DayUsage,
    ) -> Result<DayUsage, ApiError> {
        let mut m = self.lock()?;
        let u = m
            .usage
            .entry((account.to_string(), day.to_string()))
            .or_default();
        u.add(delta);
        Ok(*u)
    }

    async fn usage(&self, account: &str, day: &str) -> Result<DayUsage, ApiError> {
        Ok(self
            .lock()?
            .usage
            .get(&(account.to_string(), day.to_string()))
            .copied()
            .unwrap_or_default())
    }

    async fn reserve(
        &self,
        account: &str,
        day: &str,
        what: Counted,
        limits: &AiLimits,
    ) -> Result<Option<DayUsage>, ApiError> {
        let mut m = self.lock()?;
        let u = m
            .usage
            .entry((account.to_string(), day.to_string()))
            .or_default();
        if !u.allows(what, limits) {
            return Ok(None);
        }
        for n in what.of(u) {
            *n += 1;
        }
        Ok(Some(*u))
    }

    async fn release(&self, account: &str, day: &str, what: Counted) -> Result<(), ApiError> {
        let mut m = self.lock()?;
        if let Some(u) = m.usage.get_mut(&(account.to_string(), day.to_string())) {
            for n in what.of(u) {
                *n = n.saturating_sub(1);
            }
        }
        Ok(())
    }

    async fn put_batch(&self, batch: &PendingBatch) -> Result<(), ApiError> {
        self.lock()?.batches.insert(batch.id.clone(), batch.clone());
        Ok(())
    }

    async fn batches(&self) -> Result<Vec<PendingBatch>, ApiError> {
        Ok(self.lock()?.batches.values().cloned().collect())
    }

    async fn delete_batch(&self, id: &str) -> Result<(), ApiError> {
        self.lock()?.batches.remove(id);
        Ok(())
    }

    async fn purge_account(&self, account: &str) -> Result<(), ApiError> {
        let mut m = self.lock()?;
        let hubs: Vec<String> = m
            .homes
            .values()
            .filter(|h| h.account == account)
            .map(|h| h.hub_id.clone())
            .collect();
        for hub in &hubs {
            m.homes.remove(hub);
            m.summaries.retain(|(h, _), _| h != hub);
        }
        m.summaries.retain(|_, s| s.account != account);
        for events in m.events.values_mut() {
            events.retain(|_, e| e.account != account);
        }
        m.usage.retain(|(a, _), _| a != account);
        Ok(())
    }
}
