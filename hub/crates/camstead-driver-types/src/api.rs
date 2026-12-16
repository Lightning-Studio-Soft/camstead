//! The hub API's types that the driver protocol carries too
//! (`contracts/hub-api.md`, `contracts/driver-protocol.md`): what a camera
//! can do, its streams, PTZ and the light, the detection kinds, and the
//! channels of a device with several cameras. `camstead_core::api` and
//! `camstead_core::admin` re-export them.
//!
//! Field names are `camelCase` on the wire; the JSON is the hub API's,
//! byte for byte (`camstead-core`'s `tests/fixtures.rs`, the driver SDK's
//! `tests/fixtures.rs`).

use serde::{Deserialize, Serialize};

/// What a camera can detect; also the `kind` of the hub's events (`camstead_core::api::Event`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detection {
    Motion,
    Person,
    Vehicle,
    Pet,
    Visitor,
    Cry,
    /// A loud sound: heard by the hub in the camera's sound (ADR 0117), or
    /// reported by a camera.
    Sound,
}

impl Detection {
    pub const ALL: [Detection; 7] = [
        Detection::Motion,
        Detection::Person,
        Detection::Vehicle,
        Detection::Pet,
        Detection::Visitor,
        Detection::Cry,
        Detection::Sound,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Detection::Motion => "motion",
            Detection::Person => "person",
            Detection::Vehicle => "vehicle",
            Detection::Pet => "pet",
            Detection::Visitor => "visitor",
            Detection::Cry => "cry",
            Detection::Sound => "sound",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.as_str() == s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamId {
    Main,
    Sub,
}

impl StreamId {
    pub fn as_str(self) -> &'static str {
        match self {
            StreamId::Main => "main",
            StreamId::Sub => "sub",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PtzDirection {
    Left,
    Right,
    Up,
    Down,
    LeftUp,
    LeftDown,
    RightUp,
    RightDown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtzCaps {
    pub pan: bool,
    pub tilt: bool,
    pub zoom: bool,
    /// Saved positions to go to (`{"action":"preset"}`); on a camera with
    /// the hub's own driver, also to list, save, rename and delete
    /// (`/v1/cameras/{id}/ptz/presets`).
    pub presets: bool,
    // ---- PTZ guard, patrol, tracking, calibration (2026-10-17); omitted
    // when false.
    /// A guard position it goes back to (`/v1/cameras/{id}/ptz/guard`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guard: bool,
    /// Tours its presets (`/v1/cameras/{id}/ptz/patrol`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub patrol: bool,
    /// Follows what it detects: the `tracking` camera settings section.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tracking: bool,
    /// Can recalibrate its motors (`POST /v1/cameras/{id}/ptz/calibrate`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub calibrate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub ptz: Option<PtzCaps>,
    pub siren: bool,
    pub light: bool,
    pub talk: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub audio: bool,
    pub snapshot: bool,
    pub detections: Vec<Detection>,
    /// The camera has a privacy mode (`PUT /v1/cameras/{id}/privacy`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub privacy: bool,
    /// Recordings on the camera's SD card (`GET /v1/cameras/{id}/recordings`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sd_card: bool,
    /// The camera can post its own alerts to an address (a webhook): alerts
    /// through Camstead cloud when no hub runs (`/v1/alerts/cloud`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alert_webhook: bool,
    /// The camera can upload its own video to Camstead cloud (FTPS):
    /// cloud recording without a hub (ADR 0034).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub self_upload: bool,
    /// A battery camera (behind a Reolink Home Hub): its stream opens only
    /// while someone watches, and each picture wakes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub battery: bool,
    /// Detection settings the hub can change: kinds, sensitivity, zones
    /// (`/v1/cameras/{id}/detection`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detection_settings: bool,
    /// Privacy masks (`/v1/cameras/{id}/privacy-masks`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub privacy_masks: bool,
    // ---- email alerts and FTP uploads (camstead_core::delivery)
    /// The camera mails its own alerts (`/v1/cameras/{id}/email`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub camera_email: bool,
    /// The camera uploads to an FTP server of the owner's (`/v1/cameras/{id}/ftp`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub camera_ftp: bool,
    // ---- siren and light settings (2026-10-17)
    /// The camera's own siren settings: its alarm switch, volume and
    /// schedule (`/v1/cameras/{id}/siren-settings`, which every camera
    /// with a siren answers for its number of plays).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub siren_settings: bool,
    /// The floodlight's brightness, modes, schedule and triggers
    /// (`/v1/cameras/{id}/light-settings`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub light_settings: bool,
    // ---- camera administration and advanced network (2026-10-17, ADR 0041)
    /// Its users, time, firmware, restart, factory reset and network
    /// (`camstead_core::admin`, `camstead_core::network`); left out when it has none.
    #[serde(default, skip_serializing_if = "AdminCaps::is_none")]
    pub admin: AdminCaps,
    // ---- automations v2 (2026-10-17, ADR 0042)
    /// The camera's own rules, made in its maker's app, listed and
    /// switched on or off (`/v1/cameras/{id}/camera-rules`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub camera_rules: bool,
    // ---- the camera's card and sounds (2026-10-17)
    /// A card slot of its own: state, space, overwrite, format
    /// (`/v1/cameras/{id}/card`). Also without a card in, so a new one
    /// can be formatted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub card: bool,
    /// Its volumes, a doorbell's button sound, a Home Hub's tunes and
    /// paired chimes (`/v1/cameras/{id}/sounds`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sounds: bool,
    // ---- ONVIF v2 (2026-10-18, ADR 0051)
    /// An encoder sends H.265 and can send H.264 instead: the hub reads
    /// and switches it (`/v1/cameras/{id}/codec`, the owner's).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub codec_switch: bool,
    // ---- video through the maker's cloud (2026-10-21, ADR 0061)
    /// The maker whose cloud carries the camera's video (`ring`): there is
    /// no local stream. The hub fetches none until the owner turns it on
    /// for the camera (`camstead_core::api::Camera::cloud_video`), and never keeps one open
    /// that nobody watches or records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_video: Option<String>,
    // ---- TUTK at home (2026-10-23, ADR 0082)
    /// With `cloud_video`: the camera's video comes from its address at
    /// home first (keys from the maker's cloud, ADR 0060), so live view
    /// needs no yes and plays without one; `cloud_video` is then only the
    /// way through the maker's cloud when it doesn't answer at home, off
    /// until the owner turns it on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_video: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamInfo {
    pub id: StreamId,
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
}

/// What kind of device holds several cameras.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// A network video recorder (wired or Wi-Fi).
    Nvr,
    /// A hub of cameras: a Reolink Home Hub (battery and Wi-Fi cameras),
    /// a HomeKit bridge (Arlo's base station, ADR 0062).
    Hub,
    /// The cameras and doorbells of an account in the maker's cloud (Ring,
    /// ADR 0061).
    Account,
}

/// One camera of an NVR or Home Hub, as the device lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceChannel {
    /// 0-based, as the device numbers its channels.
    pub channel: u8,
    pub name: String,
    /// A camera is connected to this channel and answers.
    pub online: bool,
    pub model: Option<String>,
    /// Already one of the hub's cameras.
    pub added: bool,
    /// What the camera on this channel can do, from the device's abilities.
    pub capabilities: Capabilities,
}

/// A device with several cameras (`choose_channel` on `POST /v1/cameras`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceChannels {
    pub kind: DeviceKind,
    pub name: String,
    pub model: Option<String>,
    pub channels: Vec<DeviceChannel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum PtzRequest {
    Move {
        direction: PtzDirection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<u8>,
    },
    Stop,
    Preset {
        preset: u32,
    },
    /// Go to the guard position (`capabilities.ptz.guard`; 2026-10-17).
    Guard,
}

/// A floodlight (spotlight): `GET` and `PUT /v1/cameras/{id}/light`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightState {
    pub on: bool,
    /// 0-100, when the camera can dim it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightRequest {
    pub on: bool,
    /// 0-100; unchanged when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<u8>,
}

/// What the hub can do to a camera's administration
/// (`capabilities.admin`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AdminCaps {
    /// Its users: list, add, new passwords, delete; "Secure this camera".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub users: bool,
    /// Its time zone, daylight saving, formats and clock.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub time: bool,
    /// Its firmware's version (check and upload are `camstead_core::admin::Firmware`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub firmware: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub factory_reset: bool,
    /// Its address, DNS, ports and services (`camstead_core::network`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
    /// Its Wi-Fi: the network, the signal, a switch (`camstead_core::wifi`,
    /// 2026-10-18, ADR 0045).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wifi: bool,
}

impl AdminCaps {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }
}
