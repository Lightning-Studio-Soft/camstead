//! Dings and motion, from the account's event history.
//!
//! ring-client-api receives them as pushes (it registers with Firebase as
//! Ring's Android app) and used to poll for them (`dings/active`, removed
//! since). The hub polls each location's event history
//! (`locations/{id}/events`, ring-client-api's `location.ts`) every few
//! seconds, one poll per location shared by its cameras; the first read
//! only marks what's there already. A ding is a 5 s `visitor` pulse;
//! motion is `motion` (and `person` where Ring's vision says so) for 15 s,
//! longer while new events come.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::driver::DriverError;
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::debug;

use crate::api::{self, Event};
use crate::auth::Account;

pub const DING_PULSE: Duration = Duration::from_secs(5);
pub const MOTION_HOLD: Duration = Duration::from_secs(15);
/// How often a location's history is read.
pub const POLL_EVERY: Duration = Duration::from_secs(5);
/// Event ids remembered per location (more than one read returns).
const SEEN: usize = 200;

/// What a location's poll says.
#[derive(Debug, Clone)]
pub enum Item {
    Event(Event),
    /// The poll stopped (Ring refused the sign-in, or didn't answer):
    /// every camera's event stream ends and the hub subscribes again.
    Down(DriverError),
}

/// The polls running, one per account and location.
#[derive(Default)]
pub struct Feeds {
    running: Mutex<HashMap<String, Running>>,
}

struct Running {
    tx: broadcast::Sender<Item>,
    /// `None` until the first read; then `Ok`, or why it failed.
    ready: watch::Receiver<Option<Result<(), DriverError>>>,
}

impl Feeds {
    /// A camera's view of its location's events, once the poll has read
    /// what's there already (so what happens next isn't taken for old).
    /// The poll starts with the first camera and stops after the last.
    pub async fn subscribe(
        self: &Arc<Self>,
        key: &str,
        account: Arc<Account>,
        location: &str,
        every: Duration,
    ) -> Result<broadcast::Receiver<Item>, DriverError> {
        let (rx, mut ready) = {
            let mut map = self.running.lock().expect("poisoned");
            match map.get(key) {
                Some(r) => (r.tx.subscribe(), r.ready.clone()),
                None => {
                    let (tx, rx) = broadcast::channel(64);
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
                    let location = location.to_string();
                    tokio::spawn(async move {
                        poll(&account, &location, &tx, &ready_tx, every).await;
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
            .map_err(|_| DriverError::Offline("Ring's events stopped".into()))?
            .clone();
        first.expect("waited for it")?;
        Ok(rx)
    }

    /// Polls running now (tests).
    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

async fn poll(
    account: &Account,
    location: &str,
    tx: &broadcast::Sender<Item>,
    ready: &watch::Sender<Option<Result<(), DriverError>>>,
    every: Duration,
) {
    let mut seen: VecDeque<String> = VecDeque::new();
    let mut first = true;
    loop {
        if !first && tx.receiver_count() == 0 {
            return;
        }
        match api::events(account, location).await {
            Ok(events) => {
                // Oldest first, as they happened.
                for e in events.into_iter().rev() {
                    if e.ding_id_str.is_empty() || seen.contains(&e.ding_id_str) {
                        continue;
                    }
                    seen.push_back(e.ding_id_str.clone());
                    if seen.len() > SEEN {
                        seen.pop_front();
                    }
                    if !first {
                        debug!(device = e.doorbot_id, kind = %e.kind, "Ring event");
                        let _ = tx.send(Item::Event(e));
                    }
                }
                if first {
                    let _ = ready.send(Some(Ok(())));
                }
                first = false;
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
    /// Takes `e`; whether the detections changed.
    pub fn event(&mut self, e: &Event, now: Instant) -> bool {
        let before = self.current();
        let mut hold = |d: Detection, for_: Duration| {
            let t = self.until.entry(d).or_insert(now);
            *t = (*t).max(now + for_);
        };
        match e.kind.as_str() {
            "ding" => hold(Detection::Visitor, DING_PULSE),
            "motion" => {
                hold(Detection::Motion, MOTION_HOLD);
                if e.person() {
                    hold(Detection::Person, MOTION_HOLD);
                }
            }
            // A live view, a linked event, a knock: nothing detected.
            _ => {}
        }
        self.current() != before
    }

    /// Drops what ran out; whether the detections changed.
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

    fn ev(kind: &str, person: bool) -> Event {
        serde_json::from_value(json!({
            "ding_id_str": "1", "doorbot_id": 30, "kind": kind, "created_at": "2026-10-21T18:00:00Z",
            "cv_properties": {"person_detected": person}
        }))
        .unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn a_ding_is_a_short_visitor_pulse_and_motion_holds() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert!(t.event(&ev("ding", false), now));
        assert_eq!(t.current(), BTreeSet::from([Detection::Visitor]));
        assert!(t.event(&ev("motion", true), now));
        assert_eq!(
            t.current(),
            BTreeSet::from([Detection::Visitor, Detection::Motion, Detection::Person])
        );
        assert!(!t.event(&ev("on_demand", false), now), "a live view isn't an event");
        assert!(t.tick(now + DING_PULSE + Duration::from_millis(1)));
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion, Detection::Person]));
        // More motion holds it longer.
        assert!(!t.event(&ev("motion", false), now + Duration::from_secs(10)));
        assert!(t.tick(now + MOTION_HOLD + Duration::from_secs(1)), "the person ran out");
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion]));
        assert!(t.tick(now + Duration::from_secs(10) + MOTION_HOLD + Duration::from_millis(1)));
        assert!(t.current().is_empty());
    }
}
