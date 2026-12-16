//! What the driver reads from the official Protect Integration API
//! (Ubiquiti's OpenAPI document, version 7.3.70 on developer.ui.com), and
//! what it makes of it. Unknown fields are ignored and missing ones take
//! their defaults: replies differ between Protect versions.
//!
//! The camera's MAC address is never read (nothing here needs it, and it
//! never goes in a log or the hub's database).

use std::collections::BTreeSet;

use camstead_core::api::{Capabilities, Detection, PtzCaps};
use serde::Deserialize;

/// `GET /v1/meta/info`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaInfo {
    #[serde(default)]
    pub application_version: Option<String>,
}

/// `GET /v1/nvrs`: the console itself.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Nvr {
    #[serde(default)]
    pub name: Option<String>,
    /// The console's model (`UDM-Pro`, `UNVR`, `UCKG2`).
    #[serde(rename = "type", default)]
    pub model: Option<String>,
}

/// `GET /v1/cameras` (each) and `GET /v1/cameras/{id}`.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Camera {
    pub id: String,
    /// `CONNECTED`, `CONNECTING` or `DISCONNECTED` (to the console).
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub name: Option<String>,
    /// The model's name (`UVC G4 Bullet`, `UVC G4 Doorbell Pro`, `UVC G5 PTZ`).
    #[serde(rename = "type", default)]
    pub model: Option<String>,
    #[serde(default)]
    pub is_mic_enabled: bool,
    #[serde(default)]
    pub feature_flags: FeatureFlags,
    #[serde(default)]
    pub has_package_camera: bool,
    /// The patrol running (0–4), present on PTZ cameras.
    #[serde(default)]
    pub active_patrol_slot: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FeatureFlags {
    #[serde(default)]
    pub smart_detect_types: Vec<String>,
    #[serde(default)]
    pub smart_detect_audio_types: Vec<String>,
    #[serde(default)]
    pub has_mic: bool,
    #[serde(default)]
    pub has_speaker: bool,
}

/// `GET`/`POST /v1/cameras/{id}/rtsps-stream`: an `rtsps://` link per
/// quality turned on (`null` or missing when it's off).
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Streams {
    #[serde(default)]
    pub high: Option<String>,
    #[serde(default)]
    pub medium: Option<String>,
    #[serde(default)]
    pub low: Option<String>,
}

/// `POST /v1/cameras/{id}/talkback-session`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Talkback {
    /// `rtp://<address>:7004` (or `udp://`).
    pub url: String,
    /// `opus`, `aac`, `vorbis`.
    pub codec: String,
    #[serde(default)]
    pub sampling_rate: u32,
    #[serde(default)]
    pub bits_per_sample: u32,
}

impl Camera {
    pub fn connected(&self) -> bool {
        self.state.eq_ignore_ascii_case("CONNECTED")
    }

    fn model_has(&self, word: &str) -> bool {
        self.model.as_deref().is_some_and(|m| m.to_ascii_lowercase().contains(word))
    }

    /// A doorbell (G4 Doorbell, G4 Doorbell Pro, G6 Entry): its model says
    /// so, or it has a package camera (only doorbells do). The API has no
    /// flag for it.
    pub fn doorbell(&self) -> bool {
        self.model_has("doorbell") || self.model_has("entry") || self.has_package_camera
    }

    /// A PTZ camera (G4 PTZ, G5 PTZ): by its model; the API has no flag.
    pub fn ptz(&self) -> bool {
        self.model_has("ptz")
    }

    /// The name the owner gave it in Protect, else its model.
    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .or_else(|| self.model.clone())
            .unwrap_or_else(|| "UniFi camera".into())
    }

    /// What it can tell apart: motion always, its smart detections, the
    /// baby-cry and bark sounds, a doorbell's ring.
    pub fn detections(&self) -> Vec<Detection> {
        let mut set = BTreeSet::from([Detection::Motion]);
        for t in &self.feature_flags.smart_detect_types {
            if let Some(d) = object_kind(t) {
                set.insert(d);
            }
        }
        for t in &self.feature_flags.smart_detect_audio_types {
            if let Some(d) = audio_kind(t) {
                set.insert(d);
            }
        }
        if self.doorbell() {
            set.insert(Detection::Visitor);
        }
        set.into_iter().collect()
    }

    /// What the hub offers for it through the official API.
    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            // Presets only: the integration API goes to a saved slot or the
            // home position, and has no moves.
            ptz: self.ptz().then_some(PtzCaps {
                pan: false,
                tilt: false,
                zoom: false,
                presets: true,
                guard: false,
                patrol: false,
                tracking: false,
                calibrate: false,
            }),
            siren: false,
            light: false,
            talk: self.feature_flags.has_speaker,
            audio: self.feature_flags.has_mic && self.is_mic_enabled,
            snapshot: true,
            detections: self.detections(),
            ..Default::default()
        }
    }
}

/// A smart detection's object type, as a Camstead kind. A package is
/// something delivered: motion. A face or a plate is a person or a vehicle.
pub fn object_kind(t: &str) -> Option<Detection> {
    match t {
        "person" | "face" => Some(Detection::Person),
        "vehicle" | "licensePlate" => Some(Detection::Vehicle),
        "animal" => Some(Detection::Pet),
        "package" => Some(Detection::Motion),
        _ => None,
    }
}

/// A smart audio detection, as a Camstead kind: a baby crying, a dog
/// barking. Smoke and CO alarms, sirens, speech, glass and car horns have
/// no kind of their own here and are left out.
pub fn audio_kind(t: &str) -> Option<Detection> {
    match t {
        "alrmBabyCry" => Some(Detection::Cry),
        "alrmBark" => Some(Detection::Pet),
        _ => None,
    }
}

/// Which kinds a Protect event of `kind` (its `type`) with `smart` types is.
pub fn event_kinds(kind: &str, smart: &[String]) -> BTreeSet<Detection> {
    match kind {
        "motion" => BTreeSet::from([Detection::Motion]),
        "smartDetectZone" | "smartDetectLine" | "smartDetectLoiterZone" => {
            let found: BTreeSet<Detection> = smart.iter().filter_map(|t| object_kind(t)).collect();
            if found.is_empty() {
                BTreeSet::from([Detection::Motion])
            } else {
                found
            }
        }
        "smartAudioDetect" => smart.iter().filter_map(|t| audio_kind(t)).collect(),
        "ring" => BTreeSet::from([Detection::Visitor]),
        _ => BTreeSet::new(),
    }
}

/// The alias (the link's token) in an `rtsps://` link Protect handed out.
/// Only letters, digits, `-` and `_`: anything else isn't a link from Protect.
pub fn alias_of(link: &str) -> Option<String> {
    let u = url::Url::parse(link.trim()).ok()?;
    if !matches!(u.scheme(), "rtsps" | "rtsp") {
        return None;
    }
    let alias = u.path().trim_matches('/');
    let ok = !alias.is_empty() && alias.len() <= 128 && alias.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| alias.to_string())
}

/// The plain RTSP link the hub plays for `alias`: Protect serves the same
/// stream without TLS on 7447, at the console's address the owner gave (a
/// console with several networks may put another of its addresses in the
/// links it hands out; uiprotect, MIT, rewrites the host the same way).
pub fn plain_link(console_host: &str, rtsp_port: u16, alias: &str) -> String {
    format!("rtsp://{}:{rtsp_port}/{alias}", crate::client::url_host(console_host))
}

/// A stream link as logs show it: the alias is a credential.
pub fn redact(link: &str) -> String {
    match url::Url::parse(link) {
        Ok(u) => format!(
            "{}://{}{}/***",
            u.scheme(),
            u.host_str().unwrap_or("?"),
            u.port().map(|p| format!(":{p}")).unwrap_or_default()
        ),
        Err(_) => "***".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn camera(v: serde_json::Value) -> Camera {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_camera_as_the_api_describes_it() {
        let c = camera(json!({
            "id": "66f1a2b3c4d5e6f708091a2b", "modelKey": "camera", "state": "CONNECTED",
            "name": "Driveway", "type": "UVC G4 Bullet", "mac": "AABBCCDDEEFF", "isMicEnabled": true,
            "featureFlags": { "smartDetectTypes": ["person", "vehicle", "licensePlate"], "smartDetectAudioTypes": ["alrmSmoke", "alrmBabyCry"],
                              "hasMic": true, "hasSpeaker": false, "hasHdr": true, "videoModes": ["default"] },
            "hasPackageCamera": false, "activePatrolSlot": null, "micVolume": 100
        }));
        assert!(c.connected());
        assert_eq!(c.display_name(), "Driveway");
        assert!(!c.doorbell() && !c.ptz());
        assert_eq!(
            c.detections(),
            vec![Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Cry]
        );
        let caps = c.capabilities();
        assert!(caps.snapshot && caps.audio && !caps.talk && caps.ptz.is_none());
        assert!(!caps.siren && !caps.light && !caps.privacy);
    }

    #[test]
    fn doorbells_and_ptz_cameras_by_their_model() {
        let bell = camera(json!({ "id": "a", "type": "UVC G4 Doorbell Pro", "featureFlags": { "hasSpeaker": true } }));
        assert!(bell.doorbell());
        assert!(bell.detections().contains(&Detection::Visitor));
        assert!(bell.capabilities().talk);
        let pkg = camera(json!({ "id": "b", "type": "Something", "hasPackageCamera": true }));
        assert!(pkg.doorbell());
        let ptz = camera(json!({ "id": "c", "type": "UVC G5 PTZ", "state": "DISCONNECTED" }));
        assert!(ptz.ptz() && !ptz.connected());
        let caps = ptz.capabilities().ptz.unwrap();
        assert!(caps.presets && !caps.pan && !caps.tilt && !caps.zoom && !caps.patrol);
        assert_eq!(camera(json!({ "id": "d" })).display_name(), "UniFi camera");
        assert_eq!(
            camera(json!({ "id": "d", "name": " ", "type": "UVC G3 Flex" })).display_name(),
            "UVC G3 Flex"
        );
    }

    #[test]
    fn events_to_kinds() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(event_kinds("motion", &[]), BTreeSet::from([Detection::Motion]));
        assert_eq!(
            event_kinds("smartDetectZone", &s(&["person", "vehicle"])),
            BTreeSet::from([Detection::Person, Detection::Vehicle])
        );
        assert_eq!(event_kinds("smartDetectLine", &s(&["animal"])), BTreeSet::from([Detection::Pet]));
        assert_eq!(
            event_kinds("smartDetectLoiterZone", &s(&["face"])),
            BTreeSet::from([Detection::Person])
        );
        assert_eq!(
            event_kinds("smartDetectZone", &s(&["package"])),
            BTreeSet::from([Detection::Motion])
        );
        assert_eq!(event_kinds("smartDetectZone", &[]), BTreeSet::from([Detection::Motion]));
        assert_eq!(
            event_kinds("smartAudioDetect", &s(&["alrmBabyCry"])),
            BTreeSet::from([Detection::Cry])
        );
        assert!(event_kinds("smartAudioDetect", &s(&["alrmSmoke", "alrmSpeak"])).is_empty());
        assert_eq!(event_kinds("ring", &[]), BTreeSet::from([Detection::Visitor]));
        assert!(event_kinds("sensorOpened", &[]).is_empty());
        assert!(event_kinds("lightMotion", &[]).is_empty(), "a floodlight's motion isn't a camera's");
    }

    #[test]
    fn links_become_plain_rtsp_at_the_consoles_address() {
        assert_eq!(
            alias_of("rtsps://192.168.1.1:7441/AbCdEf0123456789?enableSrtp").as_deref(),
            Some("AbCdEf0123456789")
        );
        assert_eq!(alias_of("rtsps://10.9.0.1:7441/x_y-z").as_deref(), Some("x_y-z"));
        assert_eq!(alias_of("https://192.168.1.1/AbC"), None);
        assert_eq!(alias_of("rtsps://192.168.1.1:7441/"), None);
        assert_eq!(alias_of("rtsps://192.168.1.1:7441/a/b"), None);
        assert_eq!(alias_of("rtsps://192.168.1.1:7441/a%20b"), None);
        assert_eq!(plain_link("192.168.1.1", 7447, "AbC"), "rtsp://192.168.1.1:7447/AbC");
        assert_eq!(plain_link("fd00::1", 7447, "AbC"), "rtsp://[fd00::1]:7447/AbC");
        assert_eq!(redact("rtsp://192.168.1.1:7447/AbCdEf0123456789"), "rtsp://192.168.1.1:7447/***");
        assert_eq!(redact("not a link"), "***");
    }

    #[test]
    fn streams_with_nulls_and_missing_qualities() {
        let s: Streams = serde_json::from_value(json!({ "high": "rtsps://h:7441/a?enableSrtp", "medium": null, "package": null })).unwrap();
        assert_eq!(s.high.as_deref(), Some("rtsps://h:7441/a?enableSrtp"));
        assert_eq!((s.medium, s.low), (None, None));
        let t: Talkback = serde_json::from_value(
            json!({ "url": "rtp://192.168.1.30:7004", "codec": "opus", "samplingRate": 24000, "bitsPerSample": 16 }),
        )
        .unwrap();
        assert_eq!((t.codec.as_str(), t.sampling_rate), ("opus", 24000));
    }
}
