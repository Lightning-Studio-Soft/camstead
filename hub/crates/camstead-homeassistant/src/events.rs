//! A camera's detections from its sensors: `subscribe_entities` on the
//! WebSocket with the camera and its sensors (no admin needed), whose first
//! event is everything's state now (`a`) and the rest what changed (`c`:
//! `+` the new values, `-` what went, `r` an entity removed).
//!
//! A binary sensor is on while it sees (a tracked state); an event entity
//! (a doorbell's `ring`) is one press each time its state (the event's
//! time) changes, never for the state it had when the subscription began.
//! The camera itself going `unavailable` ends the stream, so the hub marks
//! it offline and subscribes again.

use std::collections::{BTreeSet, HashMap};

use camstead_bridge::Tracker;
use camstead_core::api::Detection;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::entities::{Says, Sensor};

/// What one message changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A sensor is on or off now.
    State { entity: String, on: bool },
    /// An event entity fired.
    Fired { entity: String },
    /// The camera is (un)available now.
    Camera { available: bool },
    /// The camera or a sensor was removed from Home Assistant.
    Removed { entity: String },
}

fn on(state: &str) -> bool {
    state == "on"
}

fn available(state: &str) -> bool {
    !matches!(state, "unavailable" | "unknown")
}

/// A camera's view of the subscription.
#[derive(Debug)]
pub struct Reader {
    camera: String,
    kinds: HashMap<String, (Says, BTreeSet<Detection>)>,
    /// An event entity's last state, to tell a new event from the one it had.
    last: HashMap<String, String>,
    started: bool,
}

impl Reader {
    pub fn new(camera: &str, sensors: &[Sensor]) -> Self {
        Self {
            camera: camera.to_string(),
            kinds: sensors.iter().map(|s| (s.entity_id.clone(), (s.says, s.kinds.clone()))).collect(),
            last: HashMap::new(),
            started: false,
        }
    }

    /// What `subscribe_entities` should watch.
    pub fn command(&self) -> Value {
        let mut ids: Vec<&str> = std::iter::once(self.camera.as_str())
            .chain(self.kinds.keys().map(String::as_str))
            .collect();
        ids.sort_unstable();
        json!({ "type": "subscribe_entities", "entity_ids": ids })
    }

    /// One subscription event, as changes.
    pub fn read(&mut self, ev: &Value) -> Vec<Change> {
        let mut out = Vec::new();
        if let Some(all) = ev["a"].as_object() {
            let first = !self.started;
            self.started = true;
            for (id, s) in all {
                let state = s["s"].as_str().unwrap_or_default();
                self.apply(id, state, first, &mut out);
            }
        }
        if let Some(changed) = ev["c"].as_object() {
            for (id, diff) in changed {
                if let Some(state) = diff["+"]["s"].as_str() {
                    self.apply(id, state, false, &mut out);
                }
            }
        }
        if let Some(removed) = ev["r"].as_array() {
            for id in removed.iter().filter_map(Value::as_str) {
                if id == self.camera || self.kinds.contains_key(id) {
                    out.push(Change::Removed { entity: id.to_string() });
                }
            }
        }
        out
    }

    fn apply(&mut self, id: &str, state: &str, first: bool, out: &mut Vec<Change>) {
        if id == self.camera {
            out.push(Change::Camera {
                available: available(state),
            });
            return;
        }
        let Some((says, _)) = self.kinds.get(id) else { return };
        match says {
            Says::State => out.push(Change::State {
                entity: id.to_string(),
                on: on(state),
            }),
            Says::Event => {
                let before = self.last.insert(id.to_string(), state.to_string());
                // The state it had when the subscription began isn't an
                // event, nor is one Home Assistant restored or lost.
                if !first && available(state) && before.as_deref() != Some(state) {
                    out.push(Change::Fired { entity: id.to_string() });
                }
            }
        }
    }

    /// `change` into the tracker; `false` when the camera went (the
    /// stream ends).
    pub fn track(&self, change: &Change, tracker: &mut Tracker, now: Instant) -> bool {
        match change {
            Change::State { entity, on } => {
                let kinds = self.kinds.get(entity).map(|(_, k)| k.clone()).unwrap_or_default();
                tracker.set(entity, kinds, *on, now);
                true
            }
            Change::Fired { entity } => {
                let kinds = self.kinds.get(entity).map(|(_, k)| k.clone()).unwrap_or_default();
                tracker.pulse(kinds, now);
                true
            }
            Change::Camera { available } => *available,
            Change::Removed { entity } => *entity != self.camera,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sensors() -> Vec<Sensor> {
        vec![
            Sensor {
                entity_id: "binary_sensor.door_person".into(),
                kinds: [Detection::Person].into(),
                says: Says::State,
            },
            Sensor {
                entity_id: "event.door_ding".into(),
                kinds: [Detection::Visitor].into(),
                says: Says::Event,
            },
        ]
    }

    #[tokio::test(start_paused = true)]
    async fn a_snapshot_then_changes() {
        let mut r = Reader::new("camera.door", &sensors());
        assert_eq!(
            r.command(),
            json!({ "type": "subscribe_entities", "entity_ids": ["binary_sensor.door_person", "camera.door", "event.door_ding"] })
        );
        let snap = json!({ "a": {
            "camera.door": { "s": "idle", "a": {} },
            "binary_sensor.door_person": { "s": "on", "a": {} },
            "event.door_ding": { "s": "2026-10-23T09:00:00.000+00:00", "a": {} }
        }});
        let mut changes = r.read(&snap);
        changes.sort_by_key(|c| format!("{c:?}"));
        assert_eq!(
            changes,
            [
                Change::Camera { available: true },
                Change::State {
                    entity: "binary_sensor.door_person".into(),
                    on: true
                },
            ]
        );
        let mut t = Tracker::new(Duration::from_secs(5), Duration::from_secs(600));
        let now = Instant::now();
        for c in &changes {
            assert!(r.track(c, &mut t, now));
        }
        assert_eq!(t.active(now), [Detection::Person].into());
        // A ring, its state's next time; then the same state again (a
        // reconnect's diff) isn't another.
        let ring = json!({ "c": { "event.door_ding": { "+": { "s": "2026-10-23T10:00:00.000+00:00", "lc": 1.0 } } } });
        assert_eq!(
            r.read(&ring),
            [Change::Fired {
                entity: "event.door_ding".into()
            }]
        );
        assert!(r.read(&ring).is_empty());
        let off = json!({ "c": { "binary_sensor.door_person": { "+": { "s": "off" } } } });
        let c = r.read(&off);
        r.track(&c[0], &mut t, now + Duration::from_secs(30));
        // An attribute-only diff (the camera's token every 5 minutes) is nothing.
        assert!(
            r.read(&json!({ "c": { "camera.door": { "+": { "a": { "access_token": "x" } } } } }))
                .is_empty()
        );
        let gone = r.read(&json!({ "c": { "camera.door": { "+": { "s": "unavailable" } } } }));
        assert_eq!(gone, [Change::Camera { available: false }]);
        assert!(!r.track(&gone[0], &mut t, now));
        let removed = r.read(&json!({ "r": ["camera.door", "light.x"] }));
        assert_eq!(
            removed,
            [Change::Removed {
                entity: "camera.door".into()
            }]
        );
    }
}
