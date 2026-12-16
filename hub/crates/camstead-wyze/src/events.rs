//! Motion, people and doorbell presses, from Wyze's event list.
//!
//! Wyze pushes only to its own app (FCM, APNs); every third-party client
//! polls `get_event_list` (wyze-sdk, wyzeapy, docker-wyze-bridge), and so
//! does the hub: one poll per account for all its cameras, every
//! [`POLL_EVERY`], shared by them; the first read only marks what's there.
//! An event is held as its detections for 15 s (a press as a 5 s
//! `visitor`). Events come once Wyze has them (its cameras upload a clip
//! first), so later than in Wyze's app; while Wyze says its rate window is
//! nearly used up the poll waits for it ([`crate::auth::Account::hold`]).

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::driver::DriverError;
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::debug;

use crate::api::{self, ApiError, Event};
use crate::auth::{Account, AuthError, now_ms};

pub const DING_PULSE: Duration = Duration::from_secs(5);
pub const MOTION_HOLD: Duration = Duration::from_secs(15);
/// How often the account's events are read.
pub const POLL_EVERY: Duration = Duration::from_secs(10);
const SEEN: usize = 400;
/// How far back each read looks past the newest event it saw (Wyze adds
/// an event once its clip is up, a little after its time).
const OVERLAP_MS: u64 = 120_000;

#[derive(Debug, Clone)]
pub enum Item {
    Event(Event),
    Down(DriverError),
}

/// The cameras one account's poll reads.
#[derive(Default)]
pub struct Feeds {
    running: Mutex<HashMap<String, Running>>,
}

struct Running {
    tx: broadcast::Sender<Item>,
    ready: watch::Receiver<Option<Result<(), DriverError>>>,
    macs: Arc<Mutex<BTreeSet<String>>>,
}

impl Feeds {
    /// A camera's view of its account's events, once the poll has read
    /// what's there already.
    pub async fn subscribe(
        self: &Arc<Self>,
        key: &str,
        mac: &str,
        account: Arc<Account>,
        every: Duration,
    ) -> Result<broadcast::Receiver<Item>, DriverError> {
        let (rx, mut ready) = {
            let mut map = self.running.lock().expect("poisoned");
            match map.get(key) {
                Some(r) => {
                    r.macs.lock().expect("poisoned").insert(mac.to_string());
                    (r.tx.subscribe(), r.ready.clone())
                }
                None => {
                    let (tx, rx) = broadcast::channel(64);
                    let (ready_tx, ready) = watch::channel(None);
                    let macs = Arc::new(Mutex::new(BTreeSet::from([mac.to_string()])));
                    map.insert(
                        key.to_string(),
                        Running {
                            tx: tx.clone(),
                            ready: ready.clone(),
                            macs: Arc::clone(&macs),
                        },
                    );
                    let feeds = Arc::clone(self);
                    let key = key.to_string();
                    tokio::spawn(async move {
                        poll(&account, &tx, &ready_tx, &macs, every).await;
                        let mut map = feeds.running.lock().expect("poisoned");
                        if map.get(&key).is_some_and(|r| r.tx.same_channel(&tx)) {
                            map.remove(&key);
                        }
                    });
                    (rx, ready)
                }
            }
        };
        let first = ready
            .wait_for(Option::is_some)
            .await
            .map_err(|_| DriverError::Offline("Wyze's events stopped".into()))?
            .clone();
        first.expect("waited for it")?;
        Ok(rx)
    }

    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

async fn poll(
    account: &Account,
    tx: &broadcast::Sender<Item>,
    ready: &watch::Sender<Option<Result<(), DriverError>>>,
    macs: &Mutex<BTreeSet<String>>,
    every: Duration,
) {
    let mut seen: VecDeque<String> = VecDeque::new();
    let mut since = now_ms().saturating_sub(10 * 60_000);
    let mut first = true;
    loop {
        if !first && tx.receiver_count() == 0 {
            return;
        }
        let list: Vec<String> = macs.lock().expect("poisoned").iter().cloned().collect();
        // A quiet account doesn't widen the window: ten minutes at most.
        since = since.max(now_ms().saturating_sub(10 * 60_000));
        let begin = since.saturating_sub(OVERLAP_MS);
        match api::events(account, &list, begin, now_ms() + 60_000).await {
            Ok(mut events) => {
                events.sort_by_key(|e| e.ts);
                for e in events {
                    since = since.max(e.ts);
                    if seen.contains(&e.id) {
                        continue;
                    }
                    seen.push_back(e.id.clone());
                    if seen.len() > SEEN {
                        seen.pop_front();
                    }
                    if !first {
                        debug!(value = %e.value, tags = ?e.tags, "Wyze event");
                        let _ = tx.send(Item::Event(e));
                    }
                }
                if first {
                    let _ = ready.send(Some(Ok(())));
                }
                first = false;
            }
            // Held back by Wyze: wait it out, the cameras stay as they are.
            Err(ApiError::Auth(AuthError::RateLimited(secs))) if !first => {
                let wait = Duration::from_secs(u64::from(secs.unwrap_or(60)));
                debug!(seconds = wait.as_secs(), "Wyze's events wait for its rate window");
                tokio::time::sleep(wait.max(every)).await;
                continue;
            }
            Err(e) => {
                let e: DriverError = e.into();
                if first {
                    let _ = ready.send(Some(Err(e.clone())));
                }
                let _ = tx.send(Item::Down(e));
                return;
            }
        }
        tokio::time::sleep(every).await;
    }
}

/// One camera's detections from its events.
#[derive(Debug, Default)]
pub struct Tracker {
    until: HashMap<Detection, Instant>,
}

impl Tracker {
    pub fn event(&mut self, e: &Event, now: Instant) -> bool {
        let before = self.current();
        for d in e.detections() {
            let hold = if d == Detection::Visitor { DING_PULSE } else { MOTION_HOLD };
            let t = self.until.entry(d).or_insert(now);
            *t = (*t).max(now + hold);
        }
        self.current() != before
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let n = self.until.len();
        self.until.retain(|_, t| *t > now);
        self.until.len() != n
    }

    pub fn current(&self) -> BTreeSet<Detection> {
        self.until.keys().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(value: &str, tags: serde_json::Value) -> Event {
        Event::from_json(&json!({"event_id": "e", "device_mac": "2CAA8E000001", "event_ts": 1, "event_value": value, "tag_list": tags}))
            .unwrap()
    }

    #[test]
    fn a_press_is_a_short_visitor_and_motion_lasts() {
        let t0 = Instant::now();
        let mut t = Tracker::default();
        assert!(t.event(&event("10", json!([])), t0));
        assert!(t.event(&event("1", json!([101])), t0));
        assert_eq!(
            t.current(),
            BTreeSet::from([Detection::Visitor, Detection::Motion, Detection::Person])
        );
        assert!(t.tick(t0 + DING_PULSE + Duration::from_millis(1)));
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion, Detection::Person]));
        assert!(t.tick(t0 + MOTION_HOLD + Duration::from_millis(1)));
        assert!(t.current().is_empty());
        assert!(!t.event(&event("2", json!([])), t0), "a sound alone changes nothing");
    }
}
