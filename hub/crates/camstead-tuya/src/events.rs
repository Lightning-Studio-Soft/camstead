//! Motion, people and doorbell presses from Tuya's message service
//! ([`crate::mq`]), one consumer per project shared by its cameras.
//!
//! A camera reports its alarms as data points (protocol 4, a device's
//! `status` list), from Tuya's IPC documentation and Home Assistant's Tuya
//! integration (Apache-2.0):
//!
//! - `movement_detect_pic` (DP 115): the picture of a motion: motion.
//! - `doorbell_pic` (DP 154), `doorbell_active`: a doorbell's press: a 5 s
//!   `visitor` pulse.
//! - `alarm_message` (DP 185): base64 of a JSON alert whose `cmd` names it,
//!   as Tuya's IPC SDK does: `ipc_motion`, `ipc_human` (a person),
//!   `ipc_doorbell`; other alerts are left out.
//!
//! Protocol 20 says a device went `offline` or came back `online`. A
//! motion or a person holds for 15 s (longer while new ones come).
//! Messages older than two minutes when they come are history, not news.
//! Without a message service (the data centers Tuya runs none in, or one
//! the project hasn't turned on) a camera has no events but still plays.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camstead_core::api::Detection;
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::auth::{Account, short};
use crate::mq::{Consumer, MqError, Received};

pub const PRESS_PULSE: Duration = Duration::from_secs(5);
pub const MOTION_HOLD: Duration = Duration::from_secs(15);
/// Between connections when the service refused or dropped one.
const RETRY: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
    Duration::from_secs(300),
];
/// A message older than this when it comes is history.
const STALE_MS: i64 = 120_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Motion,
    Person,
    Press,
}

/// What one message says about one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Alarm { device: String, kinds: BTreeSet<Kind> },
    Online { device: String, online: bool },
}

impl Event {
    pub fn device(&self) -> &str {
        match self {
            Self::Alarm { device, .. } | Self::Online { device, .. } => device,
        }
    }
}

/// An `alarm_message`'s alert: base64 of JSON (or the JSON itself), its
/// `cmd`.
fn alarm_kind(value: &Value) -> Option<Kind> {
    let raw = value.as_str()?.trim();
    let json: Value = B64
        .decode(raw)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .or_else(|| serde_json::from_str(raw).ok())?;
    let cmd = json["cmd"].as_str()?.to_ascii_lowercase();
    match cmd.as_str() {
        "ipc_motion" => Some(Kind::Motion),
        "ipc_human" | "ipc_humanoid" | "ipc_person" => Some(Kind::Person),
        "ipc_doorbell" | "ipc_doorbell_press" => Some(Kind::Press),
        _ => None,
    }
}

/// A message as an event; none for what isn't one (a setting changed, a
/// battery's level, a picture's upload).
pub fn parse(r: &Received) -> Option<Event> {
    let device = r.data["devId"].as_str().filter(|d| !d.is_empty())?.to_string();
    match r.protocol {
        4 => {
            let mut kinds = BTreeSet::new();
            for s in r.data["status"].as_array()? {
                let code = s["code"].as_str().unwrap_or_default();
                match code {
                    "movement_detect_pic" => {
                        kinds.insert(Kind::Motion);
                    }
                    "doorbell_pic" | "doorbell_active" => {
                        kinds.insert(Kind::Press);
                    }
                    "alarm_message" => {
                        if let Some(k) = alarm_kind(&s["value"]) {
                            kinds.insert(k);
                        }
                    }
                    _ => {}
                }
            }
            (!kinds.is_empty()).then_some(Event::Alarm { device, kinds })
        }
        20 => match r.data["bizCode"].as_str()? {
            "online" => Some(Event::Online { device, online: true }),
            "offline" => Some(Event::Online { device, online: false }),
            _ => None,
        },
        _ => None,
    }
}

/// What a project's consumer says.
#[derive(Debug, Clone)]
pub enum Item {
    Event(Event),
    /// The connection to the service dropped: each camera reads the
    /// project's device list afresh (Tuya's cloud may be down).
    Lost,
}

/// The consumers running, one per project.
#[derive(Default)]
pub struct Feeds {
    running: Mutex<HashMap<String, broadcast::Sender<Item>>>,
}

/// How a consumer reaches the service.
#[derive(Clone)]
pub struct FeedConfig {
    pub tls: Arc<rustls::ClientConfig>,
}

impl Feeds {
    /// A camera's view of its project's messages. The consumer starts with
    /// the first camera, connects (and connects again) on its own, and
    /// stops once no camera listens; a project without a message service
    /// gives no events.
    pub fn subscribe(self: &Arc<Self>, key: &str, account: Arc<Account>, cfg: FeedConfig) -> broadcast::Receiver<Item> {
        let mut map = self.running.lock().expect("poisoned");
        if let Some(tx) = map.get(key)
            && tx.receiver_count() > 0
        {
            return tx.subscribe();
        }
        let (tx, rx) = broadcast::channel(64);
        map.insert(key.to_string(), tx.clone());
        let feeds = Arc::clone(self);
        let key = key.to_string();
        tokio::spawn(async move {
            consume(&account, &tx, &cfg).await;
            let mut map = feeds.running.lock().expect("poisoned");
            if map.get(&key).is_some_and(|t| t.same_channel(&tx)) {
                map.remove(&key);
            }
        });
        rx
    }

    /// Consumers running now (tests).
    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

async fn consume(account: &Account, tx: &broadcast::Sender<Item>, cfg: &FeedConfig) {
    let Some(base) = account.endpoints().mq.clone() else {
        info!(project = %short(&account.login().access_id), "no Tuya message service in this data center: no events");
        // Nothing to read: wait for the cameras to go.
        while tx.receiver_count() > 0 {
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        return;
    };
    let mut failures = 0usize;
    loop {
        if tx.receiver_count() == 0 {
            return;
        }
        let login = account.login();
        if account.revoked() {
            tokio::time::sleep(RETRY[0]).await;
            continue;
        }
        match Consumer::connect(&base, &login, Arc::clone(&cfg.tls)).await {
            Ok(mut c) => {
                info!(project = %short(&login.access_id), "Tuya's message service connected");
                failures = 0;
                let mut watch = tokio::time::interval(Duration::from_secs(5));
                let ended = loop {
                    tokio::select! {
                        r = c.next() => match r {
                            Ok(Some(m)) => {
                                let now = account.clock().now().timestamp_millis();
                                if m.t > 0 && now - m.t > STALE_MS {
                                    debug!("an old Tuya message, skipped");
                                    continue;
                                }
                                if let Some(e) = parse(&m) {
                                    debug!(device = %crate::api::short(e.device()), event = ?e, "Tuya event");
                                    let _ = tx.send(Item::Event(e));
                                }
                            }
                            Ok(None) => {}
                            Err(e) => break e,
                        },
                        _ = watch.tick() => {
                            if tx.receiver_count() == 0 || account.login() != login {
                                c.close().await;
                                break MqError::Failed("nobody listens".into());
                            }
                        }
                    }
                };
                if tx.receiver_count() == 0 {
                    return;
                }
                debug!("Tuya's message service: {ended}");
                account.forget_devices();
                let _ = tx.send(Item::Lost);
            }
            Err(e) => {
                let wait = RETRY[failures.min(RETRY.len() - 1)];
                if failures == 0 {
                    warn!(project = %short(&login.access_id), "Tuya's message service: {e}; events wait (is Message Service on for the project?)");
                }
                failures += 1;
                tokio::time::sleep(wait).await;
            }
        }
    }
}

/// One camera's detections from its events.
#[derive(Debug, Default)]
pub struct Tracker {
    until: HashMap<Detection, Instant>,
}

impl Tracker {
    /// Takes the kinds of one alarm; whether the detections changed.
    pub fn alarm(&mut self, kinds: &BTreeSet<Kind>, now: Instant) -> bool {
        let before = self.current();
        for k in kinds {
            let (d, hold) = match k {
                Kind::Motion => (Detection::Motion, MOTION_HOLD),
                // A person is motion too.
                Kind::Person => (Detection::Person, MOTION_HOLD),
                Kind::Press => (Detection::Visitor, PRESS_PULSE),
            };
            let t = self.until.entry(d).or_insert(now);
            *t = (*t).max(now + hold);
            if *k == Kind::Person {
                let t = self.until.entry(Detection::Motion).or_insert(now);
                *t = (*t).max(now + MOTION_HOLD);
            }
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

    fn status(device: &str, items: Value) -> Received {
        Received {
            protocol: 4,
            t: 0,
            data: json!({ "dataId": "d1", "devId": device, "productKey": "p", "status": items }),
        }
    }

    #[test]
    fn data_points_read_as_events() {
        let alert = B64.encode(br#"{"v":"3.0","cmd":"ipc_human","type":"image","files":[["/x.jpeg","k"]]}"#);
        let e = parse(&status(
            "vdevo1",
            json!([{"code": "movement_detect_pic", "value": "YnVja2V0O29iamVjdDtrZXk=", "t": 1}, {"code": "alarm_message", "value": alert}]),
        ))
        .unwrap();
        assert_eq!(
            e,
            Event::Alarm {
                device: "vdevo1".into(),
                kinds: BTreeSet::from([Kind::Motion, Kind::Person])
            }
        );
        let press = parse(&status("vdevo2", json!([{"code": "doorbell_pic", "value": "x"}]))).unwrap();
        assert!(matches!(press, Event::Alarm { kinds, .. } if kinds == BTreeSet::from([Kind::Press])));
        let plain_json = parse(&status(
            "vdevo2",
            json!([{"code": "alarm_message", "value": "{\"cmd\":\"ipc_doorbell\"}"}]),
        ))
        .unwrap();
        assert!(matches!(plain_json, Event::Alarm { kinds, .. } if kinds.contains(&Kind::Press)));
        // A setting or a battery level isn't an event.
        assert!(parse(&status("vdevo1", json!([{"code": "wireless_electricity", "value": 80}]))).is_none());
        let off = Received {
            protocol: 20,
            t: 0,
            data: json!({"bizCode": "offline", "bizData": {"time": 1}, "devId": "vdevo1"}),
        };
        assert_eq!(
            parse(&off),
            Some(Event::Online {
                device: "vdevo1".into(),
                online: false
            })
        );
        assert!(
            parse(&Received {
                protocol: 4,
                t: 0,
                data: json!({"status": []})
            })
            .is_none()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_press_pulses_and_motion_holds() {
        let mut t = Tracker::default();
        let now = Instant::now();
        assert!(t.alarm(&BTreeSet::from([Kind::Press]), now));
        assert_eq!(t.current(), BTreeSet::from([Detection::Visitor]));
        assert!(t.alarm(&BTreeSet::from([Kind::Person]), now));
        assert_eq!(
            t.current(),
            BTreeSet::from([Detection::Visitor, Detection::Motion, Detection::Person])
        );
        assert!(t.tick(now + PRESS_PULSE + Duration::from_millis(1)));
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion, Detection::Person]));
        assert!(
            !t.alarm(&BTreeSet::from([Kind::Motion]), now + Duration::from_secs(6)),
            "still the same detections"
        );
        assert!(t.tick(now + Duration::from_secs(16)), "the person ran out");
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion]));
        assert!(!t.tick(now + Duration::from_secs(20)), "motion held 15 s from the last one");
        assert!(t.tick(now + Duration::from_secs(22)));
        assert!(t.current().is_empty());
    }
}
