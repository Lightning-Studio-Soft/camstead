//! The account's cameras, and what the hub asks SimpliSafe's cloud about
//! them.
//!
//! Paths and fields from simplisafe-python (MIT, see NOTICE: the user's
//! subscriptions, a system's cameras under `location.system.cameras`, a
//! camera's `uuid`, `serial`, `model`, `cameraSettings`, `supportedFeatures`)
//! and homebridge-simplisafe3 (MIT: which live view a camera has, from
//! `cameraSettings.admin.webRTCProvider`; the privacy shutter per alarm
//! mode). **Only reads**: nothing here changes a system's state, arms or
//! disarms it, or opens or closes a shutter.

use camstead_core::api::{Capabilities, Detection};
use serde_json::Value;

use crate::auth::{Account, ApiError};

/// How a camera's live view is served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Live {
    /// FLV over HTTPS from SimpliSafe's media servers (SimpliCam, Video
    /// Doorbell Pro: the provider `simplisafe`, or none named).
    Flv,
    /// WebRTC through SimpliSafe's LiveKit servers (`mist`).
    LiveKit,
    /// WebRTC signalled through Amazon Kinesis Video Streams (`kvs`).
    Kvs,
    /// A provider the hub doesn't speak.
    Other,
}

impl Live {
    pub fn as_str(self) -> &'static str {
        match self {
            Live::Flv => "flv",
            Live::LiveKit => "livekit",
            Live::Kvs => "kvs",
            Live::Other => "other",
        }
    }

    pub fn of_provider(p: Option<&str>) -> Self {
        match p.map(str::to_ascii_lowercase).as_deref() {
            None | Some("" | "simplisafe") => Live::Flv,
            Some("mist" | "livekit") => Live::LiveKit,
            Some("kvs") => Live::Kvs,
            Some(_) => Live::Other,
        }
    }
}

/// The alarm's mode, for which privacy shutter setting applies (read only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Off,
    Home,
    Away,
}

impl Mode {
    /// A system's `alarmState` (`OFF`, `HOME`, `AWAY`, `HOME_COUNT`,
    /// `AWAY_COUNT`, `ALARM`…): an unknown one counts as away, the strictest.
    pub fn of(alarm_state: &str) -> Self {
        let s = alarm_state.to_ascii_uppercase();
        if s == "OFF" {
            Mode::Off
        } else if s.starts_with("HOME") {
            Mode::Home
        } else {
            Mode::Away
        }
    }
}

/// A camera or doorbell as the subscriptions list it.
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    /// 32 hex digits: what live view and events name it by.
    pub uuid: String,
    /// Its 8-hex serial (events' `sensorSerial`).
    pub serial: String,
    pub name: String,
    /// `SS001`, `SS003` (SimpliCam), `SS002` (Video Doorbell Pro),
    /// `SSOBCM4`, `olympus` (outdoor), `scout` (wireless indoor),
    /// `mockingbird` (Video Doorbell Series 2)…
    pub model_code: String,
    /// The system (subscription) it belongs to: its location id.
    pub sid: u64,
    /// The system's location name, as SimpliSafe's app shows it.
    pub location: String,
    pub online: bool,
    pub live: Live,
    pub battery: bool,
    pub doorbell: bool,
    /// The owner's privacy shutter settings, per mode: `open`, `closed`,
    /// `closedAlarmOnly`.
    pub shutter: [String; 3],
    /// The alarm's mode now (read only, for the shutter).
    pub mode: Mode,
    /// The subscription says its cameras have live view (absent: yes).
    pub live_view: bool,
    pub firmware: Option<String>,
}

impl Camera {
    pub fn model(&self) -> String {
        match self.model_code.as_str() {
            "SS001" | "SS003" => "SimpliCam",
            "SS002" => "Video Doorbell Pro",
            "SSOBCM4" | "olympus" => "Outdoor Camera",
            "scout" => "Wireless Indoor Camera",
            "mockingbird" => "Video Doorbell",
            _ if self.doorbell => "SimpliSafe Doorbell",
            _ => "SimpliSafe Camera",
        }
        .to_string()
    }

    pub fn name(&self) -> String {
        let n = self.name.trim();
        if n.is_empty() { self.model() } else { n.to_string() }
    }

    /// The owner's privacy shutter is closed for the alarm's mode now:
    /// the hub asks for no picture and no video (on a SimpliCam that
    /// would open the shutter).
    pub fn private_now(&self) -> bool {
        let s = match self.mode {
            Mode::Off => &self.shutter[0],
            Mode::Home => &self.shutter[1],
            Mode::Away => &self.shutter[2],
        };
        !(s.is_empty() || s.eq_ignore_ascii_case("open"))
    }

    pub fn capabilities(&self) -> Capabilities {
        let mut detections = vec![Detection::Motion];
        if self.doorbell {
            detections.push(Detection::Visitor);
        }
        Capabilities {
            // The live view carries its sound; talk isn't built.
            audio: true,
            // A picture: the media server's for the older cameras while
            // their shutter is open, else an event's; never one that wakes
            // a camera.
            snapshot: true,
            detections,
            battery: self.battery,
            cloud_video: Some(crate::BRAND.to_string()),
            ..Capabilities::default()
        }
    }

    /// One camera from a system's `cameras` list.
    pub fn from_json(v: &Value, sid: u64, location: &str, mode: Mode, live_view: bool) -> Option<Self> {
        let uuid = v["uuid"].as_str().filter(|u| valid_uuid(u))?.to_ascii_lowercase();
        let settings = &v["cameraSettings"];
        let features = &v["supportedFeatures"];
        let model_code = v["model"].as_str().unwrap_or_default().trim().to_string();
        let live = Live::of_provider(settings["admin"]["webRTCProvider"].as_str());
        let wired = features["wired"].as_bool();
        let battery = features["battery"]
            .as_bool()
            .unwrap_or(wired == Some(false) || matches!(model_code.as_str(), "SSOBCM4" | "olympus"));
        let doorbell = features["doorbell"]
            .as_bool()
            .unwrap_or(matches!(model_code.as_str(), "SS002" | "mockingbird"));
        let serial = v["serial"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| uuid[uuid.len().saturating_sub(8)..].to_string());
        let shutter = |k: &str| settings[k].as_str().unwrap_or("open").to_string();
        let online = v["currentState"]["online"]
            .as_bool()
            .unwrap_or_else(|| v["status"].as_str().unwrap_or("online").eq_ignore_ascii_case("online"));
        Some(Self {
            uuid,
            serial,
            name: settings["cameraName"].as_str().unwrap_or_default().to_string(),
            model_code,
            sid,
            location: location.to_string(),
            online,
            live,
            battery,
            doorbell,
            shutter: [shutter("shutterOff"), shutter("shutterHome"), shutter("shutterAway")],
            mode,
            live_view,
            firmware: v["cameraStatus"]["firmwareVersion"]
                .as_str()
                .or(settings["admin"]["firmwareVersion"].as_str())
                .map(str::to_string)
                .filter(|f| !f.is_empty()),
        })
    }
}

/// A camera's id: hex digits (and dashes), nothing that could name
/// another path.
pub fn valid_uuid(u: &str) -> bool {
    (16..=64).contains(&u.len()) && u.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// Every camera of the user's systems, by system and uuid.
pub fn cameras_of(subscriptions: &Value) -> Vec<Camera> {
    let mut out: Vec<Camera> = Vec::new();
    for s in subscriptions["subscriptions"].as_array().into_iter().flatten() {
        let Some(sid) = s["sid"].as_u64() else { continue };
        let location = s["location"]["name"]
            .as_str()
            .or(s["location"]["street1"].as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        let system = &s["location"]["system"];
        let mode = Mode::of(system["alarmState"].as_str().unwrap_or("OFF"));
        let live_view = s["subscriptionFeatures"]["cameraFeatures"]["liveView"].as_bool().unwrap_or(true);
        for c in system["cameras"].as_array().into_iter().flatten() {
            if let Some(cam) = Camera::from_json(c, sid, &location, mode, live_view)
                && !out.iter().any(|x| x.uuid == cam.uuid)
            {
                out.push(cam);
            }
        }
    }
    out.sort_by(|a, b| (a.sid, &a.uuid).cmp(&(b.sid, &b.uuid)));
    out
}

/// The account's cameras.
pub async fn cameras(account: &Account) -> Result<Vec<Camera>, ApiError> {
    let mut url = account.api(&format!("users/{}/subscriptions", account.user_id()))?;
    url.query_pairs_mut().append_pair("activeOnly", "true");
    let v = account.json(reqwest::Method::GET, url, None).await?;
    Ok(cameras_of(&v))
}

/// What `…/v2/cameras/{uuid}/{sid}/live-view` gave: SimpliSafe's LiveKit
/// room or a Kinesis signalling channel (the reply's shape decides, not
/// the provider the camera names: SimpliSafe moves cameras between them).
#[derive(Clone, PartialEq, Eq)]
pub enum LiveView {
    LiveKit {
        url: String,
        token: String,
    },
    Kvs {
        url: String,
        client_id: String,
        ice: Vec<IceServer>,
    },
}

impl std::fmt::Debug for LiveView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Both carry credentials: never printed.
        f.write_str(match self {
            LiveView::LiveKit { .. } => "LiveView::LiveKit",
            LiveView::Kvs { .. } => "LiveView::Kvs",
        })
    }
}

/// A STUN or TURN server for a live view (shared with Wyze, ADR 0070).
pub use camstead_cloudkeys::webrtc::IceServer;

/// Reads a live-view reply.
pub fn live_view_of(v: &Value) -> Option<LiveView> {
    if let Some(lk) = v.get("liveKitDetails") {
        let url = lk["liveKitURL"].as_str()?.trim().to_string();
        let token = lk["userToken"].as_str()?.to_string();
        return (url.starts_with("wss://") || url.starts_with("ws://")).then_some(LiveView::LiveKit { url, token });
    }
    let url = v["signedChannelEndpoint"].as_str()?.trim().to_string();
    if !(url.starts_with("wss://") || url.starts_with("ws://")) {
        return None;
    }
    Some(LiveView::Kvs {
        url,
        client_id: v["clientId"].as_str().unwrap_or_default().to_string(),
        ice: v["iceServers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(IceServer::from_json)
            .collect(),
    })
}

/// Asks SimpliSafe for `camera`'s live view (LiveKit or Kinesis).
pub async fn live_view(account: &Account, camera: &Camera) -> Result<LiveView, ApiError> {
    let url = account
        .endpoints()
        .app_hub
        .join(&format!("cameras/{}/{}/live-view", camera.uuid, camera.sid))
        .map_err(|_| ApiError::Other("a bad path".into()))?;
    let v = account.json(reqwest::Method::GET, url, None).await?;
    live_view_of(&v).ok_or_else(|| ApiError::Other("SimpliSafe's live view reply didn't read".into()))
}

/// Wakes the cameras of `sid` (`…/v1/ss3/subscriptions/{sid}/camera-wakeup`,
/// `wakeAll`: SimpliSafe has no per-camera wake). The driver only sends it
/// when no other battery camera is on that system.
pub async fn wake(account: &Account, sid: u64) -> Result<(), ApiError> {
    let base = account
        .endpoints()
        .app_hub
        .join("../v1/")
        .map_err(|_| ApiError::Other("a bad path".into()))?;
    let url = base
        .join(&format!("ss3/subscriptions/{sid}/camera-wakeup"))
        .map_err(|_| ApiError::Other("a bad path".into()))?;
    account
        .send(reqwest::Method::POST, url, Some(&serde_json::json!({ "wakeAll": true })))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_subscriptions_read_as_simplisafe_lists_them() {
        let raw = json!({"subscriptions": [{
            "uid": 1234, "sid": 5678, "sStatus": 20,
            "subscriptionFeatures": {"cameraFeatures": {"liveView": true}},
            "location": {"name": "Home", "system": {"serial": "FAKE0001", "version": 3, "alarmState": "HOME", "cameras": [
                {"uuid": "1f0a2b3c4d5e6f708192a3b4c5d6e7f8", "serial": "c5d6e7f8", "model": "SS002", "status": "online",
                 "cameraSettings": {"cameraName": "Front Door", "shutterHome": "open", "admin": {"firmwareVersion": "2.11.1"}},
                 "supportedFeatures": {"doorbell": true, "wired": true, "providers": {"webrtc": "none", "live": "simplisafe"}}},
                {"uuid": "0e0a2b3c4d5e6f708192a3b4c5d6e7f8", "model": "SS003", "status": "offline",
                 "cameraSettings": {"cameraName": "", "shutterHome": "closed", "shutterOff": "open"}},
                {"uuid": "AE8F0F0DD89E4CA5A51C8D8CF125E522", "serial": "f125e522", "model": "SSOBCM4",
                 "cameraSettings": {"cameraName": "Back Yard", "admin": {"webRTCProvider": "mist"}},
                 "cameraStatus": {"firmwareVersion": "1.53.4.44377"},
                 "supportedFeatures": {"providers": {"webrtc": "kvs"}, "battery": true, "wired": false, "doorbell": false},
                 "currentState": {"online": true}},
                {"uuid": "../etc", "model": "SS001"}
            ]}}
        }]});
        let all = cameras_of(&raw);
        assert_eq!(all.len(), 3, "the bad uuid is left out");
        assert_eq!(all[0].name(), "SimpliCam");
        assert!(!all[0].online && all[0].private_now(), "closed at home");
        assert_eq!(all[0].serial, "c5d6e7f8", "from the uuid when it isn't given");
        assert_eq!(all[1].name(), "Front Door");
        assert!(all[1].doorbell && all[1].capabilities().detections.contains(&Detection::Visitor));
        assert!(!all[1].private_now());
        assert_eq!(
            (all[1].live, all[2].live),
            (Live::Flv, Live::LiveKit),
            "the admin's provider decides"
        );
        assert!(all[2].battery && !all[2].doorbell);
        assert_eq!(all[2].uuid, "ae8f0f0dd89e4ca5a51c8d8cf125e522");
        assert_eq!(all[2].firmware.as_deref(), Some("1.53.4.44377"));
        assert_eq!(all[2].model(), "Outdoor Camera");
        assert_eq!(all[2].capabilities().cloud_video.as_deref(), Some("simplisafe"));
        assert!(
            !all[2].capabilities().detections.contains(&Detection::Person),
            "no person event is known"
        );
        assert_eq!(all[2].location, "Home");
        assert_eq!(Mode::of("AWAY_COUNT"), Mode::Away);
        assert_eq!(Live::of_provider(Some("kvs")), Live::Kvs);
        assert_eq!(Live::of_provider(Some("tutk")), Live::Other);
    }

    #[test]
    fn live_view_replies_by_their_shape() {
        let lk = live_view_of(
            &json!({"liveKitDetails": {"liveKitURL": "wss://livestream.example:7880", "userToken": "jwt"}, "cameraStatus": "online"}),
        );
        assert_eq!(
            lk,
            Some(LiveView::LiveKit {
                url: "wss://livestream.example:7880".into(),
                token: "jwt".into()
            })
        );
        let kvs = live_view_of(
            &json!({"signedChannelEndpoint": "wss://v-1.kinesisvideo.example/?X-Amz-Signature=s", "clientId": "c1",
            "iceServers": [{"urls": ["turn:t.example:443?transport=udp"], "username": "u", "credential": "p"}, {"urls": "stun:s.example:443"}]}),
        );
        let Some(LiveView::Kvs { client_id, ice, .. }) = kvs else {
            panic!()
        };
        assert_eq!((client_id.as_str(), ice.len()), ("c1", 2));
        assert_eq!(ice[1].urls, vec!["stun:s.example:443".to_string()]);
        assert_eq!(live_view_of(&json!({"signedChannelEndpoint": "https://x"})), None);
        assert!(
            !format!(
                "{:?}",
                LiveView::LiveKit {
                    url: "u".into(),
                    token: "secret".into()
                }
            )
            .contains("secret")
        );
    }
}
