//! Alarms: once a session sends `AlarmSet` ([`crate::frame::msg::GUARD`]),
//! the device pushes `AlarmInfo` messages on it (python-dvr's
//! `alarm_thread`, MIT):
//!
//! ```json
//! { "AlarmInfo": { "Channel": 0, "Event": "HumanDetect", "StartTime": "2026-10-19 10:00:00", "Status": "Start" },
//!   "Name": "AlarmInfo", "SessionID": "0x0000000B" }
//! ```
//!
//! What each event means for the hub ([`kind`]): `VideoMotion` → motion and
//! `HumanDetect` → person are the two python-dvr's samples show; the other
//! spellings (`HumanDetection`, `FaceDetection`, `CarShapeDetect`, …) are
//! names from Xiongmai's function lists, not seen on a device here.
//! `VideoBlind` (the view covered) is tampering, which the hub has no kind
//! for: the driver logs it. `VideoLoss`, alarm inputs and storage events
//! aren't detections.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use camstead_core::api::Detection;
use serde_json::Value;
use tokio::time::Instant;

/// One alarm the device pushed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alarm {
    /// 0-based; absent on some events.
    pub channel: Option<u8>,
    pub event: String,
    pub status: Status,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Start,
    Stop,
    /// No status, or another word: a moment.
    Other(String),
}

impl Alarm {
    /// The alarm in an `AlarmInfo` message (`AlarmInfo`, or the object its
    /// `Name` names).
    pub fn parse(v: &Value) -> Option<Self> {
        let info = match &v["AlarmInfo"] {
            Value::Object(_) => &v["AlarmInfo"],
            _ => &v[v["Name"].as_str().unwrap_or("AlarmInfo")],
        };
        let event = info["Event"].as_str().map(str::trim).filter(|e| !e.is_empty())?.to_string();
        let channel = info["Channel"]
            .as_u64()
            .or_else(|| info["Channel"].as_str().and_then(|s| s.trim().parse().ok()))
            .and_then(|n| u8::try_from(n).ok());
        let status = match info["Status"].as_str().map(|s| s.trim().to_ascii_lowercase()) {
            Some(s) if s == "start" => Status::Start,
            Some(s) if s == "stop" => Status::Stop,
            Some(s) => Status::Other(s),
            None => Status::Other(String::new()),
        };
        Some(Self { channel, event, status })
    }
}

/// What an event is for the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Detection(Detection),
    /// The view blocked (`VideoBlind`): logged, not a detection.
    Tampering,
    Nothing,
}

pub fn kind(event: &str) -> Kind {
    match event.trim().to_ascii_lowercase().as_str() {
        "videomotion" | "motiondetect" => Kind::Detection(Detection::Motion),
        // `HumanDection` is how Xiongmai spells it in `SystemFunction`.
        "humandetect" | "humandetection" | "humandection" | "facedetect" | "facedetection" => Kind::Detection(Detection::Person),
        "carshapedetect" | "carshapedetection" | "vehicledetect" | "vehicledetection" => Kind::Detection(Detection::Vehicle),
        "petdetect" | "petdetection" => Kind::Detection(Detection::Pet),
        "videoblind" => Kind::Tampering,
        _ => Kind::Nothing,
    }
}

/// What's active on one camera, from its alarms.
#[derive(Debug, Default)]
pub struct Activity {
    /// By event name: what it is and its last `Start`.
    held: BTreeMap<String, (Detection, Instant)>,
    moments: BTreeMap<Detection, Instant>,
}

impl Activity {
    pub fn apply(&mut self, a: &Alarm, now: Instant, pulse: Duration) {
        let Kind::Detection(d) = kind(&a.event) else {
            return;
        };
        match a.status {
            Status::Start => {
                self.held.insert(a.event.to_ascii_lowercase(), (d, now));
            }
            Status::Stop => {
                self.held.remove(&a.event.to_ascii_lowercase());
            }
            Status::Other(_) => {
                self.moments.insert(d, now + pulse);
            }
        }
    }

    /// Active at `now`: held kinds started within `held_max`, and moments.
    pub fn active(&self, now: Instant, held_max: Duration) -> BTreeSet<Detection> {
        let mut out: BTreeSet<Detection> = self
            .held
            .values()
            .filter(|(_, since)| now.saturating_duration_since(*since) < held_max)
            .map(|(d, _)| *d)
            .collect();
        out.extend(self.moments.iter().filter(|(_, until)| **until > now).map(|(d, _)| *d));
        out
    }

    /// Forgets what ended.
    pub fn expire(&mut self, now: Instant, held_max: Duration) {
        self.moments.retain(|_, until| *until > now);
        self.held.retain(|_, (_, since)| now.saturating_duration_since(*since) < held_max);
    }

    /// When something next ends by itself.
    pub fn next_end(&self, held_max: Duration) -> Option<Instant> {
        let held = self.held.values().map(|(_, since)| *since + held_max);
        self.moments.values().copied().chain(held).min()
    }
}

/// The kinds a device says it detects (`SystemFunction.AlarmFunction`);
/// motion always.
pub fn detections_of(system_function: Option<&Value>) -> Vec<Detection> {
    let mut out = BTreeSet::from([Detection::Motion]);
    if let Some(Value::Object(alarms)) = system_function.map(|f| &f["AlarmFunction"]) {
        for (k, v) in alarms {
            if v.as_bool() != Some(true) {
                continue;
            }
            match k.to_ascii_lowercase().as_str() {
                "humandection" | "humandetection" | "facedetection" => {
                    out.insert(Detection::Person);
                }
                "carshapedetection" | "vehicledetection" => {
                    out.insert(Detection::Vehicle);
                }
                "petdetection" => {
                    out.insert(Detection::Pet);
                }
                _ => {}
            }
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn alarm(event: &str, status: Status) -> Alarm {
        Alarm {
            channel: Some(0),
            event: event.into(),
            status,
        }
    }

    #[test]
    fn alarm_messages() {
        let v = json!({ "AlarmInfo": { "Channel": 2, "Event": "HumanDetect", "StartTime": "2026-10-19 10:00:00", "Status": "Start" },
                        "Name": "AlarmInfo", "SessionID": "0x0000000B" });
        assert_eq!(
            Alarm::parse(&v),
            Some(Alarm {
                channel: Some(2),
                event: "HumanDetect".into(),
                status: Status::Start
            })
        );
        let named = json!({ "Name": "AlarmInfo2", "AlarmInfo2": { "Event": "VideoMotion", "Status": "Stop", "Channel": "0" } });
        assert_eq!(Alarm::parse(&named).unwrap().status, Status::Stop);
        assert_eq!(Alarm::parse(&named).unwrap().channel, Some(0));
        assert_eq!(Alarm::parse(&json!({ "Name": "AlarmInfo", "AlarmInfo": {} })), None);
    }

    #[test]
    fn events_to_kinds() {
        assert_eq!(kind("VideoMotion"), Kind::Detection(Detection::Motion));
        assert_eq!(kind("HumanDetect"), Kind::Detection(Detection::Person));
        assert_eq!(kind("CarShapeDetect"), Kind::Detection(Detection::Vehicle));
        assert_eq!(kind("VideoBlind"), Kind::Tampering);
        for e in ["VideoLoss", "LocalAlarm", "StorageNotExist", "NetAbort", ""] {
            assert_eq!(kind(e), Kind::Nothing, "{e}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn starts_are_held_until_their_stop_or_too_long() {
        let (pulse, held_max) = (Duration::from_secs(5), Duration::from_secs(120));
        let mut a = Activity::default();
        let t0 = Instant::now();
        a.apply(&alarm("VideoMotion", Status::Start), t0, pulse);
        a.apply(&alarm("HumanDetect", Status::Start), t0, pulse);
        a.apply(&alarm("VideoBlind", Status::Start), t0, pulse);
        assert_eq!(a.active(t0, held_max), BTreeSet::from([Detection::Motion, Detection::Person]));
        a.apply(&alarm("VideoMotion", Status::Stop), t0, pulse);
        assert_eq!(a.active(t0, held_max), BTreeSet::from([Detection::Person]));
        // No Stop for the person: gone after held_max.
        assert_eq!(a.next_end(held_max), Some(t0 + held_max));
        let later = t0 + held_max;
        assert!(a.active(later, held_max).is_empty());
        a.expire(later, held_max);
        assert_eq!(a.next_end(held_max), None);
        // A moment (no status) passes by itself.
        a.apply(&alarm("HumanDetect", Status::Other(String::new())), later, pulse);
        assert_eq!(a.active(later, held_max), BTreeSet::from([Detection::Person]));
        assert!(a.active(later + pulse, held_max).is_empty());
    }

    #[test]
    fn what_a_device_says_it_detects() {
        let f = json!({ "AlarmFunction": { "MotionDetect": true, "HumanDection": true, "BlindDetect": true, "CarShapeDetection": false } });
        assert_eq!(detections_of(Some(&f)), vec![Detection::Motion, Detection::Person]);
        assert_eq!(detections_of(None), vec![Detection::Motion]);
    }
}
