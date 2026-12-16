//! What Home Assistant has: its `camera.*` entities, and the sensors of
//! each (motion, a person, a doorbell's ring), read over the WebSocket.
//!
//! - `get_states`: every entity's state and attributes (a camera's
//!   `friendly_name`, `supported_features` with `STREAM` = 2, a sensor's
//!   `device_class`).
//! - `camera/capabilities`: whether a camera has WebRTC (`web_rtc` in
//!   `frontend_stream_types`: its own, or through Home Assistant's go2rtc).
//! - `config/entity_registry/list` and `config/device_registry/list`:
//!   which device each entity belongs to, so a camera's sensors are the
//!   binary sensors and event entities of its device (a camera without a
//!   device: the sensors named after it, `binary_sensor.<camera>_…`).
//!
//! Home Assistant has no person or doorbell device class: integrations
//! name them (Reolink's person sensor is `device_class: motion` with
//! `translation_key: person`, its doorbell `visitor`), so a sensor's kind
//! comes from its translation key and name first, then its class.

use std::collections::{BTreeSet, HashMap};

use camstead_core::api::Detection;
use serde_json::{Value, json};

use crate::client::Error;
use crate::ws::Conn;

/// `supported_features`: the camera can stream.
pub const STREAM: u64 = 2;

/// One of Home Assistant's cameras.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    pub entity_id: String,
    pub name: String,
    pub model: Option<String>,
    pub available: bool,
    pub stream: bool,
    /// Home Assistant offers it over WebRTC.
    pub webrtc: bool,
    pub device_id: Option<String>,
}

/// How a sensor says what it saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Says {
    /// A binary sensor: on while it sees it.
    State,
    /// An event entity: each new state is one event (a ring).
    Event,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sensor {
    pub entity_id: String,
    pub kinds: BTreeSet<Detection>,
    pub says: Says,
}

/// Every camera, sorted by entity id (a camera added later to Home
/// Assistant keeps the others' channel numbers unless it sorts before
/// them), with its sensors.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub cameras: Vec<Camera>,
    pub sensors: HashMap<String, Vec<Sensor>>,
}

impl Listing {
    pub fn camera(&self, entity_id: &str) -> Option<(usize, &Camera)> {
        self.cameras.iter().enumerate().find(|(_, c)| c.entity_id == entity_id)
    }

    pub fn sensors_of(&self, entity_id: &str) -> &[Sensor] {
        self.sensors.get(entity_id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// What a camera's sensors can say.
    pub fn detections(&self, entity_id: &str) -> Vec<Detection> {
        let set: BTreeSet<Detection> = self.sensors_of(entity_id).iter().flat_map(|s| s.kinds.iter().copied()).collect();
        set.into_iter().collect()
    }
}

/// The part after the domain: `front_door` of `camera.front_door`.
pub fn object_id(entity_id: &str) -> &str {
    entity_id.split_once('.').map_or(entity_id, |(_, o)| o)
}

fn domain(entity_id: &str) -> &str {
    entity_id.split_once('.').map_or("", |(d, _)| d)
}

/// What a sensor sees, from its translation key, its names and its class.
pub fn kinds_of(says: Says, entity_id: &str, device_class: Option<&str>, hints: &[&str], event_types: &[String]) -> BTreeSet<Detection> {
    let words = hints
        .iter()
        .chain(std::iter::once(&object_id(entity_id)))
        .map(|s| s.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    let has = |w: &[&str]| w.iter().any(|x| words.contains(x));
    let class = device_class.unwrap_or_default();
    let mut set = BTreeSet::new();
    match says {
        Says::Event => {
            if class == "doorbell" || event_types.iter().any(|t| t == "ring") || has(&["doorbell", "ring", "visitor", "ding"]) {
                set.insert(Detection::Visitor);
            } else if class == "motion" || has(&["motion"]) {
                set.insert(Detection::Motion);
            }
        }
        Says::State => {
            if has(&["visitor", "doorbell", "ding", "ringing"]) {
                set.insert(Detection::Visitor);
            } else if has(&["person", "people", "human", "face"]) {
                set.insert(Detection::Person);
            } else if has(&["vehicle", "car_", "_car", " car", "license_plate"]) {
                set.insert(Detection::Vehicle);
            } else if has(&["pet", "animal", "dog", "cat_", "_cat", " cat"]) {
                set.insert(Detection::Pet);
            } else if has(&["cry", "baby"]) {
                set.insert(Detection::Cry);
            } else if ["motion", "moving", "occupancy", "presence"].contains(&class) || has(&["motion"]) {
                set.insert(Detection::Motion);
            }
        }
    }
    set
}

/// Everything, read now.
pub async fn read(conn: &Conn) -> Result<Listing, Error> {
    let states = conn.call(json!({ "type": "get_states" })).await?;
    let states = states.as_array().cloned().unwrap_or_default();
    // The registries need no admin; an older or locked-down server may
    // still refuse them: then sensors go by name only.
    let registry = conn
        .call(json!({ "type": "config/entity_registry/list" }))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let devices = conn
        .call(json!({ "type": "config/device_registry/list" }))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut listing = build(&states, &registry, &devices);
    for cam in &mut listing.cameras {
        if !cam.stream {
            continue;
        }
        let caps = conn
            .call(json!({ "type": "camera/capabilities", "entity_id": cam.entity_id }))
            .await
            .unwrap_or(Value::Null);
        cam.webrtc = caps["frontend_stream_types"]
            .as_array()
            .is_some_and(|a| a.iter().any(|t| t == "web_rtc"));
    }
    Ok(listing)
}

/// The listing from what the three commands said (`webrtc` still false).
pub fn build(states: &[Value], registry: &[Value], devices: &[Value]) -> Listing {
    struct Entry<'a> {
        device: Option<&'a str>,
        translation_key: Option<&'a str>,
        original_name: Option<&'a str>,
        disabled: bool,
    }
    let entries: HashMap<&str, Entry> = registry
        .iter()
        .filter_map(|e| {
            Some((
                e["entity_id"].as_str()?,
                Entry {
                    device: e["device_id"].as_str(),
                    translation_key: e["translation_key"].as_str(),
                    original_name: e["original_name"].as_str(),
                    disabled: !e["disabled_by"].is_null(),
                },
            ))
        })
        .collect();
    let models: HashMap<&str, String> = devices
        .iter()
        .filter_map(|d| {
            let id = d["id"].as_str()?;
            let model = [d["manufacturer"].as_str(), d["model"].as_str()]
                .into_iter()
                .flatten()
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (!model.is_empty()).then_some((id, model))
        })
        .collect();
    let mut cameras: Vec<Camera> = states
        .iter()
        .filter_map(|s| {
            let id = s["entity_id"].as_str()?;
            if domain(id) != "camera" || entries.get(id).is_some_and(|e| e.disabled) {
                return None;
            }
            let attrs = &s["attributes"];
            let device = entries.get(id).and_then(|e| e.device).map(str::to_string);
            let model = device.as_deref().and_then(|d| models.get(d).cloned()).or_else(|| {
                let m = [attrs["brand"].as_str(), attrs["model_name"].as_str()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ");
                (!m.is_empty()).then_some(m)
            });
            Some(Camera {
                entity_id: id.to_string(),
                name: attrs["friendly_name"]
                    .as_str()
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or(object_id(id))
                    .to_string(),
                model,
                available: !matches!(s["state"].as_str(), Some("unavailable") | Some("unknown") | None),
                stream: attrs["supported_features"].as_u64().unwrap_or(0) & STREAM != 0,
                webrtc: false,
                device_id: device,
            })
        })
        .collect();
    cameras.sort_by(|a, b| a.entity_id.cmp(&b.entity_id));
    let mut sensors: HashMap<String, Vec<Sensor>> = HashMap::new();
    for s in states {
        let Some(id) = s["entity_id"].as_str() else { continue };
        let says = match domain(id) {
            "binary_sensor" => Says::State,
            "event" => Says::Event,
            _ => continue,
        };
        let entry = entries.get(id);
        if entry.is_some_and(|e| e.disabled) {
            continue;
        }
        let attrs = &s["attributes"];
        let device = entry.and_then(|e| e.device);
        // Its camera: the one on its device, else the one it's named after.
        let owner = cameras
            .iter()
            .find(|c| device.is_some() && c.device_id.as_deref() == device)
            .or_else(|| {
                let oid = object_id(id);
                cameras
                    .iter()
                    .filter(|c| oid.starts_with(&format!("{}_", object_id(&c.entity_id))))
                    .max_by_key(|c| c.entity_id.len())
            });
        let Some(owner) = owner else { continue };
        let hints: Vec<&str> = [
            entry.and_then(|e| e.translation_key),
            entry.and_then(|e| e.original_name),
            attrs["friendly_name"].as_str(),
        ]
        .into_iter()
        .flatten()
        .collect();
        let event_types: Vec<String> = attrs["event_types"]
            .as_array()
            .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let kinds = kinds_of(says, id, attrs["device_class"].as_str(), &hints, &event_types);
        if kinds.is_empty() {
            continue;
        }
        sensors.entry(owner.entity_id.clone()).or_default().push(Sensor {
            entity_id: id.to_string(),
            kinds,
            says,
        });
    }
    for list in sensors.values_mut() {
        list.sort_by(|a, b| a.entity_id.cmp(&b.entity_id));
    }
    Listing { cameras, sensors }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(id: &str, state: &str, attrs: Value) -> Value {
        json!({ "entity_id": id, "state": state, "attributes": attrs })
    }

    #[test]
    fn cameras_and_their_sensors() {
        let states = vec![
            state(
                "camera.front_door",
                "idle",
                json!({ "friendly_name": "Front door", "supported_features": 3 }),
            ),
            state(
                "camera.garden",
                "streaming",
                json!({ "friendly_name": "Garden", "supported_features": 2, "brand": "Generic" }),
            ),
            state(
                "camera.attic",
                "unavailable",
                json!({ "friendly_name": "Attic", "supported_features": 0 }),
            ),
            state(
                "binary_sensor.front_door_person",
                "off",
                json!({ "device_class": "motion", "friendly_name": "Front door Person" }),
            ),
            state("binary_sensor.front_door_motion", "on", json!({ "device_class": "motion" })),
            state("binary_sensor.front_door_online", "on", json!({ "device_class": "connectivity" })),
            state("binary_sensor.reo_visitor", "off", json!({ "friendly_name": "Front door Visitor" })),
            state(
                "event.front_door_ding",
                "2026-10-23T10:00:00.000+00:00",
                json!({ "device_class": "doorbell", "event_types": ["ring"] }),
            ),
            state("binary_sensor.garden_motion", "off", json!({ "device_class": "motion" })),
            state(
                "binary_sensor.garden_vehicle_detected",
                "off",
                json!({ "device_class": "occupancy" }),
            ),
            state("binary_sensor.kitchen_motion", "off", json!({ "device_class": "motion" })),
            state("light.porch", "on", json!({})),
        ];
        let registry = vec![
            json!({ "entity_id": "camera.front_door", "device_id": "dev1", "disabled_by": null }),
            json!({ "entity_id": "binary_sensor.front_door_person", "device_id": "dev1", "translation_key": "person", "disabled_by": null }),
            json!({ "entity_id": "binary_sensor.front_door_motion", "device_id": "dev1", "translation_key": "motion", "disabled_by": null }),
            json!({ "entity_id": "binary_sensor.reo_visitor", "device_id": "dev1", "translation_key": "visitor", "disabled_by": null }),
            json!({ "entity_id": "event.front_door_ding", "device_id": "dev1", "disabled_by": null }),
            json!({ "entity_id": "binary_sensor.front_door_online", "device_id": "dev1", "disabled_by": null }),
        ];
        let devices = vec![json!({ "id": "dev1", "manufacturer": "Reolink", "model": "Video Doorbell PoE" })];
        let l = build(&states, &registry, &devices);
        let ids: Vec<&str> = l.cameras.iter().map(|c| c.entity_id.as_str()).collect();
        assert_eq!(ids, ["camera.attic", "camera.front_door", "camera.garden"]);
        let (i, door) = l.camera("camera.front_door").unwrap();
        assert_eq!(i, 1);
        assert_eq!(door.model.as_deref(), Some("Reolink Video Doorbell PoE"));
        assert!(door.stream && door.available);
        assert!(!l.camera("camera.attic").unwrap().1.available);
        assert_eq!(l.camera("camera.garden").unwrap().1.model.as_deref(), Some("Generic"));
        let door_sensors: Vec<(&str, Vec<Detection>, Says)> = l
            .sensors_of("camera.front_door")
            .iter()
            .map(|s| (s.entity_id.as_str(), s.kinds.iter().copied().collect(), s.says))
            .collect();
        assert_eq!(
            door_sensors,
            [
                ("binary_sensor.front_door_motion", vec![Detection::Motion], Says::State),
                ("binary_sensor.front_door_person", vec![Detection::Person], Says::State),
                ("binary_sensor.reo_visitor", vec![Detection::Visitor], Says::State),
                ("event.front_door_ding", vec![Detection::Visitor], Says::Event),
            ]
        );
        // No device: by name.
        let garden: Vec<Vec<Detection>> = l
            .sensors_of("camera.garden")
            .iter()
            .map(|s| s.kinds.iter().copied().collect())
            .collect();
        assert_eq!(garden, [vec![Detection::Motion], vec![Detection::Vehicle]]);
        assert_eq!(
            l.detections("camera.front_door"),
            [Detection::Motion, Detection::Person, Detection::Visitor]
        );
        assert!(l.sensors_of("camera.attic").is_empty());
    }

    #[test]
    fn disabled_entities_are_left_out() {
        let states = vec![
            state("camera.a", "idle", json!({ "supported_features": 2 })),
            state("camera.b", "idle", json!({ "supported_features": 2 })),
        ];
        let registry = vec![json!({ "entity_id": "camera.b", "disabled_by": "user" })];
        let l = build(&states, &registry, &[]);
        assert_eq!(l.cameras.len(), 1);
        assert_eq!(l.cameras[0].name, "a");
    }
}
