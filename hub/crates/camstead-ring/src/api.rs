//! The account's devices, and what the hub asks Ring's cloud about them.
//!
//! Paths and fields from ring-client-api (MIT, see NOTICE): `api.ts`
//! (`ring_devices`), `ring-camera.ts` (snapshots from `app-snaps`, siren and
//! floodlight, the live-view ticket), `location.ts` (a location's event
//! history), `ring-types.ts` (device fields and kinds).

use bytes::Bytes;
use camstead_core::api::{Capabilities, Detection};
use serde::Deserialize;
use serde_json::Value;

use crate::auth::{Account, ApiError, Body, without_url};

/// What `ring_devices` lists (chimes, base stations, bridges and the rest
/// are left out: they have no camera).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Devices {
    #[serde(default)]
    pub doorbots: Vec<Device>,
    /// Doorbells shared with this account by another.
    #[serde(default)]
    pub authorized_doorbots: Vec<Device>,
    #[serde(default)]
    pub stickup_cams: Vec<Device>,
}

impl Devices {
    /// Every camera and doorbell, in Ring's id order (ids grow with time,
    /// so a device set up later comes last and the others keep their
    /// channel numbers).
    pub fn cameras(self) -> Vec<Device> {
        let mut all: Vec<Device> = Vec::new();
        for (mut d, doorbell) in self
            .doorbots
            .into_iter()
            .map(|d| (d, true))
            .chain(self.authorized_doorbots.into_iter().map(|d| (d, true)))
            .chain(self.stickup_cams.into_iter().map(|d| (d, false)))
        {
            d.doorbell = doorbell || is_doorbell_kind(&d.kind);
            if !all.iter().any(|x| x.id == d.id) {
                all.push(d);
            }
        }
        all.sort_by_key(|d| d.id);
        all
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Alerts {
    #[serde(default)]
    pub connection: Option<String>,
}

/// A Ring camera or doorbell as `ring_devices` lists it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Device {
    pub id: u64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub location_id: Option<String>,
    /// A string on most devices, an object on some.
    #[serde(default)]
    pub firmware_version: Value,
    /// Present (a number or a string) on battery devices.
    #[serde(default)]
    pub battery_life: Value,
    #[serde(default)]
    pub alerts: Option<Alerts>,
    /// Present on devices with a floodlight or spotlight.
    #[serde(default)]
    pub led_status: Value,
    /// Present on devices with a siren.
    #[serde(default)]
    pub siren_status: Value,
    #[serde(default)]
    pub settings: Value,
    /// Set from the list it came in (`doorbots`), or its kind.
    #[serde(skip)]
    pub doorbell: bool,
}

impl Device {
    pub fn online(&self) -> bool {
        self.alerts
            .as_ref()
            .and_then(|a| a.connection.as_deref())
            .is_none_or(|c| c != "offline")
    }

    pub fn model(&self) -> String {
        model_of(&self.kind).map(str::to_string).unwrap_or_else(|| {
            if self.doorbell {
                "Ring Doorbell".into()
            } else {
                "Ring Camera".into()
            }
        })
    }

    pub fn name(&self) -> String {
        let d = self.description.trim();
        if d.is_empty() { self.model() } else { d.to_string() }
    }

    pub fn firmware(&self) -> Option<String> {
        self.firmware_version.as_str().map(str::to_string).filter(|s| !s.is_empty())
    }

    /// Runs on its battery (a battery device wired and set to "wired" mode
    /// doesn't).
    pub fn battery(&self) -> bool {
        !self.battery_life.is_null() && self.settings["power_mode"].as_str() != Some("wired")
    }

    pub fn has_light(&self) -> bool {
        !self.led_status.is_null()
    }

    pub fn has_siren(&self) -> bool {
        !self.siren_status.is_null()
    }

    /// A speaker the hub can talk through: every camera and doorbell Ring
    /// makes has two-way talk; a third-party camera Ring shows through
    /// Ring Edge (`onvif_camera`) has none Ring reaches.
    pub fn has_speaker(&self) -> bool {
        !NO_SPEAKER_KINDS.contains(&self.kind.as_str())
    }

    /// Ring's Modes turned live view off for it (ring-client-api's check).
    pub fn live_view_disabled(&self) -> bool {
        self.settings["live_view_disabled"].as_bool() == Some(true)
    }

    pub fn capabilities(&self) -> Capabilities {
        let mut detections = vec![Detection::Motion, Detection::Person];
        if self.doorbell {
            detections.push(Detection::Visitor);
        }
        Capabilities {
            siren: self.has_siren(),
            light: self.has_light(),
            // Live view carries its sound, and talk goes back on it.
            talk: self.has_speaker(),
            audio: true,
            snapshot: true,
            detections,
            battery: self.battery(),
            cloud_video: Some(crate::BRAND.to_string()),
            ..Capabilities::default()
        }
    }
}

/// Kinds without a speaker Ring reaches (ring-types.ts's kinds).
const NO_SPEAKER_KINDS: &[&str] = &["onvif_camera"];

/// Doorbells listed outside `doorbots` (ring-types.ts's kinds).
fn is_doorbell_kind(kind: &str) -> bool {
    ["doorbot", "doorbell", "lpd_", "jbox_", "cocoa_doorbell"]
        .iter()
        .any(|p| kind.starts_with(p))
}

/// Ring's names for its kinds (ring-client-api's `RingCameraModel`).
pub fn model_of(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "doorbot" | "doorbell" | "doorbell_v3" => "Doorbell",
        "doorbell_v4" | "doorbell_v5" => "Doorbell 2",
        "doorbell_oyster" => "Doorbell 4",
        "doorbell_portal" => "Door View Cam",
        "doorbell_scallop" => "Doorbell 3 Plus",
        "doorbell_scallop_lite" => "Doorbell 3",
        "doorbell_graham_cracker" => "Doorbell Wired",
        "lpd_v1" | "lpd_v2" => "Doorbell Pro",
        "lpd_v4" => "Doorbell Pro 2",
        "jbox_v1" => "Doorbell Elite",
        "stickup_cam" | "stickup_cam_v3" | "stickup_cam_elite" | "stickup_cam_lunar" | "cocoa_camera" => "Stick Up Cam",
        "stickup_cam_longfin" => "Spotlight Cam Pro",
        "spotlightw_v2" | "hp_cam_v2" | "stickup_cam_v4" => "Spotlight Cam",
        "hp_cam_v1" | "floodlight_v1" | "floodlight_v2" => "Floodlight Cam",
        "floodlight_pro" => "Floodlight Pro",
        "cocoa_doorbell" => "Doorbell Gen 2",
        "cocoa_doorbell_v2" => "Battery Doorbell Plus",
        "cocoa_doorbell_v3" => "Battery Doorbell Pro",
        "cocoa_floodlight" => "Floodlight Cam Plus",
        "cocoa_spotlight" => "Spotlight Cam Plus",
        "stickup_cam_mini" => "Indoor Cam",
        _ => return None,
    })
}

/// The account's cameras and doorbells.
pub async fn devices(account: &Account) -> Result<Vec<Device>, ApiError> {
    let url = account.endpoints().clients.join("ring_devices").expect("a path");
    let d: Devices = account.get_json(url).await?;
    Ok(d.cameras())
}

/// A picture from the camera now (`force` asks the camera for a new one,
/// which wakes a battery camera).
pub async fn snapshot(account: &Account, id: u64, force: bool) -> Result<Bytes, ApiError> {
    let mut url = account.endpoints().snapshots.join(&format!("next/{id}")).expect("a path");
    if force {
        url.query_pairs_mut().append_pair("extras", "force");
    }
    let r = account.send(reqwest::Method::GET, url, Body::None, "image/jpeg").await?;
    let jpeg = r.bytes().await.map_err(|e| ApiError::Offline(without_url(e)))?;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err(ApiError::Other("Ring's snapshot isn't a JPEG".into()));
    }
    Ok(jpeg)
}

/// One event of a location's history (`CameraEvent`).
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Event {
    #[serde(default)]
    pub ding_id_str: String,
    #[serde(default)]
    pub doorbot_id: u64,
    /// `ding`, `motion`, `on_demand` (a live view), …
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub cv_properties: Value,
}

impl Event {
    /// A person, as Ring's computer vision says.
    pub fn person(&self) -> bool {
        let cv = &self.cv_properties;
        cv["detection_type"].as_str() == Some("human") || cv["person_detected"].as_bool() == Some(true)
    }

    pub fn at(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        chrono::DateTime::parse_from_rfc3339(&self.created_at).ok().map(|t| t.to_utc())
    }
}

#[derive(Debug, Deserialize)]
struct EventPage {
    #[serde(default)]
    events: Vec<Event>,
}

/// A location's newest events, newest first.
pub async fn events(account: &Account, location: &str) -> Result<Vec<Event>, ApiError> {
    let mut url = account
        .endpoints()
        .clients
        .join(&format!("locations/{location}/events"))
        .map_err(|_| ApiError::Other("a bad location id".into()))?;
    url.query_pairs_mut().append_pair("limit", "20");
    let page: EventPage = account.get_json(url).await?;
    Ok(page.events)
}

#[derive(Deserialize)]
struct Ticket {
    ticket: String,
}

/// A one-time ticket for the live-view signalling socket.
pub async fn ticket(account: &Account) -> Result<String, ApiError> {
    let url = account.endpoints().app.join("clap/ticket/request/signalsocket").expect("a path");
    let r = account.send(reqwest::Method::POST, url, Body::None, "application/json").await?;
    let t: Ticket = r.json().await.map_err(|e| ApiError::Other(without_url(e)))?;
    Ok(t.ticket)
}

/// The siren on or off (never called by tests against a real device).
pub async fn set_siren(account: &Account, id: u64, on: bool) -> Result<(), ApiError> {
    let path = if on { "siren_on" } else { "siren_off" };
    let url = account.endpoints().clients.join(&format!("doorbots/{id}/{path}")).expect("a path");
    account.send(reqwest::Method::PUT, url, Body::None, "application/json").await?;
    Ok(())
}

/// The floodlight or spotlight on or off.
pub async fn set_light(account: &Account, id: u64, on: bool) -> Result<(), ApiError> {
    let path = if on { "floodlight_light_on" } else { "floodlight_light_off" };
    let url = account.endpoints().clients.join(&format!("doorbots/{id}/{path}")).expect("a path");
    account.send(reqwest::Method::PUT, url, Body::None, "application/json").await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_device_list_reads_as_ring_types_say() {
        let raw = json!({
            "doorbots": [{
                "id": 30, "description": "Front Door", "kind": "cocoa_doorbell_v2", "location_id": "loc-1",
                "firmware_version": "cam-1.24.3100", "battery_life": "92", "alerts": {"connection": "online"},
                "settings": {"power_mode": "battery"}
            }],
            "authorized_doorbots": [],
            "stickup_cams": [{
                "id": 12, "description": "", "kind": "hp_cam_v2", "location_id": "loc-1",
                "firmware_version": {"version": 2}, "battery_life": null, "alerts": {"connection": "offline"},
                "led_status": "off", "siren_status": {"seconds_remaining": 0}, "settings": {}
            }],
            "chimes": [{"id": 99}],
            "base_stations": []
        });
        let d: Devices = serde_json::from_value(raw).unwrap();
        let cams = d.cameras();
        assert_eq!(cams.iter().map(|c| c.id).collect::<Vec<_>>(), [12, 30]);
        let spot = &cams[0];
        assert_eq!(spot.name(), "Spotlight Cam");
        assert!(!spot.online() && spot.has_light() && spot.has_siren() && !spot.battery() && !spot.doorbell);
        assert_eq!(spot.firmware(), None);
        let door = &cams[1];
        assert!(door.online() && door.doorbell && door.battery());
        assert_eq!(door.model(), "Battery Doorbell Plus");
        let caps = door.capabilities();
        assert_eq!(caps.cloud_video.as_deref(), Some("ring"));
        assert!(caps.detections.contains(&Detection::Visitor) && caps.battery && !caps.siren);
    }

    #[test]
    fn a_person_is_what_ring_s_vision_says() {
        let e: Event = serde_json::from_value(json!({
            "ding_id_str": "7", "doorbot_id": 30, "kind": "motion", "created_at": "2026-10-21T18:02:11.000Z",
            "cv_properties": {"detection_type": "human"}
        }))
        .unwrap();
        assert!(e.person());
        assert!(e.at().is_some());
    }
}
