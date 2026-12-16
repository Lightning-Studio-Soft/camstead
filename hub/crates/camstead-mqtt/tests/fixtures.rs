//! `contracts/mqtt.md` by example: for the hub and camera in
//! `contracts/fixtures/mqtt/input.json`, the bridge publishes exactly
//! `published.json` (in that order, all retained), clears `removed.json` when
//! the camera goes, and reads `commands.json` as listed.
//!
//! After an intended change, `CAMSTEAD_BLESS=1 cargo test -p camstead-mqtt
//! --test fixtures` rewrites `published.json` and `removed.json`; review the
//! diff like any contract change.

use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use bytes::Bytes;
use camstead_core::api::{Camera, LightState, ModeKind};
use camstead_mqtt::HubInfo;
use camstead_mqtt::ha::{self, CameraState, Retained};
use camstead_mqtt::topics::Topics;
use serde::Deserialize;
use serde_json::{Value, json};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/fixtures/mqtt")
}

fn read(file: &str) -> Value {
    let raw = std::fs::read_to_string(dir().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("{file}: {e}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    prefix: String,
    discovery_prefix: String,
    hub: HubFixture,
    mode: ModeKind,
    camera: Camera,
    light: LightState,
    siren: bool,
    snapshot_base64: String,
    /// Rules with an `mqtt` step (ADR 0042).
    #[serde(default)]
    automations: Vec<AutomationFixture>,
}

#[derive(Deserialize)]
struct AutomationFixture {
    id: String,
    name: String,
}

fn automations() -> Vec<camstead_mqtt::AutomationInfo> {
    let i: Input = serde_json::from_value(read("input.json")).unwrap();
    i.automations
        .into_iter()
        .map(|a| camstead_mqtt::AutomationInfo { id: a.id, name: a.name })
        .collect()
}

#[derive(Deserialize)]
struct HubFixture {
    id: String,
    name: String,
    version: String,
}

fn input() -> (Topics, HubInfo, ModeKind, CameraState) {
    let i: Input = serde_json::from_value(read("input.json")).unwrap();
    let topics = Topics::new(&i.prefix, &i.discovery_prefix, &i.hub.id);
    let hub = HubInfo {
        id: i.hub.id,
        name: i.hub.name,
        version: i.hub.version,
    };
    let mut cam = CameraState::new(i.camera);
    cam.light = Some(i.light);
    cam.siren = i.siren;
    cam.snapshot = Some(Bytes::from(B64.decode(i.snapshot_base64).unwrap()));
    (topics, hub, i.mode, cam)
}

/// A message as the fixtures write it: JSON payloads as JSON, text as a
/// string, anything else (the JPEG) in base64.
fn shown(m: &Retained) -> Value {
    let payload = match (serde_json::from_slice::<Value>(&m.payload), std::str::from_utf8(&m.payload)) {
        (Ok(v @ Value::Object(_)), _) => json!({ "payload": v }),
        (_, Ok(text)) => json!({ "payload": text }),
        _ => json!({ "payloadBase64": B64.encode(&m.payload) }),
    };
    let mut v = json!({ "topic": m.topic, "retain": true });
    v.as_object_mut().unwrap().extend(payload.as_object().unwrap().clone());
    v
}

fn check_or_bless(file: &str, built: Value) {
    if std::env::var_os("CAMSTEAD_BLESS").is_some() {
        let text = serde_json::to_string_pretty(&built).unwrap() + "\n";
        std::fs::write(dir().join(file), text).unwrap();
        return;
    }
    let fixture = read(file);
    let (built, fixture) = (built.as_array().unwrap(), fixture.as_array().unwrap());
    for (i, (b, f)) in built.iter().zip(fixture).enumerate() {
        assert_eq!(b, f, "{file}[{i}] differs");
    }
    assert_eq!(built.len(), fixture.len(), "{file}: a message more or less");
}

#[test]
fn publishes_the_contract() {
    let (topics, hub, mode, cam) = input();
    let mut messages = ha::hub_messages(&topics, &hub, mode);
    messages.extend(ha::camera_messages(&topics, &hub, &cam));
    // Rules with an `mqtt` step as device triggers (ADR 0042).
    let rules = automations();
    assert!(!rules.is_empty());
    messages.extend(rules.iter().map(|a| ha::automation_trigger(&topics, &hub, a)));
    messages.push(ha::online(&topics));
    check_or_bless("published.json", Value::Array(messages.iter().map(shown).collect()));

    // The last will is the same topic, retained.
    assert_eq!(ha::offline(&topics).topic, "camstead/status");
    assert_eq!(&ha::offline(&topics).payload[..], b"offline");
}

#[test]
fn removing_a_camera_clears_every_topic_it_had() {
    let (topics, hub, _, cam) = input();
    let cleared: Vec<String> = ha::camera_messages(&topics, &hub, &cam).into_iter().map(|m| m.topic).collect();
    check_or_bless("removed.json", json!(cleared));
    // A camera removed while the bridge was away is found by its configs:
    // the sweep clears at least as much.
    let swept = ha::camera_topics(&topics, &cam.camera.id);
    for t in &cleared {
        assert!(swept.contains(t), "{t} isn't swept");
    }
}

#[test]
fn reads_the_commands() {
    let (topics, ..) = input();
    for (i, c) in read("commands.json").as_array().unwrap().iter().enumerate() {
        let topic = c["topic"].as_str().unwrap();
        let inbound = topics
            .parse(topic)
            .unwrap_or_else(|| panic!("commands.json[{i}]: {topic} isn't ours"));
        let read = ha::command(inbound, c["payload"].as_str().unwrap().as_bytes());
        if c["ignored"] == json!(true) {
            assert!(read.is_err(), "commands.json[{i}] should be ignored: {read:?}");
        } else {
            let cmd = read.unwrap_or_else(|e| panic!("commands.json[{i}]: {e}"));
            assert_eq!(serde_json::to_value(&cmd).unwrap(), c["command"], "commands.json[{i}]");
        }
    }
}
