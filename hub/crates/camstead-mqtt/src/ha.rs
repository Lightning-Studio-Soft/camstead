//! Home Assistant MQTT discovery (`contracts/mqtt.md`): the retained
//! messages the bridge keeps on the broker for the hub and each camera
//! (discovery configs and states), and the commands it reads back.
//!
//! Everything here is a pure function of what the bridge knows, so the
//! bridge can compare what should be on the broker with what it put there.

use bytes::Bytes;
use camstead_core::api::{Camera, CameraStatus, Detection, LightState, ModeKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::HubInfo;
use crate::topics::{Inbound, Topics, node_id};

pub const ON: &str = "ON";
pub const OFF: &str = "OFF";
pub const ONLINE: &str = "online";
pub const OFFLINE: &str = "offline";
pub const SUPPORT_URL: &str = "https://mycamstead.com";

/// State topic leaves of a camera besides its detection kinds.
pub const AVAILABILITY: &str = "availability";
pub const PRIVACY: &str = "privacy";
pub const LIGHT: &str = "light";
pub const SIREN: &str = "siren";
pub const SNAPSHOT: &str = "snapshot";

/// A retained message (an empty payload clears the topic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retained {
    pub topic: String,
    pub payload: Bytes,
}

impl Retained {
    fn text(topic: String, payload: &str) -> Self {
        Self {
            topic,
            payload: Bytes::copy_from_slice(payload.as_bytes()),
        }
    }

    fn json(topic: String, payload: &Value) -> Self {
        Self {
            topic,
            payload: Bytes::from(serde_json::to_vec(payload).expect("a JSON value serializes")),
        }
    }
}

/// One camera as the bridge knows it: the hub's view and what it learnt
/// besides.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraState {
    pub camera: Camera,
    /// Privacy mode as last known: the hub can't tell while the camera is
    /// unreachable, so the last answer stays.
    pub privacy: Option<bool>,
    /// The floodlight as last read back.
    pub light: Option<LightState>,
    /// Sounding after a command from MQTT (for its seconds).
    pub siren: bool,
    /// The last event's picture.
    pub snapshot: Option<Bytes>,
}

impl CameraState {
    pub fn new(camera: Camera) -> Self {
        let mut state = Self {
            privacy: None,
            light: None,
            siren: false,
            snapshot: None,
            camera: camera.clone(),
        };
        state.update(camera);
        state
    }

    /// Follow the hub's view of the camera.
    pub fn update(&mut self, camera: Camera) {
        match camera.status {
            CameraStatus::Privacy => self.privacy = Some(true),
            CameraStatus::Online => self.privacy = Some(false),
            _ => {}
        }
        self.camera = camera;
    }
}

/// Home Assistant shows a camera's entities while the camera answers.
pub fn available(status: CameraStatus) -> bool {
    matches!(status, CameraStatus::Online | CameraStatus::Privacy)
}

fn on_off(on: bool) -> &'static str {
    if on { ON } else { OFF }
}

/// The hub's device: Home Assistant's parent of every camera.
fn hub_device(hub: &HubInfo) -> Value {
    let name = if hub.name.to_lowercase().starts_with("camstead") {
        hub.name.clone()
    } else {
        format!("Camstead {}", hub.name)
    };
    json!({
        "identifiers": [node_id(&hub.id)],
        "name": name,
        "manufacturer": "Camstead",
        "model": "Camstead hub",
        "sw_version": hub.version,
    })
}

fn origin(hub: &HubInfo) -> Value {
    json!({ "name": "Camstead", "sw_version": hub.version, "support_url": SUPPORT_URL })
}

/// The maker shown in Home Assistant. `rtsp` and `onvif` name a protocol,
/// not a maker, so they show none.
fn manufacturer(brand: &str) -> Option<String> {
    match brand {
        "" | "rtsp" | "onvif" => None,
        "reolink" => Some("Reolink".into()),
        other => {
            let mut chars = other.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect())
        }
    }
}

fn camera_device(hub: &HubInfo, cam: &Camera) -> Value {
    let mut device = json!({
        "identifiers": [format!("camstead_{}", cam.id)],
        "name": cam.name,
        "via_device": node_id(&hub.id),
    });
    if let Some(m) = manufacturer(&cam.brand) {
        device["manufacturer"] = json!(m);
    }
    if let Some(m) = &cam.model {
        device["model"] = json!(m);
    }
    if let Some(f) = &cam.firmware {
        device["sw_version"] = json!(f);
    }
    device
}

/// The hub's discovery config and mode (not its `online`: see [`online`]).
pub fn hub_messages(t: &Topics, hub: &HubInfo, mode: ModeKind) -> Vec<Retained> {
    let select = json!({
        "name": "Mode",
        "unique_id": format!("{}_mode", node_id(&hub.id)),
        "command_topic": t.mode_set(),
        "state_topic": t.mode(),
        "options": [ModeKind::Home.as_str(), ModeKind::Away.as_str()],
        "icon": "mdi:shield-home",
        "availability": [{ "topic": t.status() }],
        "device": hub_device(hub),
        "origin": origin(hub),
    });
    vec![
        Retained::json(t.config("select", "mode"), &select),
        Retained::text(t.mode(), mode.as_str()),
    ]
}

// ---- automations v2 (2026-10-17, ADR 0042)

/// A device trigger's discovery object id: `automation_<id>`.
pub const AUTOMATION_OBJECT: &str = "automation_";

/// A rule with an `mqtt` step as a Home Assistant device trigger on the
/// hub's device: "When <name> ran", firing on each run's message. Device
/// triggers take no `unique_id`, availability or origin.
pub fn automation_trigger(t: &Topics, hub: &HubInfo, a: &crate::AutomationInfo) -> Retained {
    let cfg = json!({
        "automation_type": "trigger",
        "topic": t.automation(&a.id),
        "type": "ran",
        "subtype": a.name,
        "device": hub_device(hub),
    });
    Retained::json(t.config("device_automation", &format!("{AUTOMATION_OBJECT}{}", a.id)), &cfg)
}

/// The hub is up: published last, after everything else.
pub fn online(t: &Topics) -> Retained {
    Retained::text(t.status(), ONLINE)
}

/// The hub's last will, and what it publishes when it stops.
pub fn offline(t: &Topics) -> Retained {
    Retained::text(t.status(), OFFLINE)
}

/// Name, device class and icon of a detection kind's binary sensor.
fn detection(kind: Detection) -> (&'static str, &'static str, Option<&'static str>) {
    match kind {
        Detection::Motion => ("Motion", "motion", None),
        Detection::Person => ("Person", "motion", Some("mdi:account")),
        Detection::Vehicle => ("Vehicle", "motion", Some("mdi:car")),
        Detection::Pet => ("Pet", "motion", Some("mdi:dog-side")),
        Detection::Visitor => ("Visitor", "occupancy", Some("mdi:doorbell")),
        Detection::Cry => ("Crying", "sound", Some("mdi:emoticon-cry-outline")),
        Detection::Sound => ("Loud sound", "sound", Some("mdi:volume-high")),
    }
}

/// Every retained message of a camera: its discovery configs, then its states.
pub fn camera_messages(t: &Topics, hub: &HubInfo, cam: &CameraState) -> Vec<Retained> {
    let c = &cam.camera;
    let caps = &c.capabilities;
    let config = |component: &str, leaf: &str, name: &str, fields: Value| {
        let mut cfg = json!({
            "name": name,
            "unique_id": format!("camstead_{}_{leaf}", c.id),
            "availability": [{ "topic": t.status() }, { "topic": t.camera(&c.id, AVAILABILITY) }],
            "availability_mode": "all",
            "device": camera_device(hub, c),
            "origin": origin(hub),
        });
        if let (Some(cfg), Value::Object(fields)) = (cfg.as_object_mut(), fields) {
            cfg.extend(fields);
        }
        Retained::json(t.config(component, &format!("{}_{leaf}", c.id)), &cfg)
    };

    let mut out = Vec::new();
    for &kind in &caps.detections {
        let (name, class, icon) = detection(kind);
        let mut fields = json!({
            "state_topic": t.camera(&c.id, kind.as_str()),
            "payload_on": ON,
            "payload_off": OFF,
            "device_class": class,
        });
        if let Some(icon) = icon {
            fields["icon"] = json!(icon);
        }
        out.push(config("binary_sensor", kind.as_str(), name, fields));
    }
    if caps.snapshot {
        out.push(config(
            "image",
            SNAPSHOT,
            "Last event",
            json!({ "image_topic": t.camera(&c.id, SNAPSHOT), "content_type": "image/jpeg" }),
        ));
    }
    let switch = |leaf: &str, name: &str, icon: &str| {
        config(
            "switch",
            leaf,
            name,
            json!({
                "command_topic": t.camera_set(&c.id, leaf),
                "state_topic": t.camera(&c.id, leaf),
                "payload_on": ON,
                "payload_off": OFF,
                "icon": icon,
            }),
        )
    };
    if caps.privacy {
        out.push(switch(PRIVACY, "Privacy mode", "mdi:eye-off"));
    }
    if caps.light {
        // Dimming shows once a read-back says the camera reports brightness.
        let dims = cam.light.is_some_and(|l| l.brightness.is_some());
        let mut fields = json!({
            "schema": "json",
            "command_topic": t.camera_set(&c.id, LIGHT),
            "state_topic": t.camera(&c.id, LIGHT),
            "supported_color_modes": [if dims { "brightness" } else { "onoff" }],
            "icon": "mdi:light-flood-down",
        });
        if dims {
            fields["brightness"] = json!(true);
            fields["brightness_scale"] = json!(100);
        }
        out.push(config("light", LIGHT, "Floodlight", fields));
    }
    if caps.siren {
        out.push(switch(SIREN, "Siren", "mdi:alarm-light"));
    }

    for &kind in &caps.detections {
        let active = c.activity.get(&kind).copied().unwrap_or(false);
        out.push(Retained::text(t.camera(&c.id, kind.as_str()), on_off(active)));
    }
    if caps.privacy
        && let Some(on) = cam.privacy
    {
        out.push(Retained::text(t.camera(&c.id, PRIVACY), on_off(on)));
    }
    if caps.light
        && let Some(light) = cam.light
    {
        out.push(Retained::json(t.camera(&c.id, LIGHT), &light_state(light)));
    }
    if caps.siren {
        out.push(Retained::text(t.camera(&c.id, SIREN), on_off(cam.siren)));
    }
    if caps.snapshot
        && let Some(jpeg) = &cam.snapshot
    {
        out.push(Retained {
            topic: t.camera(&c.id, SNAPSHOT),
            payload: jpeg.clone(),
        });
    }
    out.push(Retained::text(
        t.camera(&c.id, AVAILABILITY),
        if available(c.status) { ONLINE } else { OFFLINE },
    ));
    out
}

/// A floodlight's state in Home Assistant's JSON light schema.
pub fn light_state(light: LightState) -> Value {
    let mut v = json!({ "state": on_off(light.on) });
    if let Some(b) = light.brightness {
        v["brightness"] = json!(b);
    }
    v
}

/// Every topic a camera may have, configs and states: what is cleared for a
/// camera the hub no longer has.
pub fn camera_topics(t: &Topics, camera: &str) -> Vec<String> {
    let mut out = Vec::new();
    for kind in Detection::ALL {
        out.push(t.config("binary_sensor", &format!("{camera}_{}", kind.as_str())));
    }
    out.push(t.config("image", &format!("{camera}_{SNAPSHOT}")));
    out.push(t.config("switch", &format!("{camera}_{PRIVACY}")));
    out.push(t.config("light", &format!("{camera}_{LIGHT}")));
    out.push(t.config("switch", &format!("{camera}_{SIREN}")));
    for kind in Detection::ALL {
        out.push(t.camera(camera, kind.as_str()));
    }
    for leaf in [PRIVACY, LIGHT, SIREN, SNAPSHOT, AVAILABILITY] {
        out.push(t.camera(camera, leaf));
    }
    out
}

/// A camera entity's discovery object id (`<camera>_<leaf>`) split in two.
pub fn split_object(object: &str) -> Option<(&str, &str)> {
    object.split_once('_').filter(|(c, l)| !c.is_empty() && !l.is_empty())
}

/// A command from the broker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Command {
    Mode {
        mode: ModeKind,
    },
    Privacy {
        camera: String,
        on: bool,
    },
    Light {
        camera: String,
        on: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        brightness: Option<u8>,
    },
    Siren {
        camera: String,
        on: bool,
    },
}

/// Read a command; `Err` says why it's ignored (for the log).
pub fn command(inbound: Inbound<'_>, payload: &[u8]) -> Result<Command, String> {
    let text = std::str::from_utf8(payload)
        .map_err(|_| "the payload isn't text".to_string())?
        .trim();
    match inbound {
        Inbound::ModeSet => match text.to_ascii_lowercase().as_str() {
            "home" => Ok(Command::Mode { mode: ModeKind::Home }),
            "away" => Ok(Command::Mode { mode: ModeKind::Away }),
            _ => Err("the mode is home or away".into()),
        },
        Inbound::CameraSet { camera, leaf } => {
            let camera = camera.to_string();
            match leaf {
                PRIVACY => Ok(Command::Privacy {
                    camera,
                    on: switch_payload(text)?,
                }),
                SIREN => Ok(Command::Siren {
                    camera,
                    on: switch_payload(text)?,
                }),
                LIGHT => {
                    let (on, brightness) = light_payload(text)?;
                    Ok(Command::Light { camera, on, brightness })
                }
                _ => Err(format!("no command {leaf}")),
            }
        }
        Inbound::HaStatus | Inbound::Config { .. } => Err("not a command".into()),
    }
}

fn switch_payload(text: &str) -> Result<bool, String> {
    match text.to_ascii_uppercase().as_str() {
        ON => Ok(true),
        OFF => Ok(false),
        _ => Err("a switch takes ON or OFF".into()),
    }
}

/// Home Assistant's JSON light command, `{"state":"ON","brightness":60}`
/// (0-100), or a plain `ON`/`OFF`.
fn light_payload(text: &str) -> Result<(bool, Option<u8>), String> {
    #[derive(Deserialize)]
    struct LightCommand {
        state: Option<String>,
        brightness: Option<f64>,
    }
    if !text.starts_with('{') {
        return switch_payload(text).map(|on| (on, None));
    }
    let cmd: LightCommand = serde_json::from_str(text).map_err(|_| "a light takes JSON like {\"state\":\"ON\"}".to_string())?;
    let brightness = cmd.brightness.filter(|b| b.is_finite()).map(|b| b.round().clamp(0.0, 100.0) as u8);
    let on = match cmd.state.as_deref() {
        Some(s) => switch_payload(s)?,
        None if brightness.is_some() => true,
        None => return Err("a light command needs a state".into()),
    };
    Ok((on, if on { brightness } else { None }))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use camstead_core::api::Capabilities;

    use super::*;

    const HUB: &str = "0192a8f0-0000-7000-8000-000000000001";
    const CAM: &str = "0192a8f0-0000-7000-8000-0000000000c1";

    fn hub() -> HubInfo {
        HubInfo {
            id: HUB.into(),
            name: "Home".into(),
            version: "0.1.0".into(),
        }
    }

    fn camera(status: CameraStatus, caps: Capabilities) -> Camera {
        Camera {
            id: CAM.into(),
            name: "Porch".into(),
            brand: "rtsp".into(),
            model: None,
            firmware: None,
            host: "192.168.1.20".into(),
            status,
            activity: caps.detections.iter().map(|d| (*d, false)).collect::<BTreeMap<_, _>>(),
            capabilities: caps,
            streams: Vec::new(),
            last_event_at: None,
            needs_password: false,
            certificate_changed: None,
            cloud_video: None,
            privacy_zones: Vec::new(),
        }
    }

    fn topics_of(messages: &[Retained]) -> Vec<String> {
        messages.iter().map(|m| m.topic.clone()).collect()
    }

    fn payload(messages: &[Retained], topic: &str) -> Value {
        let m = messages.iter().find(|m| m.topic == topic).unwrap_or_else(|| panic!("no {topic}"));
        serde_json::from_slice(&m.payload).unwrap_or_else(|_| json!(String::from_utf8_lossy(&m.payload)))
    }

    #[test]
    fn a_plain_rtsp_camera_has_only_its_availability() {
        let t = Topics::new("camstead", "homeassistant", HUB);
        let cam = CameraState::new(camera(CameraStatus::Connecting, Capabilities::default()));
        let messages = camera_messages(&t, &hub(), &cam);
        assert_eq!(topics_of(&messages), vec![format!("camstead/camera/{CAM}/availability")]);
        assert_eq!(payload(&messages, &messages[0].topic), json!("offline"));
    }

    #[test]
    fn a_light_that_dims_shows_brightness_after_its_first_read() {
        let t = Topics::new("camstead", "homeassistant", HUB);
        let caps = Capabilities {
            light: true,
            ..Capabilities::default()
        };
        let mut cam = CameraState::new(camera(CameraStatus::Online, caps));
        let config = t.config("light", &format!("{CAM}_light"));
        let state = t.camera(CAM, "light");

        let before = camera_messages(&t, &hub(), &cam);
        assert_eq!(payload(&before, &config)["supported_color_modes"], json!(["onoff"]));
        assert!(payload(&before, &config).get("brightness_scale").is_none());
        assert!(!topics_of(&before).contains(&state), "no state until it's read");

        cam.light = Some(LightState {
            on: true,
            brightness: Some(35),
        });
        let after = camera_messages(&t, &hub(), &cam);
        assert_eq!(payload(&after, &config)["supported_color_modes"], json!(["brightness"]));
        assert_eq!(payload(&after, &config)["brightness_scale"], json!(100));
        assert_eq!(payload(&after, &state), json!({ "state": "ON", "brightness": 35 }));
    }

    #[test]
    fn privacy_stays_known_while_the_camera_is_away() {
        let caps = Capabilities {
            privacy: true,
            ..Capabilities::default()
        };
        let mut cam = CameraState::new(camera(CameraStatus::Connecting, caps.clone()));
        assert_eq!(cam.privacy, None);
        cam.update(camera(CameraStatus::Privacy, caps.clone()));
        assert_eq!(cam.privacy, Some(true));
        cam.update(camera(CameraStatus::Offline, caps.clone()));
        assert_eq!(cam.privacy, Some(true), "unreachable: the last answer stays");
        cam.update(camera(CameraStatus::Online, caps));
        assert_eq!(cam.privacy, Some(false));

        let t = Topics::new("camstead", "homeassistant", HUB);
        let messages = camera_messages(&t, &hub(), &cam);
        assert_eq!(payload(&messages, &t.camera(CAM, "privacy")), json!("OFF"));
        assert_eq!(payload(&messages, &t.camera(CAM, "availability")), json!("online"));
    }

    #[test]
    fn every_published_topic_is_one_the_sweep_knows() {
        let t = Topics::new("camstead", "homeassistant", HUB);
        let caps = Capabilities {
            siren: true,
            light: true,
            snapshot: true,
            privacy: true,
            detections: Detection::ALL.to_vec(),
            ..Capabilities::default()
        };
        let mut cam = CameraState::new(camera(CameraStatus::Online, caps));
        cam.light = Some(LightState::default());
        cam.snapshot = Some(Bytes::from_static(b"\xff\xd8\xff\xd9"));
        let all = camera_topics(&t, CAM);
        for m in camera_messages(&t, &hub(), &cam) {
            assert!(all.contains(&m.topic), "{} isn't swept", m.topic);
        }
    }

    #[test]
    fn a_rule_with_an_mqtt_step_is_a_device_trigger_on_the_hub() {
        let t = Topics::new("camstead", "homeassistant", HUB);
        let a = crate::AutomationInfo {
            id: "0192a8f0-0000-7000-8000-0000000000a4".into(),
            name: "Someone walks up".into(),
        };
        let m = automation_trigger(&t, &hub(), &a);
        assert_eq!(
            m.topic,
            format!("homeassistant/device_automation/{}/automation_{}/config", node_id(HUB), a.id)
        );
        let cfg: Value = serde_json::from_slice(&m.payload).unwrap();
        assert_eq!(cfg["automation_type"], "trigger");
        assert_eq!(cfg["topic"], format!("camstead/automation/{}", a.id));
        assert_eq!(
            (cfg["type"].as_str(), cfg["subtype"].as_str()),
            (Some("ran"), Some("Someone walks up"))
        );
        assert_eq!(cfg["device"]["identifiers"], json!([node_id(HUB)]));
        assert!(cfg.get("unique_id").is_none() && cfg.get("availability").is_none());
        // It's a config the bridge subscribes to, so a stale one is swept,
        // and never read as a camera's.
        match t.parse(&m.topic) {
            Some(Inbound::Config { component, object }) => {
                assert_eq!(component, "device_automation");
                assert!(object.starts_with(AUTOMATION_OBJECT));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn makers_come_from_the_brand() {
        assert_eq!(manufacturer("reolink").as_deref(), Some("Reolink"));
        assert_eq!(manufacturer("amcrest").as_deref(), Some("Amcrest"));
        assert_eq!(manufacturer("rtsp"), None);
        assert_eq!(manufacturer("onvif"), None);
        assert_eq!(
            hub_device(&HubInfo {
                name: "Camstead Beach".into(),
                ..hub()
            })["name"],
            json!("Camstead Beach")
        );
        assert_eq!(hub_device(&hub())["name"], json!("Camstead Home"));
    }

    #[test]
    fn reads_commands() {
        let cam = |leaf| Inbound::CameraSet { camera: CAM, leaf };
        let light = |text: &str| command(cam("light"), text.as_bytes());
        assert_eq!(command(Inbound::ModeSet, b" Away\n"), Ok(Command::Mode { mode: ModeKind::Away }));
        assert!(command(Inbound::ModeSet, b"vacation").is_err());
        assert_eq!(
            command(cam("privacy"), b"on"),
            Ok(Command::Privacy {
                camera: CAM.into(),
                on: true
            })
        );
        assert!(command(cam("privacy"), b"1").is_err());
        assert!(command(cam("ptz"), b"ON").is_err());
        assert!(command(cam("siren"), &[0xff, 0xfe]).is_err());
        let lit = |on, brightness| {
            Ok(Command::Light {
                camera: CAM.into(),
                on,
                brightness,
            })
        };
        assert_eq!(light(r#"{"state":"ON","brightness":60}"#), lit(true, Some(60)));
        assert_eq!(light(r#"{"state":"ON","brightness":140.4,"transition":2}"#), lit(true, Some(100)));
        assert_eq!(light(r#"{"brightness":20}"#), lit(true, Some(20)));
        assert_eq!(light(r#"{"state":"OFF","brightness":20}"#), lit(false, None));
        assert_eq!(light("OFF"), lit(false, None));
        assert!(light("{}").is_err());
        assert!(light("{not json").is_err());
        assert!(command(Inbound::HaStatus, b"online").is_err());
    }
}
