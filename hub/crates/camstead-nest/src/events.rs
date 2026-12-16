//! Motion, people and doorbell presses, from the owner's Cloud Pub/Sub
//! subscription.
//!
//! The SDM API publishes each device's events to the Device Access
//! project's topic; the owner makes a pull subscription to it in their own
//! Cloud project and gives its name when adding the cameras. The hub pulls
//! it (`:pull`, then `:acknowledge`) with the account's OAuth token (the
//! `pubsub` scope), one pull per account and subscription shared by its
//! cameras. A message is acknowledged once read, whatever it says: a
//! subscription is a queue, so **one** client should read it (two hubs on
//! one subscription would each get some of the events).
//!
//! Each event names its device (`resourceUpdate.name`) and, for newer
//! devices, an event thread (`eventThreadId`, `STARTED`, `UPDATED`,
//! `ENDED`). Motion and a person hold for 15 s (longer while new events
//! come, and until the thread ends); a chime is a 5 s `visitor` pulse.
//! Sound events have no Camstead detection and are left out.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camstead_core::api::Detection;
use camstead_core::driver::DriverError;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::{debug, warn};

use crate::auth::{Account, ApiError, without_url};

pub const CHIME_PULSE: Duration = Duration::from_secs(5);
pub const MOTION_HOLD: Duration = Duration::from_secs(15);
/// A pull answers when messages come or after about this long.
pub const PULL_WAIT: Duration = Duration::from_secs(20);
/// After a failed pull, before the next.
const PULL_RETRY: Duration = Duration::from_secs(5);
/// An empty pull answered quicker than this waits as long before the next.
const EMPTY_PULL_GAP: Duration = Duration::from_secs(1);
/// Message ids remembered (more than a pull returns).
const SEEN: usize = 200;
/// An event older than this when it comes is history, not news.
const STALE: chrono::Duration = chrono::Duration::minutes(2);

const MOTION: &str = "sdm.devices.events.CameraMotion.Motion";
const PERSON: &str = "sdm.devices.events.CameraPerson.Person";
const SOUND: &str = "sdm.devices.events.CameraSound.Sound";
const CHIME: &str = "sdm.devices.events.DoorbellChime.Chime";
const CLIP: &str = "sdm.devices.events.CameraClipPreview.ClipPreview";

/// One event of one device, as the hub uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The message's id (to drop one delivered twice).
    pub id: Option<String>,
    /// `enterprises/{project}/devices/{id}`.
    pub device: String,
    pub kinds: BTreeSet<Kind>,
    /// For `GenerateImage` (within 30 s).
    pub event_id: Option<String>,
    /// The event thread (newer devices); `None` for a single event.
    pub thread: Option<String>,
    pub ended: bool,
    pub at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Motion,
    Person,
    Chime,
    Sound,
    /// A battery camera's clip preview (no picture of its own).
    Clip,
}

/// One SDM message (the Pub/Sub message's data).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    /// The message's own id: Pub/Sub delivers at least once.
    #[serde(default)]
    event_id: Option<String>,
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    resource_update: Option<ResourceUpdate>,
    #[serde(default)]
    event_thread_id: Option<String>,
    #[serde(default)]
    event_thread_state: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ResourceUpdate {
    #[serde(default)]
    name: String,
    #[serde(default)]
    events: HashMap<String, Value>,
}

/// An SDM message as an event; `None` for what isn't one (a trait change,
/// a device added or removed: those come from the device list).
pub fn parse(data: &[u8]) -> Option<Event> {
    let m: Message = serde_json::from_slice(data).ok()?;
    let update = m.resource_update?;
    if update.events.is_empty() || update.name.is_empty() {
        return None;
    }
    let mut kinds = BTreeSet::new();
    let mut event_id = None;
    for (name, body) in &update.events {
        let kind = match name.as_str() {
            MOTION => Kind::Motion,
            PERSON => Kind::Person,
            CHIME => Kind::Chime,
            SOUND => Kind::Sound,
            CLIP => Kind::Clip,
            _ => continue,
        };
        kinds.insert(kind);
        if kind != Kind::Clip && event_id.is_none() {
            event_id = body["eventId"].as_str().map(str::to_string);
        }
    }
    if kinds.is_empty() {
        return None;
    }
    Some(Event {
        id: m.event_id,
        device: update.name,
        kinds,
        event_id,
        thread: m.event_thread_id,
        ended: m.event_thread_state.as_deref() == Some("ENDED"),
        at: m
            .timestamp
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok())
            .map(|t| t.to_utc()),
    })
}

/// What a subscription's pull says.
#[derive(Debug, Clone)]
pub enum Item {
    Event(Event),
    /// The pull stopped (Google refused the sign-in, or the subscription
    /// is gone): every camera's event stream ends and the hub subscribes
    /// again.
    Down(DriverError),
}

/// The pulls running, one per account and subscription.
#[derive(Default)]
pub struct Feeds {
    running: Mutex<HashMap<String, Running>>,
}

struct Running {
    tx: broadcast::Sender<Item>,
    ready: watch::Receiver<Option<Result<(), DriverError>>>,
}

impl Feeds {
    /// A camera's view of its subscription's events, once the first pull
    /// answered (so a refused subscription shows at once). The pull starts
    /// with the first camera and stops after the last.
    pub async fn subscribe(
        self: &Arc<Self>,
        key: &str,
        account: Arc<Account>,
        subscription: &str,
        wait: Duration,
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
                    let subscription = subscription.to_string();
                    tokio::spawn(async move {
                        pull_loop(&account, &subscription, &tx, &ready_tx, wait).await;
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
            .map_err(|_| DriverError::Offline("Google's events stopped".into()))?
            .clone();
        first.expect("waited for it")?;
        Ok(rx)
    }

    /// Pulls running now (tests).
    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pulled {
    #[serde(default)]
    received_messages: Vec<Received>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Received {
    ack_id: String,
    #[serde(default)]
    message: PubsubMessage,
}

#[derive(Default, Deserialize)]
struct PubsubMessage {
    #[serde(default)]
    data: String,
}

/// One pull: the messages' data, acknowledged.
pub async fn pull(account: &Account, subscription: &str, wait: Duration) -> Result<Vec<Vec<u8>>, ApiError> {
    let base = account.endpoints().pubsub.clone();
    let url = base
        .join(&format!("{subscription}:pull"))
        .map_err(|_| ApiError::Other("a bad subscription name".into()))?;
    // A pull waits for messages: longer than the account's other calls.
    let body = json!({ "maxMessages": 50 });
    let r = match account
        .send_timed(reqwest::Method::POST, url, Some(&body), Some(wait + Duration::from_secs(10)))
        .await
    {
        Ok(r) => r,
        // Nothing came within the wait: no news.
        Err(ApiError::TimedOut) => return Ok(Vec::new()),
        Err(ApiError::NotFound | ApiError::Refused(403, _)) => {
            return Err(ApiError::Refused(
                404,
                "the Pub/Sub subscription isn't there or isn't the account's".into(),
            ));
        }
        Err(e) => return Err(e),
    };
    let pulled: Pulled = r.json().await.map_err(|e| ApiError::Other(without_url(e)))?;
    if pulled.received_messages.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&str> = pulled.received_messages.iter().map(|m| m.ack_id.as_str()).collect();
    let ack = base
        .join(&format!("{subscription}:acknowledge"))
        .map_err(|_| ApiError::Other("a bad subscription name".into()))?;
    account.send(reqwest::Method::POST, ack, Some(&json!({ "ackIds": ids }))).await?;
    Ok(pulled
        .received_messages
        .into_iter()
        .filter_map(|m| B64.decode(m.message.data).ok())
        .collect())
}

async fn pull_loop(
    account: &Account,
    subscription: &str,
    tx: &broadcast::Sender<Item>,
    ready: &watch::Sender<Option<Result<(), DriverError>>>,
    wait: Duration,
) {
    let mut first = true;
    let mut seen: VecDeque<String> = VecDeque::new();
    loop {
        if !first && tx.receiver_count() == 0 {
            return;
        }
        let asked = Instant::now();
        match pull(account, subscription, wait).await {
            Ok(messages) => {
                if first {
                    let _ = ready.send(Some(Ok(())));
                    first = false;
                }
                // Pub/Sub may answer an empty pull at once: not a loop
                // that spins.
                if messages.is_empty() && asked.elapsed() < EMPTY_PULL_GAP {
                    tokio::time::sleep(EMPTY_PULL_GAP).await;
                }
                for data in messages {
                    let Some(e) = parse(&data) else { continue };
                    // Delivered again (Pub/Sub is at least once): once is enough.
                    if let Some(id) = &e.id {
                        if seen.contains(id) {
                            continue;
                        }
                        seen.push_back(id.clone());
                        if seen.len() > SEEN {
                            seen.pop_front();
                        }
                    }
                    if e.at.is_some_and(|at| chrono::Utc::now() - at > STALE) {
                        debug!(device = %crate::api::short(&e.device), "an old Nest event, skipped");
                        continue;
                    }
                    debug!(device = %crate::api::short(&e.device), kinds = ?e.kinds, "Nest event");
                    let _ = tx.send(Item::Event(e));
                }
            }
            Err(ApiError::Offline(m)) if !first => {
                debug!("Google's Pub/Sub didn't answer: {m}");
                tokio::time::sleep(PULL_RETRY).await;
            }
            Err(e) => {
                let e: DriverError = e.into();
                if first {
                    let _ = ready.send(Some(Err(e.clone())));
                } else {
                    warn!("Google's events stopped: {e}");
                }
                let _ = tx.send(Item::Down(e));
                return;
            }
        }
    }
}

/// One camera's detections from its events.
#[derive(Debug, Default)]
pub struct Tracker {
    until: HashMap<Detection, Instant>,
    /// Detections of threads still open: held until the thread ends (or
    /// its hold runs out).
    threads: HashMap<String, BTreeSet<Detection>>,
}

impl Tracker {
    /// Takes `e`; whether the detections changed.
    pub fn event(&mut self, e: &Event, now: Instant) -> bool {
        let before = self.current();
        let mut found = BTreeSet::new();
        for k in &e.kinds {
            match k {
                Kind::Chime => {
                    let t = self.until.entry(Detection::Visitor).or_insert(now);
                    *t = (*t).max(now + CHIME_PULSE);
                }
                Kind::Motion => {
                    found.insert(Detection::Motion);
                }
                Kind::Person => {
                    found.insert(Detection::Person);
                }
                Kind::Sound | Kind::Clip => {}
            }
        }
        if let Some(thread) = &e.thread {
            let held = self.threads.entry(thread.clone()).or_default();
            held.extend(found.iter().copied());
            if e.ended {
                // The thread is over: what it held runs out now.
                for d in self.threads.remove(thread).unwrap_or_default() {
                    if let Some(t) = self.until.get_mut(&d) {
                        *t = now;
                    }
                }
                self.tick(now);
                return self.current() != before;
            }
        }
        for d in found {
            let t = self.until.entry(d).or_insert(now);
            *t = (*t).max(now + MOTION_HOLD);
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

    fn message(events: Value, thread: Option<(&str, &str)>) -> Vec<u8> {
        let mut m = json!({
            "eventId": "0120ecc7-3b57-4eb4-9941-91609f189fb4",
            "timestamp": chrono::Utc::now().to_rfc3339(),
            "resourceUpdate": { "name": "enterprises/p1/devices/cam1", "events": events },
            "userId": "AVPHwEuBfnPOnTqzVFT4IONX2Qqhu9EJ4ubO-bNnQ-yi",
            "resourceGroup": ["enterprises/p1/devices/cam1"]
        });
        if let Some((id, state)) = thread {
            m["eventThreadId"] = json!(id);
            m["eventThreadState"] = json!(state);
        }
        serde_json::to_vec(&m).unwrap()
    }

    #[test]
    fn sdm_messages_read_as_events() {
        let e = parse(&message(
            json!({
                "sdm.devices.events.CameraMotion.Motion": {"eventSessionId": "s1", "eventId": "ev1"},
                "sdm.devices.events.CameraPerson.Person": {"eventSessionId": "s1", "eventId": "ev2"}
            }),
            Some(("t1", "STARTED")),
        ))
        .unwrap();
        assert_eq!(e.device, "enterprises/p1/devices/cam1");
        assert_eq!(e.kinds, BTreeSet::from([Kind::Motion, Kind::Person]));
        assert!(e.event_id.is_some() && !e.ended);
        assert_eq!(e.thread.as_deref(), Some("t1"));
        // A trait change isn't an event.
        let traits = json!({
            "timestamp": "2026-10-22T12:00:00Z",
            "resourceUpdate": { "name": "enterprises/p1/devices/cam1", "traits": {"sdm.devices.traits.Connectivity": {"status": "OFFLINE"}} }
        });
        assert!(parse(&serde_json::to_vec(&traits).unwrap()).is_none());
        assert!(parse(b"not json").is_none());
        let chime = parse(&message(
            json!({"sdm.devices.events.DoorbellChime.Chime": {"eventSessionId": "s2", "eventId": "ev3"}}),
            None,
        ))
        .unwrap();
        assert_eq!((chime.kinds.len(), chime.event_id.as_deref()), (1, Some("ev3")));
    }

    #[tokio::test(start_paused = true)]
    async fn a_chime_pulses_and_a_thread_holds_until_it_ends() {
        let ev = |kinds: &[Kind], thread: Option<&str>, ended: bool| Event {
            id: None,
            device: "d".into(),
            kinds: kinds.iter().copied().collect(),
            event_id: None,
            thread: thread.map(str::to_string),
            ended,
            at: None,
        };
        let mut t = Tracker::default();
        let now = Instant::now();
        assert!(t.event(&ev(&[Kind::Chime], None, false), now));
        assert_eq!(t.current(), BTreeSet::from([Detection::Visitor]));
        assert!(t.event(&ev(&[Kind::Motion, Kind::Person], Some("t1"), false), now));
        assert_eq!(
            t.current(),
            BTreeSet::from([Detection::Visitor, Detection::Motion, Detection::Person])
        );
        assert!(!t.event(&ev(&[Kind::Sound], None, false), now), "sound isn't a detection");
        assert!(t.tick(now + CHIME_PULSE + Duration::from_millis(1)));
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion, Detection::Person]));
        // The thread ends: its motion and person run out at once.
        assert!(t.event(&ev(&[], Some("t1"), true), now + Duration::from_secs(6)));
        assert!(t.current().is_empty());
        // A single event (an older device) holds for 15 s.
        let later = now + Duration::from_secs(20);
        assert!(t.event(&ev(&[Kind::Motion], None, false), later));
        assert!(!t.tick(later + MOTION_HOLD - Duration::from_millis(1)));
        assert!(t.tick(later + MOTION_HOLD + Duration::from_millis(1)));
    }
}
