//! A camera's events from the API Gateway's Events and State WebSocket
//! (`/api/ws/events/v1`, XProtect 2023 R3 and later): the token in the
//! upgrade, `startSession` (a session resumed within its timeout, so no
//! event is lost over a reconnect), `addSubscription` for the camera
//! alone, then `{"events": [...]}` as they come. Each event names its type
//! by id; the type's name (the configuration API's `eventTypes`) says what
//! it is: motion started and stopped, a device's or an analytics event
//! about a person, a vehicle, an animal, a doorbell. Other events
//! (recording, communication) aren't detections and are left out.

use camstead_core::api::Detection;
use serde_json::{Value, json};

/// XProtect's own motion events (Milestone's samples' `event_types.py`).
pub const MOTION_STARTED: &str = "6eb95dd6-7ccc-4bce-99f8-af0d0b582d77";
pub const MOTION_STOPPED: &str = "6f55a7a7-d21c-4629-ac18-af1975e395a2";

/// Whether an event starts something, ends it, or is a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Begin,
    End,
    Pulse,
}

/// What an event type's name says, if it's a detection.
pub fn classify(name: &str) -> Option<(Vec<Detection>, Edge)> {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |set: &[&str]| words.iter().any(|w| set.contains(w));
    let mut kinds = Vec::new();
    if has(&[
        "person",
        "persons",
        "people",
        "human",
        "humans",
        "face",
        "faces",
        "pedestrian",
        "loitering",
    ]) {
        kinds.push(Detection::Person);
    }
    if has(&[
        "vehicle", "vehicles", "car", "cars", "truck", "plate", "lpr", "anpr", "bike", "bicycle",
    ]) {
        kinds.push(Detection::Vehicle);
    }
    if has(&["animal", "animals", "pet", "pets", "dog", "cat"]) {
        kinds.push(Detection::Pet);
    }
    if has(&["doorbell", "visitor", "doorstation"]) || lower.contains("door bell") || lower.contains("call button") {
        kinds.push(Detection::Visitor);
    }
    if kinds.is_empty() && has(&["motion", "movement"]) {
        kinds.push(Detection::Motion);
    }
    if kinds.is_empty() {
        return None;
    }
    let edge = if has(&["stopped", "stop", "ended", "end", "falling", "off", "cleared", "gone", "lost"]) {
        Edge::End
    } else if has(&["started", "start", "begin", "began", "rising"]) {
        Edge::Begin
    } else {
        Edge::Pulse
    };
    Some((kinds, edge))
}

/// What an event is for the hub: its detections and edge, by type id
/// (the built-in motion ids without a name).
pub fn kind_of(type_id: &str, name: Option<&str>) -> Option<(Vec<Detection>, Edge)> {
    match type_id.to_ascii_lowercase().as_str() {
        MOTION_STARTED => Some((vec![Detection::Motion], Edge::Begin)),
        MOTION_STOPPED => Some((vec![Detection::Motion], Edge::End)),
        _ => classify(name?),
    }
}

/// One event as the WebSocket sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub type_id: String,
    /// `cameras/<id>`, lower case.
    pub source: String,
    pub state_group: Option<String>,
}

/// The events of a message (`{"events": [...]}`), else `None` (a
/// command's answer).
pub fn events_of(v: &Value) -> Option<Vec<Event>> {
    let list = v["events"].as_array()?;
    Some(
        list.iter()
            .filter_map(|e| {
                Some(Event {
                    id: e["id"].as_str().unwrap_or_default().to_string(),
                    type_id: e["type"].as_str()?.to_ascii_lowercase(),
                    source: e["source"].as_str()?.to_ascii_lowercase(),
                    state_group: e["stategroupid"]
                        .as_str()
                        .or(e["stateGroupId"].as_str())
                        .filter(|s| !s.is_empty())
                        .map(str::to_ascii_lowercase),
                })
            })
            .collect(),
    )
}

pub fn start_session(command_id: u64, session: &str, last_event: &str) -> String {
    json!({ "command": "startSession", "commandId": command_id, "sessionId": session, "eventId": last_event }).to_string()
}

/// The camera's events only.
pub fn subscribe(command_id: u64, camera: &str) -> String {
    json!({
        "command": "addSubscription",
        "commandId": command_id,
        "filters": [{
            "modifier": "include",
            "resourceTypes": ["cameras"],
            "sourceIds": [camera],
            "eventTypes": ["*"]
        }]
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_event_types_mean() {
        assert_eq!(kind_of(MOTION_STARTED, None), Some((vec![Detection::Motion], Edge::Begin)));
        assert_eq!(
            kind_of(&MOTION_STOPPED.to_uppercase(), Some("whatever")),
            Some((vec![Detection::Motion], Edge::End))
        );
        assert_eq!(classify("Person detected"), Some((vec![Detection::Person], Edge::Pulse)));
        assert_eq!(classify("Vehicle Detection Started"), Some((vec![Detection::Vehicle], Edge::Begin)));
        assert_eq!(classify("Vehicle Detection Stopped"), Some((vec![Detection::Vehicle], Edge::End)));
        assert_eq!(classify("Doorbell pressed"), Some((vec![Detection::Visitor], Edge::Pulse)));
        assert_eq!(classify("Animal detected"), Some((vec![Detection::Pet], Edge::Pulse)));
        assert_eq!(classify("Recording Started"), None);
        assert_eq!(classify("Communication Error"), None);
        assert_eq!(classify("Card reader"), None, "a word, not a substring");
    }

    #[test]
    fn messages() {
        let v: Value = serde_json::from_str(
            r#"{"events":[{"specversion":"1.0","type":"6EB95DD6-7CCC-4BCE-99F8-AF0D0B582D77","source":"cameras/ABC","id":"e1","time":"2026-10-23T10:00:00Z","stategroupid":"G1","data":{}},{"source":"cameras/x"}]}"#,
        )
        .unwrap();
        let e = events_of(&v).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(
            (e[0].type_id.as_str(), e[0].source.as_str(), e[0].state_group.as_deref()),
            (MOTION_STARTED, "cameras/abc", Some("g1"))
        );
        assert!(events_of(&json!({ "commandId": 1, "status": 200 })).is_none());
        let s: Value = serde_json::from_str(&subscribe(2, "abc")).unwrap();
        assert_eq!(s["filters"][0]["sourceIds"][0], "abc");
        let st: Value = serde_json::from_str(&start_session(1, "", "")).unwrap();
        assert_eq!((st["command"].as_str(), st["sessionId"].as_str()), (Some("startSession"), Some("")));
    }
}
