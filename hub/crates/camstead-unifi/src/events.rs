//! The integration API's two WebSockets, as frames, and what one camera's
//! detections are from them.
//!
//! - `/v1/subscribe/events`: `{"type":"add"|"update","item":{…event…}}`.
//!   An `add` may be partial (a motion start without its smart types), and
//!   an `update` carries only what changed (`end`, more `smartDetectTypes`),
//!   so events are kept by id and merged. An `update` may also be the first
//!   the hub hears of an event (born open, or born already ended), and an
//!   ended event's `end` is sent again now and then. Seen in uiprotect's
//!   recorded frames (MIT).
//! - `/v1/subscribe/devices`: `{"type":"add"|"update"|"remove","item":{…}}`,
//!   partial too; a bulk frame's `item.id` is a list of ids sharing one
//!   payload. The driver reads a camera's `state` and `name` from it.
//!
//! A [`Tracker`] turns one camera's events into the set of detections
//! active now: an open event until its `end` (or [`Timing::event_ttl`],
//! should the end never come), a ring or an event that arrived ended for
//! [`Timing::pulse`].

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::Duration;

use camstead_core::api::Detection;
use serde_json::Value;
use tokio::time::Instant;

use crate::protect::event_kinds;

/// What a frame does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Add,
    Update,
    Remove,
}

impl Action {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "add" => Some(Self::Add),
            "update" => Some(Self::Update),
            "remove" => Some(Self::Remove),
            _ => None,
        }
    }
}

/// One frame from either WebSocket.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Event(EventFrame),
    Device(DeviceFrame),
}

/// An event's fields, as far as the frame has them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EventFrame {
    pub action: Option<Action>,
    pub id: String,
    /// `motion`, `smartDetectZone`, `ring`… (missing in most updates).
    pub kind: Option<String>,
    /// The camera (missing in most updates).
    pub device: Option<String>,
    /// `Some(None)`: `end` is there and `null`.
    pub end: Option<Option<i64>>,
    pub smart: Option<Vec<String>>,
}

/// A device's change: which, and the fields the driver reads.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceFrame {
    pub action: Action,
    pub model: String,
    pub ids: Vec<String>,
    pub state: Option<String>,
    pub name: Option<String>,
}

/// A text frame from either socket; `None` for anything the driver doesn't
/// use (another model, a malformed frame).
pub fn parse(text: &str) -> Option<Frame> {
    let v: Value = serde_json::from_str(text).ok()?;
    let action = Action::parse(v["type"].as_str()?)?;
    let item = &v["item"];
    let model = item["modelKey"].as_str()?;
    if model == "event" {
        let id = item["id"].as_str()?.to_string();
        let end = match item.get("end") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(n) => Some(n.as_f64().map(|f| f as i64)),
        };
        let smart = item.get("smartDetectTypes").map(|s| {
            s.as_array()
                .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
                .unwrap_or_default()
        });
        return Some(Frame::Event(EventFrame {
            action: Some(action),
            id,
            kind: item["type"].as_str().map(str::to_string),
            device: item["device"].as_str().map(str::to_string),
            end,
            smart,
        }));
    }
    let ids = match &item["id"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => return None,
    };
    Some(Frame::Device(DeviceFrame {
        action,
        model: model.to_string(),
        ids,
        state: item["state"].as_str().map(str::to_string),
        name: item["name"].as_str().map(str::to_string),
    }))
}

#[derive(Debug, Clone)]
struct Open {
    kind: String,
    smart: Vec<String>,
    kinds: BTreeSet<Detection>,
    /// When it counts as over without an `end`.
    until: Instant,
    /// A pulse: its `end` is ignored, it lasts until `until`.
    pulse: bool,
}

/// One camera's open events.
#[derive(Debug)]
pub struct Tracker {
    camera: String,
    pulse: Duration,
    ttl: Duration,
    open: HashMap<String, Open>,
    /// Ids that ended lately: a resent `end` isn't a new event.
    ended: VecDeque<String>,
}

const REMEMBER_ENDED: usize = 128;

impl Tracker {
    pub fn new(camera: &str, pulse: Duration, ttl: Duration) -> Self {
        Self {
            camera: camera.to_string(),
            pulse,
            ttl,
            open: HashMap::new(),
            ended: VecDeque::new(),
        }
    }

    fn finish(&mut self, id: &str) {
        self.open.remove(id);
        if !self.ended.iter().any(|e| e == id) {
            self.ended.push_back(id.to_string());
            if self.ended.len() > REMEMBER_ENDED {
                self.ended.pop_front();
            }
        }
    }

    /// Applies one event frame (another camera's are ignored).
    pub fn apply(&mut self, f: &EventFrame, now: Instant) {
        if let Some(open) = self.open.get_mut(&f.id) {
            if let Some(smart) = &f.smart {
                open.smart = smart.clone();
                let kinds = event_kinds(&open.kind, &open.smart);
                if !kinds.is_empty() {
                    open.kinds = kinds;
                }
            }
            if matches!(f.end, Some(Some(_))) && !open.pulse {
                let id = f.id.clone();
                self.finish(&id);
            }
            return;
        }
        if self.ended.iter().any(|e| *e == f.id) {
            return;
        }
        // First heard of: it must say what and where.
        let (Some(kind), Some(device)) = (&f.kind, &f.device) else {
            return;
        };
        if *device != self.camera {
            return;
        }
        let smart = f.smart.clone().unwrap_or_default();
        let kinds = event_kinds(kind, &smart);
        if kinds.is_empty() {
            return;
        }
        let born_ended = matches!(f.end, Some(Some(_)));
        let pulse = kind == "ring" || born_ended;
        self.open.insert(
            f.id.clone(),
            Open {
                kind: kind.clone(),
                smart,
                kinds,
                until: now + if pulse { self.pulse } else { self.ttl },
                pulse,
            },
        );
    }

    /// Ends what has run out by `now`.
    pub fn expire(&mut self, now: Instant) {
        let done: Vec<String> = self.open.iter().filter(|(_, o)| o.until <= now).map(|(id, _)| id.clone()).collect();
        for id in done {
            self.finish(&id);
        }
    }

    /// The detections active at `now`.
    pub fn active(&self, now: Instant) -> BTreeSet<Detection> {
        self.open
            .values()
            .filter(|o| o.until > now)
            .flat_map(|o| o.kinds.iter().copied())
            .collect()
    }

    /// When the next event runs out by itself.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.open.values().map(|o| o.until).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAM: &str = "66f1a2b3c4d5e6f708091a2b";

    fn ev(text: &str) -> EventFrame {
        match parse(text) {
            Some(Frame::Event(e)) => e,
            other => panic!("not an event: {other:?}"),
        }
    }

    fn tracker() -> Tracker {
        Tracker::new(CAM, Duration::from_secs(5), Duration::from_secs(300))
    }

    #[test]
    fn frames_of_both_sockets() {
        let e = ev(
            r#"{"type":"add","item":{"id":"e1","modelKey":"event","type":"smartDetectZone","start":1735690000000,"device":"cam","smartDetectTypes":["person"]}}"#,
        );
        assert_eq!(e.action, Some(Action::Add));
        assert_eq!(
            (e.kind.as_deref(), e.device.as_deref(), e.end),
            (Some("smartDetectZone"), Some("cam"), None)
        );
        assert_eq!(e.smart, Some(vec!["person".to_string()]));
        let u = ev(r#"{"type":"update","item":{"id":"e1","modelKey":"event","end":1735690010000}}"#);
        assert_eq!((u.kind, u.device, u.end), (None, None, Some(Some(1735690010000))));
        let n = ev(r#"{"type":"add","item":{"id":"e2","modelKey":"event","type":"motion","start":1,"end":null,"device":"cam"}}"#);
        assert_eq!(n.end, Some(None));
        match parse(r#"{"type":"update","item":{"id":["a","b"],"modelKey":"camera","state":"DISCONNECTED"}}"#) {
            Some(Frame::Device(d)) => {
                assert_eq!(
                    (d.action, d.model.as_str(), d.state.as_deref()),
                    (Action::Update, "camera", Some("DISCONNECTED"))
                );
                assert_eq!(d.ids, ["a", "b"]);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"{"type":"add","item":{"id":"x"}}"#), None);
        assert_eq!(parse(r#"{"type":"other","item":{"id":"x","modelKey":"event"}}"#), None);
    }

    #[test]
    fn a_smart_detection_lives_from_its_add_to_its_end() {
        // uiprotect's recorded lifecycle: add, more types, end, the end again.
        let mut t = tracker();
        let now = Instant::now();
        t.apply(&ev(&format!(r#"{{"type":"add","item":{{"id":"e1","modelKey":"event","type":"smartDetectZone","start":1,"device":"{CAM}","smartDetectTypes":["person"]}}}}"#)), now);
        assert_eq!(t.active(now), BTreeSet::from([Detection::Person]));
        t.apply(
            &ev(r#"{"type":"update","item":{"id":"e1","modelKey":"event","smartDetectTypes":["person","vehicle"]}}"#),
            now,
        );
        assert_eq!(t.active(now), BTreeSet::from([Detection::Person, Detection::Vehicle]));
        t.apply(&ev(r#"{"type":"update","item":{"id":"e1","modelKey":"event","end":10}}"#), now);
        assert!(t.active(now).is_empty());
        t.apply(&ev(r#"{"type":"update","item":{"id":"e1","modelKey":"event","end":10}}"#), now);
        t.apply(&ev(&format!(r#"{{"type":"update","item":{{"id":"e1","modelKey":"event","type":"smartDetectZone","start":1,"end":10,"device":"{CAM}","smartDetectTypes":["person"]}}}}"#)), now);
        assert!(t.active(now).is_empty(), "a resent end is no new event");
        assert_eq!(t.next_deadline(), None);
    }

    #[test]
    fn other_cameras_and_unknown_updates_are_ignored() {
        let mut t = tracker();
        let now = Instant::now();
        t.apply(
            &ev(r#"{"type":"add","item":{"id":"o1","modelKey":"event","type":"motion","start":1,"device":"another"}}"#),
            now,
        );
        t.apply(&ev(r#"{"type":"update","item":{"id":"unseen","modelKey":"event","end":5}}"#), now);
        t.apply(
            &ev(&format!(
                r#"{{"type":"add","item":{{"id":"s1","modelKey":"event","type":"sensorOpened","start":1,"device":"{CAM}"}}}}"#
            )),
            now,
        );
        assert!(t.active(now).is_empty());
        // Born open in an update: it counts.
        t.apply(&ev(&format!(r#"{{"type":"update","item":{{"id":"u1","modelKey":"event","type":"smartDetectZone","start":1,"device":"{CAM}","smartDetectTypes":["package"]}}}}"#)), now);
        assert_eq!(t.active(now), BTreeSet::from([Detection::Motion]));
    }

    #[test]
    fn rings_and_events_born_ended_are_pulses() {
        let mut t = tracker();
        let now = Instant::now();
        t.apply(
            &ev(&format!(
                r#"{{"type":"add","item":{{"id":"r1","modelKey":"event","type":"ring","start":1,"end":1,"device":"{CAM}"}}}}"#
            )),
            now,
        );
        assert_eq!(t.active(now), BTreeSet::from([Detection::Visitor]));
        // Its end doesn't cut it short.
        t.apply(&ev(r#"{"type":"update","item":{"id":"r1","modelKey":"event","end":2}}"#), now);
        assert_eq!(t.active(now + Duration::from_secs(4)), BTreeSet::from([Detection::Visitor]));
        assert_eq!(t.next_deadline(), Some(now + Duration::from_secs(5)));
        t.expire(now + Duration::from_secs(5));
        assert!(t.active(now + Duration::from_secs(5)).is_empty());
        t.apply(&ev(&format!(r#"{{"type":"update","item":{{"id":"b1","modelKey":"event","type":"smartDetectLine","start":1,"end":6,"device":"{CAM}","smartDetectTypes":["animal"]}}}}"#)), now);
        assert_eq!(t.active(now), BTreeSet::from([Detection::Pet]));
    }

    #[test]
    fn an_event_whose_end_never_comes_ends_by_itself() {
        let mut t = tracker();
        let now = Instant::now();
        t.apply(
            &ev(&format!(
                r#"{{"type":"add","item":{{"id":"m1","modelKey":"event","type":"motion","start":1,"device":"{CAM}"}}}}"#
            )),
            now,
        );
        assert_eq!(t.active(now + Duration::from_secs(299)), BTreeSet::from([Detection::Motion]));
        t.expire(now + Duration::from_secs(300));
        assert!(t.active(now + Duration::from_secs(300)).is_empty());
    }
}
