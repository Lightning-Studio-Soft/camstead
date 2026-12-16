//! The SDM API: the devices the owner shared, and the commands the hub
//! sends them (live streams, event images).
//!
//! Paths, traits and commands from Google's Device Access documentation
//! (developers.google.com/nest/device-access, see NOTICE); shapes checked
//! against python-google-nest-sdm (Apache-2.0), which Home Assistant uses.

use std::time::Duration;

use bytes::Bytes;
use camstead_core::api::{Capabilities, Detection};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::auth::{Account, ApiError, without_url};

pub const CAMERA: &str = "sdm.devices.types.CAMERA";
pub const DOORBELL: &str = "sdm.devices.types.DOORBELL";
pub const DISPLAY: &str = "sdm.devices.types.DISPLAY";

const INFO: &str = "sdm.devices.traits.Info";
const LIVE: &str = "sdm.devices.traits.CameraLiveStream";
const EVENT_IMAGE: &str = "sdm.devices.traits.CameraEventImage";
const CLIP_PREVIEW: &str = "sdm.devices.traits.CameraClipPreview";
const MOTION: &str = "sdm.devices.traits.CameraMotion";
const PERSON: &str = "sdm.devices.traits.CameraPerson";
const SOUND: &str = "sdm.devices.traits.CameraSound";
const CHIME: &str = "sdm.devices.traits.DoorbellChime";

/// Google renews a stream for five minutes at a time: the hub extends it
/// this long before it runs out.
const RENEW_MARGIN: Duration = Duration::from_secs(60);

/// How a device streams live video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    WebRtc,
    Rtsp,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::WebRtc => "WEB_RTC",
            Protocol::Rtsp => "RTSP",
        }
    }
}

/// A device as `enterprises/{project}/devices` lists it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    /// `enterprises/{project}/devices/{id}`.
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub traits: Value,
    #[serde(default)]
    pub parent_relations: Vec<Relation>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Relation {
    #[serde(default)]
    pub display_name: String,
}

#[derive(Debug, Default, Deserialize)]
struct DeviceList {
    #[serde(default)]
    devices: Vec<Device>,
}

impl Device {
    fn has(&self, t: &str) -> bool {
        self.traits.get(t).is_some()
    }

    /// A camera, a doorbell or a display with a camera (Nest Hub Max).
    pub fn is_camera(&self) -> bool {
        matches!(self.kind.as_str(), CAMERA | DOORBELL | DISPLAY) && self.has(LIVE)
    }

    pub fn doorbell(&self) -> bool {
        self.kind == DOORBELL || self.has(CHIME)
    }

    /// How it streams: WebRTC (newer cameras and doorbells) or RTSP.
    pub fn protocol(&self) -> Option<Protocol> {
        let list = self.traits[LIVE]["supportedProtocols"].as_array()?;
        let has = |p: Protocol| list.iter().any(|v| v.as_str() == Some(p.as_str()));
        if has(Protocol::WebRtc) {
            Some(Protocol::WebRtc)
        } else if has(Protocol::Rtsp) {
            Some(Protocol::Rtsp)
        } else {
            None
        }
    }

    /// The id after `devices/`.
    pub fn id(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or_default()
    }

    /// The owner's name for it, else its room's, else its kind.
    pub fn display_name(&self) -> String {
        let custom = self.traits[INFO]["customName"].as_str().map(str::trim).unwrap_or_default();
        if !custom.is_empty() {
            return custom.to_string();
        }
        if let Some(room) = self.parent_relations.iter().map(|r| r.display_name.trim()).find(|n| !n.is_empty()) {
            return room.to_string();
        }
        self.model()
    }

    pub fn model(&self) -> String {
        match self.kind.as_str() {
            DOORBELL => "Nest Doorbell",
            DISPLAY => "Nest Hub Max",
            _ => "Nest Cam",
        }
        .into()
    }

    /// Google makes a picture for each event (`CameraEventImage`).
    pub fn event_images(&self) -> bool {
        self.has(EVENT_IMAGE)
    }

    /// Battery cameras and doorbells send clip previews instead of images.
    pub fn clip_previews(&self) -> bool {
        self.has(CLIP_PREVIEW)
    }

    pub fn audio(&self) -> bool {
        self.traits[LIVE]["audioCodecs"].as_array().is_some_and(|a| !a.is_empty())
    }

    pub fn capabilities(&self) -> Capabilities {
        let mut detections = Vec::new();
        if self.has(MOTION) {
            detections.push(Detection::Motion);
        }
        if self.has(PERSON) {
            detections.push(Detection::Person);
        }
        if self.doorbell() {
            detections.push(Detection::Visitor);
        }
        Capabilities {
            audio: self.audio(),
            // No picture on demand: Google makes one only for an event
            // (the hub keeps it as the event's picture).
            snapshot: false,
            detections,
            // Google's API has no talk-back (ADR 0064).
            talk: false,
            cloud_video: Some(crate::BRAND.to_string()),
            ..Capabilities::default()
        }
    }

    /// Whether Google says it hears sound events (not a Camstead detection:
    /// they're left out).
    pub fn sound_events(&self) -> bool {
        self.has(SOUND)
    }
}

/// How long a device list is reused by the account's cameras: Google
/// allows a user five lists a minute per project.
pub const LIST_FRESH: Duration = Duration::from_secs(20);

/// The devices the owner shared that have a camera, in Google's order: a
/// list read in the last [`LIST_FRESH`], else a new one.
pub async fn devices(account: &Account) -> Result<Vec<Device>, ApiError> {
    devices_within(account, LIST_FRESH).await
}

/// The device list, read anew when the one kept is older than `max_age`.
pub async fn devices_within(account: &Account, max_age: Duration) -> Result<Vec<Device>, ApiError> {
    // A refused sign-in shows at once, whatever was read before.
    if account.revoked() {
        return Err(ApiError::Auth(crate::auth::AuthError::Revoked));
    }
    if let Some(d) = account.cached_devices(max_age) {
        return Ok(d);
    }
    let _turn = account.listing().lock().await;
    if let Some(d) = account.cached_devices(max_age) {
        return Ok(d);
    }
    let list = read_devices(account).await?;
    account.cache_devices(list.clone());
    Ok(list)
}

async fn read_devices(account: &Account) -> Result<Vec<Device>, ApiError> {
    let url = account
        .endpoints()
        .sdm
        .join(&format!("enterprises/{}/devices", account.project()))
        .map_err(|_| ApiError::Other("a bad project id".into()))?;
    let r = account.send(reqwest::Method::GET, url, None).await?;
    let list: DeviceList = r
        .json()
        .await
        .map_err(|e| ApiError::Other(format!("Google's device list didn't read: {}", without_url(e))))?;
    Ok(list.devices.into_iter().filter(Device::is_camera).collect())
}

/// One command to a device; its `results`.
pub async fn execute(account: &Account, device: &str, command: &str, params: Value) -> Result<Value, ApiError> {
    let url = account
        .endpoints()
        .sdm
        .join(&format!("{device}:executeCommand"))
        .map_err(|_| ApiError::Other("a bad device name".into()))?;
    let body = json!({ "command": command, "params": params });
    let r = account.send(reqwest::Method::POST, url, Some(&body)).await?;
    let v: Value = r
        .json()
        .await
        .map_err(|e| ApiError::Other(format!("Google's answer didn't read: {}", without_url(e))))?;
    Ok(v["results"].clone())
}

/// The device id's first characters: enough for a log.
pub fn short(device: &str) -> String {
    let id = device.rsplit('/').next().unwrap_or_default();
    id.chars().take(8).collect()
}

/// A live stream Google holds for the hub: until `expires`, unless
/// extended.
#[derive(Clone)]
pub struct Lease {
    pub kind: Protocol,
    /// RTSP: the `rtsps://` link (it carries a token: never logged).
    pub url: String,
    /// RTSP: `streamExtensionToken`; WebRTC: `mediaSessionId`.
    pub handle: String,
    /// When the hub extends it.
    pub renew_at: Instant,
}

impl std::fmt::Debug for Lease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lease").field("kind", &self.kind).finish_non_exhaustive()
    }
}

/// When to renew a stream that `results.expiresAt` says ends then (five
/// minutes when Google doesn't say).
fn renew_at(results: &Value) -> Instant {
    let left = results["expiresAt"]
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| (t.to_utc() - chrono::Utc::now()).to_std().unwrap_or_default())
        .unwrap_or(Duration::from_secs(300));
    Instant::now() + left.saturating_sub(RENEW_MARGIN).max(Duration::from_secs(5))
}

const RTSP_GENERATE: &str = "sdm.devices.commands.CameraLiveStream.GenerateRtspStream";
const RTSP_EXTEND: &str = "sdm.devices.commands.CameraLiveStream.ExtendRtspStream";
const RTSP_STOP: &str = "sdm.devices.commands.CameraLiveStream.StopRtspStream";
const WEBRTC_GENERATE: &str = "sdm.devices.commands.CameraLiveStream.GenerateWebRtcStream";
const WEBRTC_EXTEND: &str = "sdm.devices.commands.CameraLiveStream.ExtendWebRtcStream";
const WEBRTC_STOP: &str = "sdm.devices.commands.CameraLiveStream.StopWebRtcStream";

/// An RTSP stream: its link and extension token.
pub async fn generate_rtsp(account: &Account, device: &str) -> Result<Lease, ApiError> {
    let r = execute(account, device, RTSP_GENERATE, json!({})).await?;
    let url = r["streamUrls"]["rtspUrl"].as_str().unwrap_or_default().to_string();
    let handle = r["streamExtensionToken"].as_str().unwrap_or_default().to_string();
    if url.is_empty() || handle.is_empty() {
        return Err(ApiError::Other("Google gave no stream link".into()));
    }
    Ok(Lease {
        kind: Protocol::Rtsp,
        url,
        handle,
        renew_at: renew_at(&r),
    })
}

/// A WebRTC stream: the hub's offer, Google's answer.
pub async fn generate_webrtc(account: &Account, device: &str, offer: &str) -> Result<(Lease, String), ApiError> {
    let r = execute(account, device, WEBRTC_GENERATE, json!({ "offerSdp": offer })).await?;
    let answer = r["answerSdp"].as_str().unwrap_or_default().to_string();
    let handle = r["mediaSessionId"].as_str().unwrap_or_default().to_string();
    if answer.is_empty() || handle.is_empty() {
        return Err(ApiError::Other("Google gave no answer to the offer".into()));
    }
    Ok((
        Lease {
            kind: Protocol::WebRtc,
            url: String::new(),
            handle,
            renew_at: renew_at(&r),
        },
        answer,
    ))
}

/// The stream for five more minutes. An RTSP stream's token changes (the
/// link stays the same).
pub async fn extend(account: &Account, device: &str, lease: &Lease) -> Result<Lease, ApiError> {
    let (command, params) = match lease.kind {
        Protocol::Rtsp => (RTSP_EXTEND, json!({ "streamExtensionToken": lease.handle })),
        Protocol::WebRtc => (WEBRTC_EXTEND, json!({ "mediaSessionId": lease.handle })),
    };
    let r = execute(account, device, command, params).await?;
    let key = match lease.kind {
        Protocol::Rtsp => "streamExtensionToken",
        Protocol::WebRtc => "mediaSessionId",
    };
    Ok(Lease {
        handle: r[key].as_str().filter(|h| !h.is_empty()).unwrap_or(&lease.handle).to_string(),
        renew_at: renew_at(&r),
        ..lease.clone()
    })
}

/// Ends the stream at Google.
pub async fn stop(account: &Account, device: &str, lease: &Lease) -> Result<(), ApiError> {
    let (command, params) = match lease.kind {
        Protocol::Rtsp => (RTSP_STOP, json!({ "streamExtensionToken": lease.handle })),
        Protocol::WebRtc => (WEBRTC_STOP, json!({ "mediaSessionId": lease.handle })),
    };
    execute(account, device, command, params).await.map(|_| ())
}

/// An event's picture (`CameraEventImage.GenerateImage`, within 30 s of
/// the event): a JPEG at most `width` wide.
pub async fn event_image(account: &Account, device: &str, event_id: &str, width: u32) -> Result<Bytes, ApiError> {
    let r = execute(
        account,
        device,
        "sdm.devices.commands.CameraEventImage.GenerateImage",
        json!({ "eventId": event_id }),
    )
    .await?;
    let (Some(url), Some(token)) = (r["url"].as_str(), r["token"].as_str()) else {
        return Err(ApiError::Other("Google gave no picture".into()));
    };
    let mut url = url::Url::parse(url).map_err(|_| ApiError::Other("Google's picture link didn't read".into()))?;
    url.query_pairs_mut().append_pair("width", &width.to_string());
    // The picture's own token, as `Basic` (Google's documented form).
    let resp = account
        .http()
        .get(url)
        .header("authorization", format!("Basic {token}"))
        .send()
        .await
        .map_err(|e| ApiError::Offline(without_url(e)))?;
    if !resp.status().is_success() {
        return Err(ApiError::Refused(resp.status().as_u16(), "the event's picture".into()));
    }
    let jpeg = resp.bytes().await.map_err(|e| ApiError::Offline(without_url(e)))?;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err(ApiError::Other("Google's picture isn't a JPEG".into()));
    }
    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doorbell() -> Device {
        serde_json::from_value(json!({
            "name": "enterprises/p1/devices/AVPHwEtdoorbell1",
            "type": "sdm.devices.types.DOORBELL",
            "assignee": "enterprises/p1/structures/s1/rooms/r1",
            "traits": {
                "sdm.devices.traits.Info": {"customName": ""},
                "sdm.devices.traits.CameraLiveStream": {
                    "videoCodecs": ["H264"], "audioCodecs": ["OPUS"], "supportedProtocols": ["WEB_RTC"]
                },
                "sdm.devices.traits.CameraMotion": {},
                "sdm.devices.traits.CameraPerson": {},
                "sdm.devices.traits.CameraClipPreview": {},
                "sdm.devices.traits.DoorbellChime": {}
            },
            "parentRelations": [{"parent": "enterprises/p1/structures/s1/rooms/r1", "displayName": "Front Door"}]
        }))
        .unwrap()
    }

    #[test]
    fn devices_read_as_the_sdm_api_lists_them() {
        let d = doorbell();
        assert!(d.is_camera() && d.doorbell());
        assert_eq!(d.protocol(), Some(Protocol::WebRtc));
        assert_eq!(d.display_name(), "Front Door", "the room's name when it has none of its own");
        assert_eq!(d.id(), "AVPHwEtdoorbell1");
        let caps = d.capabilities();
        assert_eq!(caps.cloud_video.as_deref(), Some("nest"));
        assert_eq!(caps.detections, [Detection::Motion, Detection::Person, Detection::Visitor]);
        assert!(!caps.talk && !caps.snapshot && caps.audio);
        assert!(d.clip_previews() && !d.event_images());

        let cam: Device = serde_json::from_value(json!({
            "name": "enterprises/p1/devices/cam2",
            "type": "sdm.devices.types.CAMERA",
            "traits": {
                "sdm.devices.traits.Info": {"customName": "Garage"},
                "sdm.devices.traits.CameraLiveStream": {
                    "videoCodecs": ["H264"], "audioCodecs": ["AAC"], "supportedProtocols": ["RTSP"]
                },
                "sdm.devices.traits.CameraEventImage": {},
                "sdm.devices.traits.CameraMotion": {},
                "sdm.devices.traits.CameraSound": {}
            }
        }))
        .unwrap();
        assert_eq!((cam.protocol(), cam.display_name()), (Some(Protocol::Rtsp), "Garage".to_string()));
        assert!(cam.event_images() && cam.sound_events() && !cam.doorbell());
        assert_eq!(cam.capabilities().detections, [Detection::Motion]);

        let thermostat: Device = serde_json::from_value(json!({
            "name": "enterprises/p1/devices/t1", "type": "sdm.devices.types.THERMOSTAT", "traits": {}
        }))
        .unwrap();
        assert!(!thermostat.is_camera());
    }

    #[test]
    fn a_stream_is_renewed_a_minute_before_it_ends() {
        let in_5 = (chrono::Utc::now() + chrono::Duration::seconds(300)).to_rfc3339();
        let at = renew_at(&json!({ "expiresAt": in_5 }));
        let left = at - Instant::now();
        assert!(left > Duration::from_secs(230) && left <= Duration::from_secs(240), "{left:?}");
        let past = renew_at(&json!({ "expiresAt": "2020-01-01T00:00:00Z" }));
        assert!(past - Instant::now() <= Duration::from_secs(5));
    }
}
