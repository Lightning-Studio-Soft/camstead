//! The linked accounts' devices and the stream allocation, from Tuya's
//! OpenAPI (ADR 0067; paths and shapes from Tuya's API reference, with
//! tinytuya's `Cloud`, MIT, for the device list's paging):
//!
//! - `GET /v1.0/iot-01/associated-users/devices`: every device of the app
//!   accounts linked to the project, a page at a time (`last_row_key`,
//!   `has_more`). Cameras are the categories `sp` (smart camera) and
//!   `dghsxj` (low-power camera, as Home Assistant's Tuya integration has
//!   it); the rest (plugs, lights…) are left out. A device's `local_key`
//!   is never read.
//! - `POST /v1.0/devices/{id}/stream/actions/allocate` with
//!   `{"type":"rtsp"}`: an `rtsps://` link on Tuya's media servers for one
//!   view, to be played within about 30 s. Each allocation is a view Tuya
//!   bills to the project (IoT Video Live Stream), and wakes a battery
//!   camera: the hub asks only when someone watches.

use std::collections::HashSet;
use std::time::Duration;

use camstead_core::api::{Capabilities, Detection};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Account, ApiError};

/// Tuya's smart cameras and their low-power ones.
pub const CAMERA_CATEGORIES: &[&str] = &["sp", "dghsxj"];
/// How long a device list serves the project's cameras: Tuya counts every
/// call against the project's quota.
pub const DEVICES_FRESH: Duration = Duration::from_secs(20);
/// A page of the device list.
const PAGE: usize = 50;
/// Pages read at most (a thousand devices).
const MAX_PAGES: usize = 20;

/// One data point of a device's status.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Status {
    pub code: String,
    #[serde(default)]
    pub value: Value,
}

/// One device of a linked account, as Tuya lists it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Device {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub product_name: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub status: Vec<Status>,
}

impl Device {
    pub fn is_camera(&self) -> bool {
        CAMERA_CATEGORIES.contains(&self.category.as_str())
    }

    fn codes(&self) -> HashSet<&str> {
        self.status.iter().map(|s| s.code.as_str()).collect()
    }

    /// A doorbell: its press reports a picture (`doorbell_pic`, DP 154) or
    /// a message (`doorbell_active`), or it pairs a chime.
    pub fn doorbell(&self) -> bool {
        let c = self.codes();
        ["doorbell_pic", "doorbell_active", "doorbell_ring_exist"]
            .iter()
            .any(|k| c.contains(k))
            || self.product().to_lowercase().contains("doorbell")
    }

    /// A battery camera: the low-power category, or a battery's data
    /// points (`wireless_electricity`, `wireless_awake`).
    pub fn battery(&self) -> bool {
        let c = self.codes();
        self.category == "dghsxj"
            || ["wireless_electricity", "wireless_powermode", "wireless_awake"]
                .iter()
                .any(|k| c.contains(k))
    }

    fn product(&self) -> String {
        self.product_name.clone().unwrap_or_default()
    }

    pub fn display_name(&self) -> String {
        let n = self.name.trim();
        if n.is_empty() { self.model() } else { n.to_string() }
    }

    /// Its product's name, or Tuya's own words for what it is.
    pub fn model(&self) -> String {
        let p = self.product();
        let p = p.trim();
        if !p.is_empty() {
            return p.to_string();
        }
        match self.model.as_deref().map(str::trim) {
            Some(m) if !m.is_empty() => m.to_string(),
            _ if self.doorbell() => "Video Doorbell".into(),
            _ => "Smart Camera".into(),
        }
    }

    /// What the hub reaches through Tuya's cloud: video with its sound
    /// once the owner says, motion and people from Tuya's alarms, a
    /// doorbell's presses. No picture without waking it, no talk.
    pub fn capabilities(&self) -> Capabilities {
        let mut detections = vec![Detection::Motion, Detection::Person];
        if self.doorbell() {
            detections.push(Detection::Visitor);
        }
        Capabilities {
            audio: true,
            snapshot: false,
            detections,
            battery: self.battery(),
            cloud_video: Some(crate::BRAND.to_string()),
            ..Capabilities::default()
        }
    }
}

/// The cameras among `all`, in their ids' order: the same channel for a
/// camera each time (Tuya promises no order).
pub fn cameras(all: &[Device]) -> Vec<Device> {
    let mut cams: Vec<Device> = all.iter().filter(|d| d.is_camera()).cloned().collect();
    cams.sort_by(|a, b| a.id.cmp(&b.id));
    cams
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    devices: Vec<Device>,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    last_row_key: Option<String>,
}

/// Every device of the linked accounts, read again.
pub async fn list(account: &Account) -> Result<Vec<Device>, ApiError> {
    let mut out = Vec::new();
    let mut last: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = vec![("size".to_string(), PAGE.to_string())];
        if let Some(k) = &last {
            query.push(("last_row_key".to_string(), k.clone()));
        }
        let v = account
            .call(reqwest::Method::GET, "/v1.0/iot-01/associated-users/devices", &query, None)
            .await?;
        let page: Page = serde_json::from_value(v).map_err(|_| ApiError::Other("Tuya's device list didn't read".into()))?;
        out.extend(page.devices);
        match page.last_row_key.filter(|k| !k.is_empty()) {
            Some(k) if page.has_more && last.as_deref() != Some(k.as_str()) => last = Some(k),
            _ => break,
        }
    }
    Ok(out)
}

/// The linked accounts' devices, shared by the project's cameras for
/// [`DEVICES_FRESH`].
pub async fn devices(account: &Account) -> Result<Vec<Device>, ApiError> {
    if let Some(d) = account.cached_devices(account.devices_fresh()) {
        return Ok(d);
    }
    let _one = account.listing().lock().await;
    if let Some(d) = account.cached_devices(account.devices_fresh()) {
        return Ok(d);
    }
    let all = list(account).await?;
    account.cache_devices(all.clone());
    Ok(all)
}

/// The device read again now (not from the shared list).
pub async fn device_now(account: &Account, id: &str) -> Result<Device, ApiError> {
    let _one = account.listing().lock().await;
    let all = list(account).await?;
    account.cache_devices(all.clone());
    all.into_iter().find(|d| d.id == id).ok_or(ApiError::NotFound)
}

/// An `rtsps://` link for one view of the camera `id`.
pub async fn allocate_rtsp(account: &Account, id: &str) -> Result<String, ApiError> {
    let path = format!("/v1.0/devices/{id}/stream/actions/allocate");
    let v = account
        .call(reqwest::Method::POST, &path, &[], Some(&json!({ "type": "rtsp" })))
        .await?;
    v["url"]
        .as_str()
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .ok_or_else(|| ApiError::Other("Tuya gave no stream link".into()))
}

/// A device id's first characters, for the log.
pub fn short(id: &str) -> &str {
    &id[..id.len().min(6)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(v: Value) -> Device {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn cameras_doorbells_and_batteries() {
        let all = vec![
            device(
                json!({"id": "vdevo2", "name": "Front Door", "category": "dghsxj", "online": true, "product_name": "Video Doorbell Pro",
                "status": [{"code": "doorbell_pic", "value": ""}, {"code": "wireless_electricity", "value": 80}], "local_key": "never-read"}),
            ),
            device(
                json!({"id": "vdevo1", "name": "Garage", "category": "sp", "online": true, "status": [{"code": "motion_switch", "value": true}]}),
            ),
            device(json!({"id": "plug1", "name": "Lamp", "category": "cz", "online": true})),
        ];
        let cams = cameras(&all);
        assert_eq!(cams.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["vdevo1", "vdevo2"]);
        let (garage, door) = (&cams[0], &cams[1]);
        assert!(!garage.doorbell() && !garage.battery());
        assert_eq!(garage.model(), "Smart Camera");
        assert!(door.doorbell() && door.battery());
        let caps = door.capabilities();
        assert_eq!(caps.detections, vec![Detection::Motion, Detection::Person, Detection::Visitor]);
        assert!(caps.battery && caps.audio && !caps.snapshot && !caps.talk);
        assert_eq!(caps.cloud_video.as_deref(), Some("tuya"));
        assert_eq!(door.model(), "Video Doorbell Pro");
        assert!(!format!("{door:?}").contains("never-read"), "the local key isn't kept");
    }
}
