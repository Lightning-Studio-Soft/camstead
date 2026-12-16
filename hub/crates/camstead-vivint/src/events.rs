//! Motion, a doorbell's press, the owner's privacy switch and changes to a
//! camera's stream from Vivint's PubNub channel (ADR 0072), one
//! subscription per account shared by its cameras.
//!
//! The subscription is PubNub's REST protocol, from its public
//! documentation (Subscribe V2), not its SDK: `GET
//! /v2/subscribe/{key}/{channel}/0?tt=0` answers at once with a timetoken
//! (`t.t`, its region `t.r`); each next request sends them back and is held
//! until messages come (`m`, each with its payload in `d`) or about five
//! minutes pass. The key and the channel (`PlatformChannel#` and the
//! account's `mbc`) are vivintpy's; the channel's name is a secret (it's
//! all a subscriber needs), never logged.
//!
//! What a message says, as vivintpy reads it (`camera.py`): a device update
//! (`t` `account_partition`, its devices in `da.d`) with `ctd` is a new
//! thumbnail; else a truthy `dng` is a doorbell's press (a 5 s `visitor`);
//! else a truthy `vdt`, or only `_id`, `act` and `s`, or only `_id`,
//! `deter_on_duty` and `t`, is motion (held 15 s). A truthy `piv` (person in
//! view, homebridge-vivint's) is a person. `cpri` is the privacy switch; a
//! new address or login (`un`, `pswd`, `ciu`, `caip`, …) means the
//! camera's links are read again; `ol` is it online.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::Detection;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info};
use url::Url;

use crate::auth::without_url;

/// Vivint's PubNub subscribe key (vivintpy's `PN_SUBSCRIBE_KEY`).
pub const SUBSCRIBE_KEY: &str = "sub-c-6fb03d68-6a78-11e2-ae8f-12313f022c90";
const CHANNEL: &str = "PlatformChannel";
pub const PRESS_PULSE: Duration = Duration::from_secs(5);
pub const MOTION_HOLD: Duration = Duration::from_secs(15);
/// PubNub holds a subscribe about five minutes (its SDK waits 310 s).
pub const LONG_POLL: Duration = Duration::from_secs(320);
/// Between subscribes when PubNub refused or dropped one (its docs say a
/// second, and to keep trying).
const RETRY: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
];

/// Everything but letters, digits and `-._~` is encoded in a path segment.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Motion,
    Person,
    Press,
}

/// What one message says about one camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Detected {
        device: u64,
        kinds: BTreeSet<Kind>,
    },
    Privacy {
        device: u64,
        on: bool,
    },
    /// A new thumbnail, taken at that time (`ctd`).
    Thumbnail {
        device: u64,
        at: String,
    },
    /// Its address or login changed: its links are read again.
    Changed {
        device: u64,
    },
    Online {
        device: u64,
        online: bool,
    },
}

impl Event {
    pub fn device(&self) -> u64 {
        match self {
            Self::Detected { device, .. }
            | Self::Privacy { device, .. }
            | Self::Thumbnail { device, .. }
            | Self::Changed { device }
            | Self::Online { device, .. } => *device,
        }
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_u64().is_some_and(|n| n != 0),
        Value::String(s) => !s.is_empty() && s != "0" && s != "false",
        _ => false,
    }
}

/// Fields of a camera's update that change how it's reached.
const LINK_FIELDS: &[&str] = &["un", "pswd", "ciu", "cius", "caip", "cap", "cdp", "cdps", "cda"];

/// One message's events, each with its panel (`panid`).
pub fn parse(msg: &Value) -> Vec<(u64, Event)> {
    let Some(panid) = msg["panid"].as_u64() else { return Vec::new() };
    if msg["t"].as_str() != Some("account_partition") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for d in msg["da"]["d"].as_array().into_iter().flatten() {
        let Some(device) = d["_id"].as_u64() else { continue };
        let Some(map) = d.as_object() else { continue };
        let keys: BTreeSet<&str> = map.keys().map(String::as_str).collect();
        let mut kinds = BTreeSet::new();
        if let Some(at) = d["ctd"].as_str() {
            out.push((
                panid,
                Event::Thumbnail {
                    device,
                    at: at.to_string(),
                },
            ));
        } else if truthy(&d["dng"]) {
            kinds.insert(Kind::Press);
        } else if truthy(&d["vdt"]) || keys == BTreeSet::from(["_id", "act", "s"]) || keys == BTreeSet::from(["_id", "deter_on_duty", "t"])
        {
            kinds.insert(Kind::Motion);
        }
        if truthy(&d["piv"]) {
            kinds.insert(Kind::Person);
        }
        if !kinds.is_empty() {
            out.push((panid, Event::Detected { device, kinds }));
        }
        if let Some(v) = map.get("cpri") {
            out.push((panid, Event::Privacy { device, on: truthy(v) }));
        }
        if LINK_FIELDS.iter().any(|f| map.contains_key(*f)) {
            out.push((panid, Event::Changed { device }));
        }
        if let Some(v) = map.get("ol") {
            out.push((panid, Event::Online { device, online: truthy(v) }));
        }
    }
    out
}

/// A subscription's answer: the next timetoken and the messages' payloads.
fn read_answer(v: &Value) -> Option<((String, u64), Vec<Value>)> {
    let t = v["t"]["t"].as_str()?.to_string();
    let r = v["t"]["r"].as_u64().unwrap_or(0);
    let messages = v["m"]
        .as_array()
        .map(|m| {
            m.iter()
                .filter(|x| x["e"].as_u64().unwrap_or(0) == 0)
                .map(|x| match &x["d"] {
                    // Some publishers send the JSON as a string.
                    Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
                    d => d.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(((t, r), messages))
}

/// What an account's subscription says.
#[derive(Debug, Clone)]
pub enum Item {
    Event {
        panid: u64,
        event: Event,
    },
    /// The subscription dropped: each camera reads its system again.
    Lost,
}

/// The account a subscription is for.
#[derive(Clone)]
pub struct FeedConfig {
    pub pubnub: Url,
    /// The user's id: PubNub's `uuid` is `pn-` and it, upper case.
    pub user: String,
    /// The account's channel name (`mbc`).
    pub mbc: String,
    pub http: reqwest::Client,
}

/// The subscriptions running, one per account.
#[derive(Default)]
pub struct Feeds {
    running: Mutex<HashMap<String, broadcast::Sender<Item>>>,
}

impl Feeds {
    /// A camera's view of its account's events: the subscription starts
    /// with the first camera, subscribes again on its own, and stops once
    /// no camera listens.
    pub fn subscribe(self: &Arc<Self>, key: &str, cfg: FeedConfig) -> broadcast::Receiver<Item> {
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
            run(&cfg, &tx).await;
            let mut map = feeds.running.lock().expect("poisoned");
            if map.get(&key).is_some_and(|t| t.same_channel(&tx)) {
                map.remove(&key);
            }
        });
        rx
    }

    /// Subscriptions running now (tests).
    pub fn running(&self) -> usize {
        self.running.lock().expect("poisoned").len()
    }
}

/// The subscribe address for a timetoken.
fn subscribe_url(cfg: &FeedConfig, tt: &(String, u64)) -> Option<Url> {
    let channel = format!("{CHANNEL}#{}", cfg.mbc);
    let path = format!("v2/subscribe/{SUBSCRIBE_KEY}/{}/0", utf8_percent_encode(&channel, SEGMENT));
    let mut url = cfg.pubnub.join(&path).ok()?;
    url.query_pairs_mut()
        .append_pair("tt", &tt.0)
        .append_pair("uuid", &format!("pn-{}", cfg.user.to_uppercase()));
    if tt.0 != "0" {
        url.query_pairs_mut().append_pair("tr", &tt.1.to_string());
    }
    Some(url)
}

async fn run(cfg: &FeedConfig, tx: &broadcast::Sender<Item>) {
    let mut tt = ("0".to_string(), 0u64);
    let mut failures = 0usize;
    let mut connected = false;
    loop {
        if tx.receiver_count() == 0 {
            return;
        }
        let Some(url) = subscribe_url(cfg, &tt) else { return };
        let answer = tokio::select! {
            r = async {
                let r = cfg.http.get(url).send().await.map_err(without_url)?;
                let status = r.status();
                if !status.is_success() {
                    return Err(format!("PubNub answered {}", status.as_u16()));
                }
                r.json::<Value>().await.map_err(without_url)
            } => r,
            // Nobody listens any more: stop without waiting out the poll.
            () = async { while tx.receiver_count() > 0 { tokio::time::sleep(Duration::from_secs(2)).await } } => return,
        };
        match answer.as_ref().ok().and_then(read_answer) {
            Some((next, messages)) => {
                if !connected {
                    info!("Vivint's events connected");
                    connected = true;
                }
                failures = 0;
                tt = next;
                for m in messages {
                    for (panid, event) in parse(&m) {
                        debug!(panid, device = event.device(), "a Vivint event");
                        let _ = tx.send(Item::Event { panid, event });
                    }
                }
            }
            None => {
                if connected {
                    debug!("Vivint's events dropped: {}", answer.err().unwrap_or_default());
                    connected = false;
                    let _ = tx.send(Item::Lost);
                }
                // Start over: PubNub's docs say a timetoken may be stale.
                tt = ("0".to_string(), 0);
                let wait = RETRY[failures.min(RETRY.len() - 1)];
                failures += 1;
                tokio::time::sleep(wait).await;
            }
        }
    }
}

/// What a camera reports now: motion and a person held a while after the
/// last, a press as a short pulse.
#[derive(Debug, Default)]
pub struct Tracker {
    until: HashMap<Detection, Instant>,
}

impl Tracker {
    /// New kinds: whether that changes what's active.
    pub fn saw(&mut self, kinds: &BTreeSet<Kind>, now: Instant) -> bool {
        let before = self.current_at(now);
        for k in kinds {
            let (d, hold) = match k {
                Kind::Motion => (Detection::Motion, MOTION_HOLD),
                Kind::Person => (Detection::Person, MOTION_HOLD),
                Kind::Press => (Detection::Visitor, PRESS_PULSE),
            };
            self.until.insert(d, now + hold);
        }
        before != self.current_at(now)
    }

    /// A second passed: whether something ended.
    pub fn tick(&mut self, now: Instant) -> bool {
        let n = self.until.len();
        self.until.retain(|_, t| *t > now);
        n != self.until.len()
    }

    fn current_at(&self, now: Instant) -> BTreeSet<Detection> {
        self.until.iter().filter(|(_, t)| **t > now).map(|(d, _)| *d).collect()
    }

    pub fn current(&self) -> BTreeSet<Detection> {
        self.current_at(Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn vivints_messages_as_events() {
        let m = json!({"t": "account_partition", "op": "u", "panid": 1234, "parid": 1, "da": {"d": [
            {"_id": 28, "deter_on_duty": false, "t": "vivint_idc350_camera_device"},
            {"_id": 29, "dng": true},
            {"_id": 30, "act": "vivint_odc350_camera_device", "ctd": "2026-01-04T19:19:04Z"},
            {"_id": 31, "vdt": 1, "piv": true},
            {"_id": 32, "cpri": true, "ol": false},
            {"_id": 33, "pswd": "rotated", "un": "user"},
            {"_id": 34, "act": "x", "s": 1}
        ]}});
        let got = parse(&m);
        let has = |e: Event| got.iter().any(|(p, x)| *p == 1234 && *x == e);
        assert!(has(Event::Detected {
            device: 28,
            kinds: BTreeSet::from([Kind::Motion])
        }));
        assert!(has(Event::Detected {
            device: 29,
            kinds: BTreeSet::from([Kind::Press])
        }));
        assert!(has(Event::Thumbnail {
            device: 30,
            at: "2026-01-04T19:19:04Z".into()
        }));
        assert!(has(Event::Detected {
            device: 31,
            kinds: BTreeSet::from([Kind::Motion, Kind::Person])
        }));
        assert!(has(Event::Privacy { device: 32, on: true }));
        assert!(has(Event::Online { device: 32, online: false }));
        assert!(has(Event::Changed { device: 33 }));
        assert!(has(Event::Detected {
            device: 34,
            kinds: BTreeSet::from([Kind::Motion])
        }));
        assert!(!got.iter().any(|(_, e)| e.device() == 30 && matches!(e, Event::Detected { .. })));
        // A system message, or one without a panel: nothing.
        assert!(parse(&json!({"t": "account_system", "panid": 1, "da": {}})).is_empty());
        assert!(parse(&json!({"t": "account_partition", "da": {"d": [{"_id": 1, "dng": true}]}})).is_empty());
    }

    #[test]
    fn pubnubs_answers_and_addresses() {
        let v = json!({"t": {"t": "17699999999999999", "r": 12}, "m": [
            {"c": "PlatformChannel#abc", "d": {"panid": 1}},
            {"c": "PlatformChannel#abc", "d": "{\"panid\": 2}"},
            {"c": "PlatformChannel#abc", "e": 1, "d": {"signal": true}}
        ]});
        let ((t, r), m) = read_answer(&v).unwrap();
        assert_eq!((t.as_str(), r), ("17699999999999999", 12));
        assert_eq!(m, vec![json!({"panid": 1}), json!({"panid": 2})]);
        assert!(read_answer(&json!({"status": 403})).is_none());
        let cfg = FeedConfig {
            pubnub: Url::parse("https://ps.pndsn.com/").unwrap(),
            user: "5f0a".into(),
            mbc: "channel-secret".into(),
            http: reqwest::Client::new(),
        };
        let u = subscribe_url(&cfg, &("0".into(), 0)).unwrap();
        assert_eq!(
            u.as_str(),
            "https://ps.pndsn.com/v2/subscribe/sub-c-6fb03d68-6a78-11e2-ae8f-12313f022c90/PlatformChannel%23channel-secret/0?tt=0&uuid=pn-5F0A"
        );
        let u = subscribe_url(&cfg, &("176".into(), 4)).unwrap();
        assert!(u.as_str().ends_with("?tt=176&uuid=pn-5F0A&tr=4"), "{u}");
    }

    #[test]
    fn motion_holds_and_a_press_pulses() {
        let t0 = Instant::now();
        let mut t = Tracker::default();
        assert!(t.saw(&BTreeSet::from([Kind::Press]), t0));
        assert!(t.saw(&BTreeSet::from([Kind::Motion]), t0));
        assert!(!t.saw(&BTreeSet::from([Kind::Motion]), t0), "already active");
        assert!(t.tick(t0 + PRESS_PULSE + Duration::from_millis(1)));
        assert_eq!(t.current_at(t0 + Duration::from_secs(6)), BTreeSet::from([Detection::Motion]));
        assert!(t.tick(t0 + MOTION_HOLD + Duration::from_millis(1)));
        assert!(t.current_at(t0 + MOTION_HOLD + Duration::from_millis(1)).is_empty());
    }
}
