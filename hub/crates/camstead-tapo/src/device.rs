//! One Tapo device (a camera on its own, or an H200/H500 hub and the
//! cameras behind it): its local API session, shared by its cameras, and
//! what it says about itself.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use camstead_core::api::{Capabilities, DeviceChannel, DeviceChannels, DeviceKind};
use serde_json::{Value, json};
use tracing::debug;

use crate::api::{Api, Known};
use crate::client::{Error, Guard, Ports, Timing, login_key};

/// What `getDeviceInfo`'s `basic_info` says (pytapo; the fields Tapo
/// Control reads).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BasicInfo {
    /// `SMART.IPCAMERA`, `SMART.TAPODOORBELL`, `SMART.TAPOHUB`…
    pub device_type: String,
    pub model: Option<String>,
    pub name: Option<String>,
    pub firmware: Option<String>,
    pub hardware: Option<String>,
    /// The device's own id (a hub's cameras are addressed by it).
    pub id: Option<String>,
    pub mac: Option<String>,
    /// Runs on a battery or the sun (`power`/`power_mode`: Tapo Control).
    pub battery: bool,
}

fn text(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .filter_map(|k| v[*k].as_str())
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(str::to_string)
}

impl BasicInfo {
    pub fn parse(v: &Value) -> Self {
        let b = if v["device_info"]["basic_info"].is_object() {
            &v["device_info"]["basic_info"]
        } else {
            v
        };
        Self {
            device_type: text(b, &["device_type", "type"]).unwrap_or_default(),
            model: text(b, &["device_model", "model"]),
            name: text(b, &["device_alias", "device_name", "alias"]),
            firmware: text(b, &["sw_version"]).map(|f| f.split_whitespace().next().unwrap_or(&f).to_string()),
            hardware: text(b, &["hw_version"]),
            id: text(b, &["dev_id", "device_id"]),
            mac: text(b, &["mac"]),
            battery: ["power", "power_mode"].iter().any(|k| {
                b[*k]
                    .as_str()
                    .is_some_and(|p| p.eq_ignore_ascii_case("BATTERY") || p.eq_ignore_ascii_case("SOLAR"))
            }),
        }
    }

    /// A hub with cameras behind it (H200, H500).
    pub fn is_hub(&self) -> bool {
        self.device_type.to_ascii_uppercase().contains("HUB")
    }

    pub fn is_doorbell(&self) -> bool {
        self.device_type.to_ascii_uppercase().contains("DOORBELL")
            || self.model.as_deref().is_some_and(|m| m.to_ascii_uppercase().starts_with('D'))
    }
}

/// A camera behind a hub, as its list says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    pub id: String,
    pub name: Option<String>,
    pub model: Option<String>,
    pub online: bool,
    pub doorbell: bool,
}

impl Child {
    fn parse(v: &Value) -> Option<Self> {
        let id = text(v, &["device_id", "dev_id"])?;
        let kind = text(v, &["device_type", "type"]).unwrap_or_default().to_ascii_uppercase();
        let model = text(v, &["device_model", "model"]);
        Some(Self {
            id,
            name: text(v, &["device_alias", "alias", "device_name", "nickname"]),
            online: match &v["status"] {
                Value::String(s) => !s.eq_ignore_ascii_case("offline"),
                Value::Number(n) => n.as_i64() != Some(0),
                _ => v["online"].as_bool().unwrap_or(true),
            },
            doorbell: kind.contains("DOORBELL") || model.as_deref().is_some_and(|m| m.to_ascii_uppercase().starts_with('D')),
            model,
        })
    }
}

/// A hub's cameras, sorted by id (their channel numbers in the hub here).
pub fn children_of(v: &Value) -> Vec<Child> {
    let mut list: Vec<Child> = v["child_device_list"]
        .as_array()
        .map(|a| a.iter().filter_map(Child::parse).collect())
        .unwrap_or_default();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

/// One Tapo device at an address with one password: the session its
/// cameras share.
pub struct Device {
    pub host: String,
    pub ports: Ports,
    pub api: Api,
    /// The hub's id for itself in a hub's streams (pytapo's `playerId`).
    pub player: String,
    pub guard: Arc<Guard>,
    pub timing: Timing,
    holders: AtomicUsize,
}

impl std::fmt::Debug for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Device").field("host", &self.host).finish_non_exhaustive()
    }
}

impl Device {
    pub fn new(
        host: &str,
        ports: Ports,
        password: &str,
        pin: Option<String>,
        known: Known,
        guard: Arc<Guard>,
        timing: Timing,
    ) -> Result<Self, Error> {
        Ok(Self {
            host: host.to_string(),
            ports,
            api: Api::new(host, ports.api, password, pin, known, Arc::clone(&guard), timing)?,
            player: uuid::Uuid::new_v4().to_string(),
            guard,
            timing,
            holders: AtomicUsize::new(0),
        })
    }

    pub fn password(&self) -> &str {
        self.api.password()
    }

    /// Who it is (or, `child`, who the camera behind it is).
    pub async fn info(&self, child: Option<&str>) -> Result<BasicInfo, Error> {
        let v = self
            .api
            .call(child, "getDeviceInfo", json!({ "device_info": { "name": ["basic_info"] } }))
            .await?;
        Ok(BasicInfo::parse(&v))
    }

    /// A hub's cameras.
    pub async fn children(&self) -> Result<Vec<Child>, Error> {
        let v = self
            .api
            .call(None, "getChildDeviceList", json!({ "childControl": { "start_index": 0 } }))
            .await?;
        Ok(children_of(&v))
    }

    /// The listing a hub answers `choose_channel` with.
    pub fn listing(&self, hub: &BasicInfo, children: &[Child]) -> DeviceChannels {
        DeviceChannels {
            kind: DeviceKind::Hub,
            name: hub.name.clone().unwrap_or_else(|| "Tapo hub".into()),
            model: hub.model.clone(),
            channels: children
                .iter()
                .enumerate()
                .map(|(i, c)| DeviceChannel {
                    channel: u8::try_from(i).unwrap_or(u8::MAX),
                    name: c.name.clone().unwrap_or_else(|| format!("Camera {}", i + 1)),
                    online: c.online,
                    model: c.model.clone(),
                    added: false,
                    capabilities: Capabilities {
                        battery: true,
                        snapshot: true,
                        audio: true,
                        talk: true,
                        ..Default::default()
                    },
                })
                .collect(),
        }
    }

    /// The id the stream's picture request takes (`getUserID`, pytapo).
    pub async fn user_id(&self, child: Option<&str>) -> Result<String, Error> {
        let v = self
            .api
            .call(child, "getUserID", json!({ "system": { "get_user_id": "null" } }))
            .await?;
        match &v["user_id"] {
            Value::String(s) => Ok(s.clone()),
            Value::Number(n) => Ok(n.to_string()),
            _ => Err(Error::Bad("no user id".into())),
        }
    }

    pub fn hold(&self) {
        self.holders.fetch_add(1, Ordering::SeqCst);
    }

    /// A camera let go; the last one logs out.
    pub async fn release(&self) {
        if self.holders.fetch_sub(1, Ordering::SeqCst) <= 1 {
            self.api.logout().await;
        }
    }
}

/// The factory's devices, by address, port and password (a hub's cameras
/// share one).
#[derive(Default)]
pub struct Devices {
    map: Mutex<HashMap<String, Weak<Device>>>,
}

impl Devices {
    pub fn key(host: &str, port: u16, password: &str) -> String {
        format!("{}:{port}", login_key(host, password))
    }

    pub fn get_or_insert(&self, key: String, make: impl FnOnce() -> Result<Device, Error>) -> Result<Arc<Device>, Error> {
        let mut map = self.map.lock().expect("poisoned");
        map.retain(|_, d| d.strong_count() > 0);
        if let Some(d) = map.get(&key).and_then(Weak::upgrade) {
            return Ok(d);
        }
        let d = Arc::new(make()?);
        debug!(camera = %d.host, "Tapo device");
        map.insert(key, Arc::downgrade(&d));
        Ok(d)
    }

    /// Devices some camera still holds (tests).
    pub fn live(&self) -> usize {
        self.map.lock().expect("poisoned").values().filter(|d| d.strong_count() > 0).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_info_as_pytapo_reads_it() {
        let v = json!({ "device_info": { "basic_info": {
            "device_type": "SMART.IPCAMERA", "device_model": "C210", "device_alias": "Hall",
            "sw_version": "1.4.3 Build 240820 Rel.36013n", "dev_id": "FAKE-DEVICE-0001", "power": "BATTERY",
        } } });
        let b = BasicInfo::parse(&v);
        assert_eq!(
            (b.model.as_deref(), b.name.as_deref(), b.firmware.as_deref()),
            (Some("C210"), Some("Hall"), Some("1.4.3"))
        );
        assert!(b.battery && !b.is_hub() && !b.is_doorbell());
        assert!(BasicInfo::parse(&json!({ "device_type": "SMART.TAPOHUB" })).is_hub());
        assert!(BasicInfo::parse(&json!({ "device_type": "SMART.TAPODOORBELL" })).is_doorbell());
    }

    #[test]
    fn a_hubs_cameras_are_sorted_by_id() {
        let v = json!({ "child_device_list": [
            { "device_id": "FAKE-CHILD-B", "alias": "Garden", "device_model": "C420", "status": "offline" },
            { "device_id": "FAKE-CHILD-A", "device_type": "SMART.TAPODOORBELL", "model": "D230" },
            { "alias": "no id" },
        ] });
        let list = children_of(&v);
        assert_eq!(
            list.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["FAKE-CHILD-A", "FAKE-CHILD-B"]
        );
        assert!(list[0].doorbell && list[0].online);
        assert!(!list[1].online && !list[1].doorbell);
    }
}
