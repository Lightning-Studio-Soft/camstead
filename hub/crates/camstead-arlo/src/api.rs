//! The account's devices, and what the hub asks Arlo's cloud about them.
//!
//! Paths, fields and the addressing from ha-eisenberg's `client.py` and
//! `models.py` and go-arlo's notes (MIT, see NOTICE): `v2/users/devices`
//! lists them; a command goes to the camera's base station (its `parentId`,
//! itself for a camera without one), with that device's `xCloudId`;
//! `startStream` answers with the RTSP link when it's asked as Arlo's
//! iPhone app; `activityState: idle` stops the stream.

use bytes::Bytes;
use camstead_core::api::{Capabilities, Detection};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::auth::{Account, ApiError, without_url};

/// An Arlo device as `v2/users/devices` lists it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    /// `basestation`, `camera`, `doorbell`, `arloq`, `lights`, `siren`, …
    #[serde(default)]
    pub device_type: String,
    #[serde(default)]
    pub model_id: String,
    /// Its base station; itself (or absent) for a camera on Wi-Fi alone.
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default, rename = "xCloudId")]
    pub x_cloud_id: String,
    #[serde(default)]
    pub unique_id: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub properties: Value,
    #[serde(default)]
    pub connectivity: Value,
    #[serde(default)]
    pub allowed_mqtt_topics: Vec<String>,
    /// The last picture Arlo has (after a recording or a stream): fetched
    /// without waking anything.
    #[serde(default)]
    pub presigned_last_image_url: Option<String>,
}

/// Device kinds that are cameras (ha-eisenberg: everything but the base
/// stations, lights, sensors, sirens and chimes).
const CAMERA_TYPES: &[&str] = &["camera", "doorbell", "arloq", "arloqs"];

/// Models that run on a battery (Arlo's line-up as the references list it);
/// a device whose properties say a battery level counts too.
const BATTERY_MODELS: &[&str] = &[
    "VMC4030", "VMC4040", "VMC4041", "VMC4050", "VMC4060", "VMC5040", "VMC2030", "VMC2032", "VMC2040", "VMC2050", "VMC2052", "VMC2060",
    "VMC3050", "VMC3052", "VMC3060", "AVD2001", "AVD4001",
];

impl Device {
    pub fn is_camera(&self) -> bool {
        CAMERA_TYPES.contains(&self.device_type.to_ascii_lowercase().as_str())
    }

    pub fn doorbell(&self) -> bool {
        self.device_type.eq_ignore_ascii_case("doorbell") || self.model_id.to_ascii_uppercase().starts_with("AVD")
    }

    /// Where its commands go: its base station, or itself.
    pub fn parent(&self) -> &str {
        self.parent_id.as_deref().filter(|p| !p.is_empty()).unwrap_or(&self.device_id)
    }

    /// On a base station (not a camera on Wi-Fi alone).
    pub fn on_base(&self) -> bool {
        self.parent() != self.device_id
    }

    pub fn battery(&self) -> bool {
        let model = self.model_id.to_ascii_uppercase();
        !self.properties["batteryLevel"].is_null() || BATTERY_MODELS.iter().any(|m| model.starts_with(m))
    }

    pub fn online(&self) -> bool {
        self.connectivity["connected"].as_bool() != Some(false)
            && self.properties["connectionState"].as_str() != Some("unavailable")
            && !matches!(self.state.as_str(), "removed" | "deactivated")
    }

    pub fn model(&self) -> String {
        model_of(&self.model_id).map(str::to_string).unwrap_or_else(|| {
            if !self.model_id.is_empty() {
                self.model_id.clone()
            } else if self.doorbell() {
                "Arlo Doorbell".into()
            } else {
                "Arlo Camera".into()
            }
        })
    }

    pub fn name(&self) -> String {
        let d = self.device_name.trim();
        if d.is_empty() { self.model() } else { d.to_string() }
    }

    pub fn firmware(&self) -> Option<String> {
        self.properties["swVersion"].as_str().map(str::to_string).filter(|s| !s.is_empty())
    }

    pub fn capabilities(&self) -> Capabilities {
        let mut detections = vec![Detection::Motion, Detection::Person];
        if self.doorbell() {
            detections.push(Detection::Visitor);
        }
        Capabilities {
            // The stream carries its sound (AAC); talk isn't built.
            audio: true,
            snapshot: true,
            detections,
            battery: self.battery(),
            cloud_video: Some(crate::BRAND.to_string()),
            ..Capabilities::default()
        }
    }
}

/// Arlo's names for its models (those the references name).
pub fn model_of(model_id: &str) -> Option<&'static str> {
    let m = model_id.to_ascii_uppercase();
    let base = m.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    Some(match base {
        "VMC4030" => "Pro 2",
        "VMC4040" => "Pro 3",
        "VMC4041" => "Pro 4",
        "VMC4050" => "Pro 5S 2K",
        "VMC5040" => "Ultra 2",
        "VMC3040" => "Arlo Q",
        "AVD1001" => "Video Doorbell",
        "AVD2001" => "Essential Video Doorbell",
        "VMB4000" => "Base Station",
        "VMB4540" | "VMB5000" => "SmartHub",
        _ => return None,
    })
}

/// Every device of the account, as listed (cameras, doorbells, base
/// stations and the rest).
pub async fn all_devices(account: &Account) -> Result<Vec<Device>, ApiError> {
    let data = account.api(reqwest::Method::GET, "v2/users/devices", None, None, false).await?;
    let mut all: Vec<Device> = serde_json::from_value(data).map_err(|_| ApiError::Other("Arlo's device list didn't read".into()))?;
    // A base station with a siren is listed twice (ha-eisenberg #21).
    let mut seen = std::collections::HashSet::new();
    all.retain(|d| !d.device_id.is_empty() && seen.insert(d.device_id.clone()));
    Ok(all)
}

/// The account's cameras and doorbells, in their ids' order (the channel
/// numbers they're offered under).
pub fn cameras(all: &[Device]) -> Vec<Device> {
    let mut cams: Vec<Device> = all.iter().filter(|d| d.is_camera()).cloned().collect();
    cams.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    cams
}

/// A command to `device`, through its base station (`notify/<parent>`).
pub async fn notify(
    account: &Account,
    device: &Device,
    user_id: &str,
    action: &str,
    resource: &str,
    properties: Value,
) -> Result<Value, ApiError> {
    let body = json!({
        "from": format!("{user_id}_web"),
        "to": device.parent(),
        "action": action,
        "resource": resource,
        "publishResponse": false,
        "transId": trans_id(),
        "properties": properties,
    });
    let path = format!("users/devices/notify/{}", device.parent());
    account
        .api(reqwest::Method::POST, &path, Some(body), Some(&device.x_cloud_id), false)
        .await
}

fn trans_id() -> String {
    format!("web!{}", uuid::Uuid::new_v4())
}

/// Starts the camera's stream: the RTSP link Arlo's media server serves it
/// on (as `rtsps://`: it's TLS on 443).
pub async fn start_stream(account: &Account, device: &Device, user_id: &str) -> Result<Url, ApiError> {
    let body = json!({
        "from": format!("{user_id}_web"),
        "to": device.parent(),
        "action": "set",
        "resource": format!("cameras/{}", device.device_id),
        "publishResponse": true,
        "transId": trans_id(),
        "properties": { "activityState": "startUserStream", "cameraId": device.device_id },
    });
    let data = account
        .api(
            reqwest::Method::POST,
            "users/devices/startStream",
            Some(body),
            Some(&device.x_cloud_id),
            true,
        )
        .await?;
    let raw = data["url"].as_str().unwrap_or_default();
    stream_url(raw).ok_or_else(|| ApiError::Other("Arlo's stream has no RTSP link".into()))
}

/// The link `startStream` gives (`rtsp://…:443/…`) as the RTSPS it is.
pub fn stream_url(raw: &str) -> Option<Url> {
    let raw = raw.trim();
    let rest = raw
        .strip_prefix("rtsps://")
        .or_else(|| raw.strip_prefix("rtsp://"))
        .or_else(|| raw.strip_prefix("RTSP://"))?;
    Url::parse(&format!("rtsps://{rest}")).ok().filter(|u| u.host_str().is_some())
}

/// Stops the camera's stream (`activityState: idle`).
pub async fn stop_stream(account: &Account, device: &Device, user_id: &str) -> Result<(), ApiError> {
    notify(
        account,
        device,
        user_id,
        "set",
        &format!("cameras/{}", device.device_id),
        json!({ "activityState": "idle" }),
    )
    .await?;
    Ok(())
}

/// Tells a base station to publish its cameras' events to this session
/// (`subscriptions/<user>_web`, renewed every minute; ha-eisenberg's
/// `register_event_subscription`, pyaarlo's ping). Never sent to a battery
/// camera on Wi-Fi alone: it would wake it.
pub async fn subscribe_base(account: &Account, base: &Device, user_id: &str) -> Result<(), ApiError> {
    notify(
        account,
        base,
        user_id,
        "set",
        &format!("subscriptions/{user_id}_web"),
        json!({ "devices": [base.device_id] }),
    )
    .await?;
    Ok(())
}

/// The last picture Arlo has of the camera (a presigned link, no login).
/// Only from Arlo's own domains (or the cloud's own address in tests).
pub async fn last_image(account: &Account, url: &str, allowed: &[String]) -> Result<Bytes, ApiError> {
    let u = Url::parse(url).map_err(|_| ApiError::Other("Arlo's picture link didn't read".into()))?;
    let host = u.host_str().unwrap_or_default();
    let own = account.endpoints().api.host_str() == Some(host) && account.endpoints().api.port() == u.port();
    let ours = u.scheme() == "https" && allowed.iter().any(|d| camstead_cloudkeys::tls::in_domain(host, d));
    if !(own || ours) {
        return Err(ApiError::Other("Arlo's picture link isn't Arlo's".into()));
    }
    let r = account.http().get(u).send().await.map_err(|e| ApiError::Offline(without_url(e)))?;
    if !r.status().is_success() {
        return Err(ApiError::Other(format!("Arlo's picture: {}", r.status())));
    }
    let jpeg = r.bytes().await.map_err(|e| ApiError::Offline(without_url(e)))?;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err(ApiError::Other("Arlo's picture isn't a JPEG".into()));
    }
    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_list_reads_as_arlo_lists_it() {
        let raw = json!([
            {"deviceId": "BS1", "deviceName": "Home", "deviceType": "basestation", "modelId": "VMB4540", "xCloudId": "X1", "state": "provisioned"},
            {"deviceId": "CAM2", "deviceName": "Yard", "deviceType": "camera", "modelId": "VMC4040P", "parentId": "BS1", "xCloudId": "X1",
             "properties": {"batteryLevel": 80, "connectionState": "available"}},
            {"deviceId": "CAM1", "deviceName": "", "deviceType": "camera", "modelId": "VMC4041P", "parentId": "BS1", "xCloudId": "X1",
             "properties": {"connectionState": "unavailable"}},
            {"deviceId": "DB1", "deviceName": "Door", "deviceType": "doorbell", "modelId": "AVD2001", "parentId": "DB1", "xCloudId": "X2",
             "connectivity": {"connected": true}},
            {"deviceId": "CAM2", "deviceName": "Yard", "deviceType": "camera", "modelId": "VMC4040P", "parentId": "BS1", "xCloudId": "X1"},
        ]);
        let mut all: Vec<Device> = serde_json::from_value(raw).unwrap();
        let mut seen = std::collections::HashSet::new();
        all.retain(|d| seen.insert(d.device_id.clone()));
        let cams = cameras(&all);
        assert_eq!(
            cams.iter().map(|c| c.device_id.as_str()).collect::<Vec<_>>(),
            ["CAM1", "CAM2", "DB1"]
        );
        assert_eq!(cams[0].name(), "Pro 4");
        assert!(!cams[0].online() && cams[0].on_base() && cams[0].battery());
        assert_eq!(cams[1].parent(), "BS1");
        let door = &cams[2];
        assert!(door.doorbell() && !door.on_base() && door.online() && door.battery());
        assert_eq!(door.model(), "Essential Video Doorbell");
        let caps = door.capabilities();
        assert_eq!(caps.cloud_video.as_deref(), Some("arlo"));
        assert!(caps.detections.contains(&Detection::Visitor) && !caps.talk);
    }

    #[test]
    fn the_stream_link_is_rtsps() {
        let u = stream_url("rtsp://203.0.113.7:443/vzmodulelive/CAM2_1?egressToken=t0k&userAgent=arloMobileClient").unwrap();
        assert_eq!(u.scheme(), "rtsps");
        assert_eq!(u.port(), Some(443));
        assert!(u.query().unwrap().contains("egressToken=t0k"));
        assert!(stream_url("https://x/y.mpd").is_none());
        assert!(stream_url("").is_none());
    }
}
