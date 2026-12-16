//! Motion, doorbell presses and what Arlo's vision saw, from Arlo's event
//! broker (MQTT; ha-eisenberg's `mqtt.py` and `coordinator.py`, go-arlo's
//! notes, MIT): one connection per account, shared by its cameras,
//! subscribed to the user's topics (`u/<user>/in/#`), the base stations'
//! (`d/<xCloudId>/out/#`) and each device's own (`allowedMqttTopics`).
//!
//! A base station publishes nothing until it's told to publish to this
//! session (`subscriptions/<user>_web`), which lapses after about two
//! minutes: the hub renews it every minute, for the base stations of the
//! account's cameras only. A camera on Wi-Fi alone publishes by itself and
//! is never pinged (a battery camera would wake).
//!
//! What a camera reports: `motionDetected` true and false (motion while
//! it's true, at most 60 s without another), `buttonPressed` (a 5 s
//! `visitor` pulse; there's no release), and the smart feed's
//! `objCategory` (a person, a vehicle or an animal, 15 s; Arlo Secure).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::driver::DriverError;
use serde_json::Value;
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::api::{self, Device};
use crate::auth::{Account, AuthError};
use crate::mqtt::{Client, MqttError, Packet};

pub const DING_PULSE: Duration = Duration::from_secs(5);
/// Motion without a word from the camera for this long has ended.
pub const MOTION_MAX: Duration = Duration::from_secs(60);
pub const OBJECT_HOLD: Duration = Duration::from_secs(15);
/// How often the base stations' subscription is renewed.
pub const PING_EVERY: Duration = Duration::from_secs(60);
/// The broker's keepalive is 60 s; a ping every 30.
const KEEPALIVE: Duration = Duration::from_secs(30);
/// How often the device list is read again for the base stations.
const DEVICES_EVERY: Duration = Duration::from_secs(10 * 60);

/// One thing a device reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub device: String,
    /// `motionDetected` when it said.
    pub motion: Option<bool>,
    /// `buttonPressed`.
    pub button: bool,
    /// The smart feed's object.
    pub object: Option<Detection>,
}

/// What the account's feed says.
#[derive(Debug, Clone)]
pub enum Item {
    Event(Event),
    /// The feed stopped: every camera's event stream ends and the hub
    /// subscribes again.
    Down(DriverError),
}

/// The device a message is about: `cameras/<id>`, `doorbells/<id>`, or a
/// unique id (`<owner>_<device>`).
fn device_of(v: &Value) -> Option<String> {
    if let Some(r) = v["resource"].as_str()
        && let Some((kind, id)) = r.split_once('/')
        && matches!(kind, "cameras" | "doorbells")
        && !id.is_empty()
    {
        return Some(id.to_string());
    }
    for u in [&v["uniqueId"], &v["properties"]["uniqueId"]] {
        if let Some(u) = u.as_str() {
            return Some(u.rsplit_once('_').map_or(u, |(_, d)| d).to_string());
        }
    }
    v["properties"]["deviceId"].as_str().or(v["deviceId"].as_str()).map(str::to_string)
}

fn object_of(v: &Value) -> Option<Detection> {
    let cat = v["properties"]["objCategory"].as_str().or(v["objCategory"].as_str())?;
    match cat.to_ascii_lowercase().as_str() {
        "person" | "people" | "human" => Some(Detection::Person),
        "vehicle" | "car" => Some(Detection::Vehicle),
        "animal" | "pet" => Some(Detection::Pet),
        _ => None,
    }
}

/// The events in one message from the broker.
pub fn parse(payload: &[u8]) -> Vec<Event> {
    let Ok(v) = serde_json::from_slice::<Value>(payload) else {
        return Vec::new();
    };
    // A base station's answer: every device's properties.
    if let Some(devs) = v["devices"].as_object().or(v["properties"]["devices"].as_object()) {
        return devs
            .iter()
            .filter_map(|(id, d)| {
                let p = if d["properties"].is_object() { &d["properties"] } else { d };
                let motion = p["motionDetected"].as_bool();
                let button = p["buttonPressed"].as_bool() == Some(true);
                (motion.is_some() || button).then(|| Event {
                    device: id.clone(),
                    motion,
                    button,
                    object: None,
                })
            })
            .collect();
    }
    let Some(device) = device_of(&v) else {
        return Vec::new();
    };
    let motion = v["properties"]["motionDetected"].as_bool();
    let button = v["properties"]["buttonPressed"].as_bool() == Some(true);
    let object = object_of(&v);
    if motion.is_none() && !button && object.is_none() {
        return Vec::new();
    }
    vec![Event {
        device,
        motion,
        button,
        object,
    }]
}

/// The feeds running, one per account.
#[derive(Default)]
pub struct Feeds {
    running: Mutex<HashMap<String, Running>>,
}

struct Running {
    tx: broadcast::Sender<Item>,
    ready: watch::Receiver<Option<Result<(), DriverError>>>,
    /// Base stations to keep subscribed (those of the cameras watching).
    bases: Arc<Mutex<HashSet<String>>>,
}

/// What the feed needs besides the account.
#[derive(Clone)]
pub struct FeedConfig {
    pub tls: Arc<rustls::ClientConfig>,
    pub ping_every: Duration,
}

impl Feeds {
    /// A camera's view of its account's events; `base`: its base station,
    /// kept subscribed while the feed runs (`None` for a camera on Wi-Fi
    /// alone). The feed starts with the first camera and stops after the
    /// last.
    pub async fn subscribe(
        self: &Arc<Self>,
        key: &str,
        account: Arc<Account>,
        base: Option<String>,
        cfg: FeedConfig,
    ) -> Result<broadcast::Receiver<Item>, DriverError> {
        let (rx, mut ready) = {
            let mut map = self.running.lock().expect("poisoned");
            match map.get(key) {
                Some(r) => {
                    if let Some(b) = &base {
                        r.bases.lock().expect("poisoned").insert(b.clone());
                    }
                    (r.tx.subscribe(), r.ready.clone())
                }
                None => {
                    let (tx, rx) = broadcast::channel(64);
                    let (ready_tx, ready) = watch::channel(None);
                    let bases = Arc::new(Mutex::new(base.into_iter().collect::<HashSet<_>>()));
                    map.insert(
                        key.to_string(),
                        Running {
                            tx: tx.clone(),
                            ready: ready.clone(),
                            bases: Arc::clone(&bases),
                        },
                    );
                    let feeds = Arc::clone(self);
                    let key = key.to_string();
                    tokio::spawn(async move {
                        let why = run(&account, &tx, &ready_tx, &bases, &cfg).await;
                        if let Some(e) = why {
                            if ready_tx.borrow().is_none() {
                                let _ = ready_tx.send(Some(Err(e.clone())));
                            }
                            let _ = tx.send(Item::Down(e));
                        }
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
            .map_err(|_| DriverError::Offline("Arlo's events stopped".into()))?
            .clone();
        first.expect("waited for it")?;
        Ok(rx)
    }

    /// Feeds running now (tests).
    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

fn mqtt_error(e: MqttError) -> DriverError {
    match e {
        MqttError::Refused => AuthError::Untrusted.into(),
        MqttError::Failed(m) => AuthError::Offline(m).into(),
    }
}

/// The feed: connects, subscribes, renews the base stations, passes the
/// events on; `Some(why)` when it failed, `None` when nobody listens.
async fn run(
    account: &Account,
    tx: &broadcast::Sender<Item>,
    ready: &watch::Sender<Option<Result<(), DriverError>>>,
    bases: &Mutex<HashSet<String>>,
    cfg: &FeedConfig,
) -> Option<DriverError> {
    let mut refused_once = false;
    loop {
        let session = match account.session().await {
            Ok(s) => s,
            Err(e) => return Some(e.into()),
        };
        let devices = match api::all_devices(account).await {
            Ok(d) => d,
            Err(e) => return Some(e.into()),
        };
        if session.mqtt_url.is_empty() {
            return Some(DriverError::Other("Arlo gave no event broker".into()));
        }
        let client_id = format!("user_{}_{:010}", session.user_id, rand::random::<u32>());
        let mut client = match Client::connect(
            &session.mqtt_url,
            Arc::clone(&cfg.tls),
            &client_id,
            &session.user_id,
            &session.token,
            &account.endpoints().origin,
        )
        .await
        {
            Ok(c) => c,
            Err(MqttError::Refused) if !refused_once => {
                // A token Arlo already dropped: sign in again, once.
                refused_once = true;
                account.forget(&session.token);
                continue;
            }
            Err(e) => return Some(mqtt_error(e)),
        };
        let mut topics = vec![format!("u/{}/in/#", session.user_id)];
        for d in &devices {
            let base = format!("d/{}/out/#", d.x_cloud_id);
            if !d.x_cloud_id.is_empty() && !topics.contains(&base) {
                topics.push(base);
            }
            for t in &d.allowed_mqtt_topics {
                if !topics.contains(t) {
                    topics.push(t.clone());
                }
            }
        }
        if let Err(e) = client.send(&Packet::Subscribe { id: 1, topics }).await {
            return Some(mqtt_error(e));
        }
        if ready.borrow().is_none() {
            let _ = ready.send(Some(Ok(())));
        }
        info!("Arlo's events: connected");
        match listen(account, &mut client, tx, bases, cfg, devices, session.renew_at, &session.user_id).await {
            // The session is up for renewal: connect again with the new one.
            Ok(true) => continue,
            Ok(false) => return None,
            Err(e) => return Some(e),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn listen(
    account: &Account,
    client: &mut Client,
    tx: &broadcast::Sender<Item>,
    bases: &Mutex<HashSet<String>>,
    cfg: &FeedConfig,
    mut devices: Vec<Device>,
    renew_at: Instant,
    user_id: &str,
) -> Result<bool, DriverError> {
    let mut keepalive = tokio::time::interval_at(Instant::now() + KEEPALIVE, KEEPALIVE);
    let mut ping = tokio::time::interval(cfg.ping_every);
    let mut reread = tokio::time::interval_at(Instant::now() + DEVICES_EVERY, DEVICES_EVERY);
    let mut idle = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            p = client.next() => match p.map_err(mqtt_error)? {
                Packet::Publish { topic, payload, id } => {
                    if let Some(id) = id {
                        client.send(&Packet::PubAck { id }).await.map_err(mqtt_error)?;
                    }
                    if serde_json::from_slice::<Value>(&payload).is_ok_and(|v| v["action"].as_str() == Some("logout")) {
                        warn!("Arlo ended the event session (another sign-in took it)");
                        return Ok(true);
                    }
                    for e in parse(&payload) {
                        debug!(%topic, device = %e.device, "Arlo event");
                        let _ = tx.send(Item::Event(e));
                    }
                }
                Packet::SubAck { codes, .. } => {
                    let refused = codes.iter().filter(|c| **c == 0x80).count();
                    if refused > 0 {
                        debug!(refused, "Arlo's broker refused some topics (a shared account's)");
                    }
                }
                _ => {}
            },
            _ = keepalive.tick() => client.send(&Packet::PingReq).await.map_err(mqtt_error)?,
            _ = ping.tick() => {
                let wanted: Vec<String> = bases.lock().expect("poisoned").iter().cloned().collect();
                for id in wanted {
                    // Base stations only: never a camera on Wi-Fi alone.
                    let Some(base) = devices.iter().find(|d| d.device_id == id && !d.is_camera()) else { continue };
                    if let Err(e) = api::subscribe_base(account, base, user_id).await {
                        debug!("Arlo's base station subscription: {e}");
                    }
                }
            }
            _ = reread.tick() => {
                if let Ok(d) = api::all_devices(account).await {
                    devices = d;
                }
            }
            _ = idle.tick() => {
                if tx.receiver_count() == 0 {
                    let _ = client.send(&Packet::Disconnect).await;
                    return Ok(false);
                }
                if Instant::now() >= renew_at {
                    let _ = client.send(&Packet::Disconnect).await;
                    return Ok(true);
                }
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
    /// Takes `e`; whether the detections changed.
    pub fn event(&mut self, e: &Event, now: Instant) -> bool {
        let before = self.current();
        let mut hold = |d: Detection, for_: Duration| {
            let t = self.until.entry(d).or_insert(now);
            *t = (*t).max(now + for_);
        };
        if e.button {
            hold(Detection::Visitor, DING_PULSE);
        }
        if let Some(o) = e.object {
            hold(o, OBJECT_HOLD);
            hold(Detection::Motion, OBJECT_HOLD);
        }
        match e.motion {
            Some(true) => {
                self.until.insert(Detection::Motion, now + MOTION_MAX);
            }
            Some(false) => {
                self.until.remove(&Detection::Motion);
            }
            None => {}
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

    #[test]
    fn messages_as_the_broker_sends_them() {
        let m = br#"{"action":"is","from":"BS1","resource":"cameras/CAM1","transId":"t","properties":{"motionDetected":true}}"#;
        assert_eq!(
            parse(m),
            vec![Event {
                device: "CAM1".into(),
                motion: Some(true),
                button: false,
                object: None
            }]
        );
        let ding = br#"{"action":"is","resource":"doorbells/DB1","properties":{"buttonPressed":true}}"#;
        assert!(parse(ding)[0].button);
        let feed = br#"{"resource":"feedNotification","properties":{"objCategory":"Person","uniqueId":"U1_CAM2"}}"#;
        assert_eq!(parse(feed)[0].device, "CAM2");
        assert_eq!(parse(feed)[0].object, Some(Detection::Person));
        let devices = br#"{"resource":"devices","devices":{"CAM1":{"properties":{"motionDetected":false,"batteryLevel":80}},"CAM2":{"properties":{"batteryLevel":5}}}}"#;
        assert_eq!(parse(devices).len(), 1);
        assert!(parse(br#"{"resource":"cameras/CAM1","properties":{"batteryLevel":80}}"#).is_empty());
        assert!(parse(b"not json").is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn motion_follows_the_camera_and_a_press_is_a_pulse() {
        let mut t = Tracker::default();
        let now = Instant::now();
        let ev = |motion, button, object| Event {
            device: "C".into(),
            motion,
            button,
            object,
        };
        assert!(t.event(&ev(Some(true), false, None), now));
        assert!(!t.event(&ev(None, false, None), now));
        assert!(t.event(&ev(None, true, None), now));
        assert_eq!(t.current(), BTreeSet::from([Detection::Motion, Detection::Visitor]));
        assert!(t.tick(now + DING_PULSE + Duration::from_millis(1)));
        assert!(t.event(&ev(Some(false), false, None), now + Duration::from_secs(8)));
        assert!(t.current().is_empty());
        assert!(t.event(&ev(None, false, Some(Detection::Person)), now));
        assert!(t.tick(now + OBJECT_HOLD + Duration::from_millis(1)));
        assert!(t.current().is_empty());
        // Motion that never says it ended.
        t.event(&ev(Some(true), false, None), now);
        assert!(t.tick(now + MOTION_MAX + Duration::from_millis(1)));
    }
}
