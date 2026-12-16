//! Motion and doorbell presses, from the account's clips.
//!
//! Blink pushes nothing to third parties; blinkpy polls the clips changed
//! since its last read (`media/changed`, every 30 s by default) and so does
//! the hub, one poll per account shared by its cameras; the first read only
//! marks what's there. A clip of a camera is motion (`source` `pir`) for
//! 15 s; a doorbell's clip from a press (a `source` that names a press or a
//! ring: unverified, no reference tells) is a 5 s `visitor`. Snapshots and
//! live views make clips too: they're left out. Clips arrive once Blink has
//! them, so events come later than on Blink's app.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::driver::DriverError;
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::debug;

use crate::api::{self, Media};
use crate::auth::Account;

pub const DING_PULSE: Duration = Duration::from_secs(5);
pub const MOTION_HOLD: Duration = Duration::from_secs(15);
/// How often the clips are read (blinkpy's default refresh).
pub const POLL_EVERY: Duration = Duration::from_secs(30);
const SEEN: usize = 200;
/// Where the first read starts (only marks what's there).
const FIRST_SINCE: &str = "2020-01-01T00:00:00+0000";

#[derive(Debug, Clone)]
pub enum Item {
    Clip(Media),
    Down(DriverError),
}

/// What a clip means.
pub fn detection(m: &Media) -> Option<Detection> {
    let source = m.source.to_ascii_lowercase();
    if m.deleted || matches!(source.as_str(), "snapshot" | "liveview" | "live_view" | "manual" | "thumbnail") {
        return None;
    }
    if ["button", "press", "ring", "doorbell"].iter().any(|s| source.contains(s)) {
        return Some(Detection::Visitor);
    }
    Some(Detection::Motion)
}

/// `since` for the next read: the newest clip's time, as Blink writes it.
fn since_of(created_at: &str) -> Option<String> {
    let t = chrono::DateTime::parse_from_rfc3339(created_at.trim()).ok()?;
    Some(t.to_utc().format("%Y-%m-%dT%H:%M:%S+0000").to_string())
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
    /// A camera's view of its account's clips, once the poll has read what's
    /// there already.
    pub async fn subscribe(
        self: &Arc<Self>,
        key: &str,
        account: Arc<Account>,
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
                    tokio::spawn(async move {
                        poll(&account, &tx, &ready_tx, every).await;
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
            .map_err(|_| DriverError::Offline("Blink's clips stopped".into()))?
            .clone();
        first.expect("waited for it")?;
        Ok(rx)
    }

    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

async fn poll(account: &Account, tx: &broadcast::Sender<Item>, ready: &watch::Sender<Option<Result<(), DriverError>>>, every: Duration) {
    let mut seen: VecDeque<u64> = VecDeque::new();
    let mut since = FIRST_SINCE.to_string();
    let mut first = true;
    loop {
        if !first && tx.receiver_count() == 0 {
            return;
        }
        match api::media_since(account, &since).await {
            Ok(mut clips) => {
                clips.sort_by(|a, b| a.created_at.cmp(&b.created_at));
                for m in clips {
                    if let Some(s) = since_of(&m.created_at)
                        && s > since
                    {
                        since = s;
                    }
                    if seen.contains(&m.id) {
                        continue;
                    }
                    seen.push_back(m.id);
                    if seen.len() > SEEN {
                        seen.pop_front();
                    }
                    if !first {
                        debug!(device = m.device_id, source = %m.source, "Blink clip");
                        let _ = tx.send(Item::Clip(m));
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

/// One camera's detections from its clips.
#[derive(Debug, Default)]
pub struct Tracker {
    until: HashMap<Detection, Instant>,
}

impl Tracker {
    pub fn clip(&mut self, m: &Media, now: Instant) -> bool {
        let before = self.current();
        let Some(d) = detection(m) else { return false };
        let hold = if d == Detection::Visitor { DING_PULSE } else { MOTION_HOLD };
        let t = self.until.entry(d).or_insert(now);
        *t = (*t).max(now + hold);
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

    fn clip(source: &str) -> Media {
        serde_json::from_value(json!({"id": 1, "created_at": "2026-10-22T17:00:05+00:00", "device_id": 12, "source": source})).unwrap()
    }

    #[test]
    fn what_a_clip_means() {
        assert_eq!(detection(&clip("pir")), Some(Detection::Motion));
        assert_eq!(detection(&clip("button_press")), Some(Detection::Visitor));
        assert_eq!(detection(&clip("snapshot")), None);
        assert_eq!(detection(&clip("liveview")), None);
        assert_eq!(since_of("2026-10-22T17:00:05+00:00").as_deref(), Some("2026-10-22T17:00:05+0000"));
        assert_eq!(since_of("2026-10-22T19:00:05+02:00").as_deref(), Some("2026-10-22T17:00:05+0000"));
    }

    #[tokio::test(start_paused = true)]
    async fn motion_holds_and_a_press_is_a_pulse() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert!(t.clip(&clip("pir"), now));
        assert!(t.clip(&clip("button_press"), now));
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion, Detection::Visitor]));
        assert!(!t.clip(&clip("snapshot"), now));
        assert!(t.tick(now + DING_PULSE + Duration::from_millis(1)));
        assert!(t.tick(now + MOTION_HOLD + Duration::from_millis(1)));
        assert!(t.current().is_empty());
    }
}
