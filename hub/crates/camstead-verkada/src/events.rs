//! Motion, people and vehicles, from Verkada's events (`GET /v2/events`).
//!
//! Verkada pushes events only to webhooks, which need an address on the
//! internet with a CA-signed certificate; the hub has none, so it reads the
//! events instead: one poll per organization shared by its cameras, every
//! 10 s (6 of the organization's 1,000 requests a minute), from a little
//! before the last read (events reach the API late), each event once (by
//! its `event_id`). The first read only marks what's there.
//!
//! What an event means: `motion` is motion for 15 s, with a person or a
//! vehicle when its detected objects name one; `person_of_interest`,
//! `crowd` and `loitering` are a person; `license_plate_of_interest` a
//! vehicle; `line_crossing` motion with its objects. Verkada makes events
//! for the alert rules the organization set in Command: a camera without
//! one may send none. Events come later than in Verkada's app.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::clock::Clock;
use camstead_core::driver::DriverError;
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::{debug, warn};

use crate::api::{self, Event};
use crate::auth::{Account, ApiError};

pub const MOTION_HOLD: Duration = Duration::from_secs(15);
/// How often an organization's events are read.
pub const POLL_EVERY: Duration = Duration::from_secs(10);
/// Each read goes back this far before the last one.
const OVERLAP: chrono::TimeDelta = chrono::TimeDelta::seconds(120);
/// Pages a read follows at most.
const PAGES: usize = 5;
const LIMIT: u32 = 200;
const SEEN: usize = 2000;

#[derive(Debug, Clone)]
pub enum Item {
    Event(Event),
    Down(DriverError),
}

/// What an event means.
pub fn detections(e: &Event) -> BTreeSet<Detection> {
    let objects = e.objects();
    let mut out = BTreeSet::new();
    match e.event_type.to_ascii_lowercase().as_str() {
        "motion" | "line_crossing" => {
            out.insert(Detection::Motion);
        }
        "person_of_interest" | "crowd" | "loitering" => {
            out.insert(Detection::Motion);
            out.insert(Detection::Person);
        }
        "license_plate_of_interest" => {
            out.insert(Detection::Motion);
            out.insert(Detection::Vehicle);
        }
        _ => return out,
    }
    for o in objects {
        match o.as_str() {
            "person" | "people" | "human" => {
                out.insert(Detection::Person);
            }
            "vehicle" | "car" | "truck" => {
                out.insert(Detection::Vehicle);
            }
            _ => {}
        }
    }
    out
}

#[derive(Default)]
pub struct Feeds {
    running: Mutex<HashMap<String, Running>>,
}

struct Running {
    tx: broadcast::Sender<Item>,
    ready: watch::Receiver<Option<Result<(), DriverError>>>,
}

impl Feeds {
    /// A camera's view of its organization's events, once the poll has read
    /// what's there already.
    pub async fn subscribe(
        self: &Arc<Self>,
        key: &str,
        account: Arc<Account>,
        every: Duration,
        clock: Arc<dyn Clock>,
    ) -> Result<broadcast::Receiver<Item>, DriverError> {
        let (rx, mut ready) = {
            let mut map = self.running.lock().expect("poisoned");
            match map.get(key) {
                Some(r) => (r.tx.subscribe(), r.ready.clone()),
                None => {
                    let (tx, rx) = broadcast::channel(256);
                    let (ready_tx, ready) = watch::channel(None);
                    map.insert(
                        key.to_string(),
                        Running {
                            tx: tx.clone(),
                            ready: ready.clone(),
                        },
                    );
                    let feeds = Arc::clone(self);
                    let key = key.to_string();
                    tokio::spawn(async move {
                        poll(&account, &tx, &ready_tx, every, clock.as_ref()).await;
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
            .map_err(|_| DriverError::Offline("Verkada's events stopped".into()))?
            .clone();
        first.expect("waited for it")?;
        Ok(rx)
    }

    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

/// One read: every page from `since`.
async fn read(account: &Account, since: chrono::DateTime<chrono::Utc>) -> Result<Vec<Event>, ApiError> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..PAGES {
        let page = api::events(account, since, cursor.as_deref(), LIMIT).await?;
        let n = page.items.len();
        out.extend(page.items);
        match page.cursor {
            Some(c) if n > 0 && cursor.as_deref() != Some(c.as_str()) => cursor = Some(c),
            _ => break,
        }
    }
    Ok(out)
}

async fn poll(
    account: &Account,
    tx: &broadcast::Sender<Item>,
    ready: &watch::Sender<Option<Result<(), DriverError>>>,
    every: Duration,
    clock: &dyn Clock,
) {
    let mut seen_order: VecDeque<String> = VecDeque::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut first = true;
    let mut last_read = clock.now();
    loop {
        if !first && tx.receiver_count() == 0 {
            return;
        }
        let now = clock.now();
        match read(account, last_read.min(now) - OVERLAP).await {
            Ok(mut events) => {
                last_read = now;
                events.sort_by(|a, b| a.timestamp.cmp(&b.timestamp));
                for e in events {
                    if !seen.insert(e.event_id.clone()) {
                        continue;
                    }
                    seen_order.push_back(e.event_id.clone());
                    if seen_order.len() > SEEN
                        && let Some(old) = seen_order.pop_front()
                    {
                        seen.remove(&old);
                    }
                    if !first {
                        debug!(event = %e.event_type, "a Verkada event");
                        let _ = tx.send(Item::Event(e));
                    }
                }
                if first {
                    let _ = ready.send(Some(Ok(())));
                }
                first = false;
            }
            // Over the rate limit: this read is skipped, the next comes later.
            Err(ApiError::Slow) if !first => {
                warn!("Verkada's rate limit: a read of its events skipped");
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
        for d in detections(e) {
            let t = self.until.entry(d).or_insert(now);
            *t = (*t).max(now + MOTION_HOLD);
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

    fn event(kind: &str, objects: &[&str]) -> Event {
        serde_json::from_value(json!({
            "event_id": "e", "device_id": "a1", "event_type": kind,
            "timestamp": "2026-10-23T01:02:03Z", "event_info": {"detected_objects": objects}
        }))
        .unwrap()
    }

    #[test]
    fn what_an_event_means() {
        use Detection::*;
        assert_eq!(detections(&event("motion", &[])), BTreeSet::from([Motion]));
        assert_eq!(detections(&event("motion", &["person"])), BTreeSet::from([Motion, Person]));
        assert_eq!(
            detections(&event("motion", &["vehicle", "animal"])),
            BTreeSet::from([Motion, Vehicle])
        );
        assert_eq!(detections(&event("person_of_interest", &[])), BTreeSet::from([Motion, Person]));
        assert_eq!(
            detections(&event("license_plate_of_interest", &[])),
            BTreeSet::from([Motion, Vehicle])
        );
        assert!(detections(&event("camera_offline", &[])).is_empty());
        assert!(detections(&event("tamper", &["person"])).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_detection_holds_then_ends() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert!(t.event(&event("motion", &["person"]), now));
        assert!(!t.event(&event("motion", &[]), now), "nothing new");
        assert!(!t.tick(now + Duration::from_secs(10)));
        assert!(t.tick(now + MOTION_HOLD + Duration::from_millis(1)));
        assert!(t.current().is_empty());
    }
}
