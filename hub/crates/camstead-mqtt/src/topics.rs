//! Topic names (`contracts/mqtt.md`). Ids in topics are the hub's UUIDs;
//! names only ever go in payloads.

/// The topics of one hub.
#[derive(Debug, Clone)]
pub struct Topics {
    prefix: String,
    discovery: String,
    /// Home Assistant's `node_id`: every discovery topic of this hub sits
    /// under it, so one subscription finds them all (stale ones included).
    node: String,
}

/// A message the bridge subscribes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inbound<'a> {
    /// Home Assistant's birth and last will (`<discovery>/status`).
    HaStatus,
    ModeSet,
    /// `<prefix>/camera/<camera>/<leaf>/set`.
    CameraSet {
        camera: &'a str,
        leaf: &'a str,
    },
    /// One of this hub's discovery configs, as the broker kept it.
    Config {
        component: &'a str,
        object: &'a str,
    },
}

impl Topics {
    pub fn new(prefix: &str, discovery: &str, hub_id: &str) -> Self {
        Self {
            prefix: prefix.to_string(),
            discovery: discovery.to_string(),
            node: node_id(hub_id),
        }
    }

    /// The hub's availability: `online`, or `offline` (its last will).
    pub fn status(&self) -> String {
        format!("{}/status", self.prefix)
    }

    pub fn mode(&self) -> String {
        format!("{}/mode", self.prefix)
    }

    pub fn mode_set(&self) -> String {
        format!("{}/mode/set", self.prefix)
    }

    /// An automation's runs (`mqtt` steps, ADR 0038): not retained.
    pub fn automation(&self, id: &str) -> String {
        format!("{}/automation/{id}", self.prefix)
    }

    /// A camera's state topic: `availability`, a detection kind, `privacy`,
    /// `light`, `siren`, `snapshot`.
    pub fn camera(&self, camera: &str, leaf: &str) -> String {
        format!("{}/camera/{camera}/{leaf}", self.prefix)
    }

    pub fn camera_set(&self, camera: &str, leaf: &str) -> String {
        format!("{}/camera/{camera}/{leaf}/set", self.prefix)
    }

    /// Every camera command (a subscription filter).
    pub fn camera_commands(&self) -> String {
        format!("{}/camera/+/+/set", self.prefix)
    }

    pub fn ha_status(&self) -> String {
        format!("{}/status", self.discovery)
    }

    pub fn config(&self, component: &str, object: &str) -> String {
        format!("{}/{component}/{}/{object}/config", self.discovery, self.node)
    }

    /// Every discovery config of this hub (a subscription filter).
    pub fn configs(&self) -> String {
        format!("{}/+/{}/+/config", self.discovery, self.node)
    }

    pub fn parse<'a>(&self, topic: &'a str) -> Option<Inbound<'a>> {
        if topic == self.ha_status() {
            return Some(Inbound::HaStatus);
        }
        if topic == self.mode_set() {
            return Some(Inbound::ModeSet);
        }
        if let Some(rest) = topic.strip_prefix(&self.prefix).and_then(|r| r.strip_prefix("/camera/")) {
            let parts: Vec<&'a str> = rest.split('/').collect();
            if let [camera, leaf, "set"] = parts[..]
                && !camera.is_empty()
                && !leaf.is_empty()
            {
                return Some(Inbound::CameraSet { camera, leaf });
            }
            return None;
        }
        let rest = topic.strip_prefix(&self.discovery)?.strip_prefix('/')?;
        let parts: Vec<&'a str> = rest.split('/').collect();
        match parts[..] {
            [component, node, object, "config"] if node == self.node => Some(Inbound::Config { component, object }),
            _ => None,
        }
    }
}

/// `camstead_<hub id>`: the hub's Home Assistant device and discovery node.
pub fn node_id(hub_id: &str) -> String {
    format!("camstead_{hub_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUB: &str = "0192a8f0-0000-7000-8000-000000000001";
    const CAM: &str = "0192a8f0-0000-7000-8000-0000000000c1";

    #[test]
    fn builds_and_parses_topics() {
        let t = Topics::new("camstead", "homeassistant", HUB);
        assert_eq!(t.status(), "camstead/status");
        assert_eq!(t.camera(CAM, "person"), format!("camstead/camera/{CAM}/person"));
        assert_eq!(
            t.config("binary_sensor", &format!("{CAM}_person")),
            format!("homeassistant/binary_sensor/camstead_{HUB}/{CAM}_person/config")
        );
        assert_eq!(t.configs(), format!("homeassistant/+/camstead_{HUB}/+/config"));

        assert_eq!(t.parse("homeassistant/status"), Some(Inbound::HaStatus));
        assert_eq!(t.parse("camstead/mode/set"), Some(Inbound::ModeSet));
        assert_eq!(
            t.parse(&t.camera_set(CAM, "privacy")),
            Some(Inbound::CameraSet {
                camera: CAM,
                leaf: "privacy"
            })
        );
        assert_eq!(
            t.parse(&t.config("switch", &format!("{CAM}_siren"))),
            Some(Inbound::Config {
                component: "switch",
                object: &format!("{CAM}_siren")
            })
        );
        for other in [
            "camstead/mode",
            "camstead/camera/x/privacy",
            "camstead/camera//privacy/set",
            "camstead/camera/x/y/z/set",
            "camsteadx/mode/set",
            "homeassistant/switch/camstead_other/x/config",
            "homeassistant/switch/x/config",
            "zigbee2mqtt/bridge/state",
        ] {
            assert_eq!(t.parse(other), None, "{other}");
        }
    }

    #[test]
    fn nested_prefixes_work() {
        let t = Topics::new("home/cams", "ha", HUB);
        assert_eq!(t.mode_set(), "home/cams/mode/set");
        assert_eq!(t.parse("home/cams/mode/set"), Some(Inbound::ModeSet));
        assert_eq!(
            t.parse(&format!("home/cams/camera/{CAM}/light/set")),
            Some(Inbound::CameraSet {
                camera: CAM,
                leaf: "light"
            })
        );
        assert_eq!(t.parse("ha/status"), Some(Inbound::HaStatus));
    }
}
