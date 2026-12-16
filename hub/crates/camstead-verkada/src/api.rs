//! What the hub reads from Verkada's API (ADR 0073), each a GET with the
//! API token, field names as Verkada's reference documents them:
//!
//! - `GET /cameras/v1/devices`: the organization's cameras, 200 a page
//!   (`page_size`, `page_token` → `next_page_token`);
//! - `GET /cameras/v1/footage/thumbnails/latest`: a camera's latest
//!   thumbnail as JPEG (`resolution` `low-res` or `hi-res`; Verkada makes
//!   hi-res ones only for cameras with time lapse on);
//! - `GET /v2/events`: the cameras' events (`product_types=camera`,
//!   `event_types`, `start_time` in RFC 3339, `limit`, `cursor`).
//!
//! The hub writes nothing to Verkada: no setting, alert rule, PTZ or audio
//! call.

use bytes::Bytes;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::Value;

use camstead_core::api::{Capabilities, Detection};

use crate::auth::{Account, ApiError};

/// Verkada's page limit for the cameras.
const PAGE: u32 = 200;
/// Pages read at most (an organization of 10,000 cameras).
const MAX_PAGES: usize = 50;
/// The permission a key needs for the reads.
pub const CAMERAS_READ: &str = "cameras (read-only)";

/// One camera, as `GET /cameras/v1/devices` lists it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Camera {
    pub camera_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub site_id: Option<String>,
    /// `Live`, or what Verkada says otherwise.
    #[serde(default)]
    pub status: Option<String>,
    /// `Up to date`, or a version.
    #[serde(default)]
    pub firmware: Option<String>,
    /// When the camera joined the organization (seconds since 1970).
    #[serde(default)]
    pub date_added: Option<Value>,
}

impl Camera {
    /// When it joined (`date_added`, a number or a string of one).
    pub fn added(&self) -> Option<i64> {
        match &self.date_added {
            Some(Value::Number(n)) => n.as_i64(),
            Some(Value::String(s)) => s.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn online(&self) -> bool {
        match self.status.as_deref().map(str::trim) {
            None | Some("") => true,
            Some(s) => s.eq_ignore_ascii_case("live") || s.eq_ignore_ascii_case("online"),
        }
    }

    pub fn model(&self) -> String {
        match self.model.as_deref().map(str::trim) {
            Some(m) if !m.is_empty() => format!("Verkada {m}"),
            _ => "Verkada camera".into(),
        }
    }

    pub fn name(&self) -> String {
        match self.name.as_deref().map(str::trim) {
            Some(n) if !n.is_empty() => n.to_string(),
            _ => self.model(),
        }
    }

    /// The model, and the site when it has one.
    pub fn label(&self) -> String {
        match self.site.as_deref().map(str::trim) {
            Some(s) if !s.is_empty() => format!("{}, {s}", self.model()),
            _ => self.model(),
        }
    }

    /// A firmware worth showing: a version, not Verkada's "Up to date".
    pub fn firmware(&self) -> Option<String> {
        self.firmware
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case("up to date"))
            .map(str::to_string)
    }

    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            // Sound comes in the stream when the camera's audio is on in
            // Command; talk is a separate key, not built.
            audio: true,
            snapshot: true,
            detections: vec![Detection::Motion, Detection::Person, Detection::Vehicle],
            cloud_video: Some(crate::BRAND.to_string()),
            ..Capabilities::default()
        }
    }
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    cameras: Vec<Camera>,
    #[serde(default)]
    next_page_token: Option<Value>,
}

/// A page token as Verkada writes it: a string, or a number.
fn token_of(v: &Option<Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

/// Every camera the key may read, in the order Verkada added them (a camera
/// keeps its place while others join or are renamed).
pub async fn cameras(account: &Account) -> Result<Vec<Camera>, ApiError> {
    let mut out: Vec<Camera> = Vec::new();
    let mut token: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut url = account.url("cameras/v1/devices")?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("page_size", &PAGE.to_string());
            if let Some(t) = &token {
                q.append_pair("page_token", t);
            }
        }
        let page: Page = serde_json::from_value(account.json(url, CAMERAS_READ).await?)
            .map_err(|_| ApiError::Other("Verkada's cameras didn't read".into()))?;
        let n = page.cameras.len();
        out.extend(page.cameras.into_iter().filter(|c| !c.camera_id.trim().is_empty()));
        match token_of(&page.next_page_token) {
            Some(t) if n > 0 && token.as_deref() != Some(t.as_str()) => token = Some(t),
            _ => break,
        }
    }
    out.sort_by(|a, b| a.camera_id.cmp(&b.camera_id));
    out.dedup_by(|a, b| a.camera_id == b.camera_id);
    out.sort_by_key(|c| (c.added().unwrap_or(i64::MAX), c.camera_id.clone()));
    Ok(out)
}

/// The latest thumbnail (JPEG) Verkada has of the camera.
pub async fn thumbnail(account: &Account, camera: &str, hi_res: bool) -> Result<Bytes, ApiError> {
    let mut url = account.url("cameras/v1/footage/thumbnails/latest")?;
    url.query_pairs_mut()
        .append_pair("camera_id", camera)
        .append_pair("resolution", if hi_res { "hi-res" } else { "low-res" });
    let r = account.get(url, CAMERAS_READ).await?;
    let body = r.bytes().await.map_err(|e| ApiError::Offline(crate::auth::without_url(e)))?;
    if body.len() < 4 || body[..2] != [0xff, 0xd8] {
        return Err(ApiError::Other("Verkada's thumbnail isn't a JPEG".into()));
    }
    Ok(body)
}

/// One event of `GET /v2/events`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Event {
    pub event_id: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub event_type: String,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub event_info: Value,
}

impl Event {
    /// What the event's detected objects name (`person`, `vehicle`).
    pub fn objects(&self) -> Vec<String> {
        let info = &self.event_info;
        let list = match &info["detected_objects"] {
            Value::Array(a) => a.iter().filter_map(|o| o.as_str().map(str::to_ascii_lowercase)).collect(),
            Value::String(s) => s.split(',').map(|o| o.trim().to_ascii_lowercase()).collect(),
            _ => Vec::new(),
        };
        let mut out: Vec<String> = list;
        if let Some(t) = info["object_type"].as_str() {
            out.push(t.to_ascii_lowercase());
        }
        out
    }
}

/// The event types the hub asks for: motion (with its detected objects),
/// and the alerts that name a person or a vehicle.
pub const EVENT_TYPES: &str = "motion,person_of_interest,license_plate_of_interest,line_crossing,loitering,crowd";

/// One page of events from `since`.
pub struct Events {
    pub items: Vec<Event>,
    pub cursor: Option<String>,
}

pub async fn events(account: &Account, since: DateTime<Utc>, cursor: Option<&str>, limit: u32) -> Result<Events, ApiError> {
    let mut url = account.url("v2/events")?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("product_types", "camera")
            .append_pair("event_types", EVENT_TYPES)
            .append_pair("start_time", &since.to_rfc3339_opts(SecondsFormat::Secs, true))
            .append_pair("limit", &limit.to_string());
        if let Some(c) = cursor {
            q.append_pair("cursor", c);
        }
    }
    let v = account.json(url, CAMERAS_READ).await?;
    let items = match &v["items"] {
        Value::Array(a) => a.iter().filter_map(|e| serde_json::from_value::<Event>(e.clone()).ok()).collect(),
        _ => Vec::new(),
    };
    let cursor = [&v["next_cursor"], &v["cursor"], &v["next_page_token"]]
        .into_iter()
        .find_map(|c| c.as_str().map(str::trim).filter(|c| !c.is_empty()).map(str::to_string));
    Ok(Events { items, cursor })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_camera_reads_from_verkadas_fields() {
        let c: Camera = serde_json::from_value(json!({
            "camera_id": "a1", "name": " Lobby ", "model": "CD52", "serial": "ABCD-1234",
            "site": "HQ", "site_id": "s1", "status": "Live", "firmware": "Up to date",
            "mac": "00:00:00:00:00:00", "local_ip": "10.0.0.5", "location_lat": 1.0
        }))
        .unwrap();
        assert!(c.online());
        assert_eq!(
            (c.name(), c.model(), c.label()),
            ("Lobby".into(), "Verkada CD52".into(), "Verkada CD52, HQ".into())
        );
        assert_eq!(c.firmware(), None);
        let caps = c.capabilities();
        assert_eq!(caps.cloud_video.as_deref(), Some("verkada"));
        assert!(caps.detections.contains(&Detection::Person) && caps.ptz.is_none() && !caps.talk);
        let off: Camera = serde_json::from_value(json!({"camera_id": "b", "status": "Offline", "firmware": "2.3.1"})).unwrap();
        assert!(!off.online());
        assert_eq!((off.name(), off.firmware()), ("Verkada camera".into(), Some("2.3.1".into())));
        assert_eq!(token_of(&Some(json!(2))), Some("2".into()));
        assert_eq!(token_of(&Some(json!(""))), None);
        assert_eq!(token_of(&None), None);
    }

    #[test]
    fn an_events_objects() {
        let e: Event = serde_json::from_value(json!({
            "event_id": "e1", "device_id": "a1", "device_type": "camera", "event_type": "motion",
            "timestamp": "2026-10-23T01:02:03Z", "event_info": {"detected_objects": ["Person", "vehicle"]}
        }))
        .unwrap();
        assert_eq!(e.objects(), vec!["person".to_string(), "vehicle".into()]);
        let e: Event = serde_json::from_value(json!({"event_id": "e2", "event_info": {"object_type": "animal"}})).unwrap();
        assert_eq!(e.objects(), vec!["animal".to_string()]);
    }
}
