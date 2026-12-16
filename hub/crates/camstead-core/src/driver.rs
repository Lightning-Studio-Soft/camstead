//! The driver boundary (research §5, "the capability model"): everything the
//! hub needs from a camera brand. Built-in drivers implement these traits;
//! the media engine only needs [`StreamSource`], so drivers never touch
//! WebRTC or recording.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use futures::stream::BoxStream;

use crate::api::{Capabilities, Detection, PtzRequest, StreamId, StreamInfo};

// Where a stream is, the drivers' errors and what discovery finds: the
// driver protocol's too, so they are in the Apache-2.0
// `camstead-driver-types`.
pub use camstead_driver_types::driver::{Discovered, DriverError, MakerCloudError, StreamSource};

/// Something a camera reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverEvent {
    /// The full set of detections active right now (empty = all clear).
    Detections(BTreeSet<Detection>),
    /// Privacy mode switched on or off (also when changed from another app).
    Privacy(bool),
    /// Where the active detections are (ADR 0112): every box the camera
    /// gives for them now, sent with or just before their `Detections`.
    /// An empty list: no boxes. A kind keeps its boxes while the camera
    /// holds it. Drivers whose cameras give no positions never send it.
    Positions(Vec<crate::hub_zones::Position>),
}

/// A key of [`DriverInfo::extra`] the hub takes out before it stores
/// `extra`: the login it keeps for the camera in place of the password the
/// owner typed (Ring's refresh token, never the account's password; ADR
/// 0061). Stored as the camera's password, sealed in Phone only.
pub const KEEP_AS_PASSWORD: &str = "keepAsPassword";

/// What a driver learns about a camera when it connects.
#[derive(Debug, Clone, PartialEq)]
pub struct DriverInfo {
    pub name: String,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    pub capabilities: Capabilities,
    pub streams: Vec<StreamInfo>,
    /// Which camera of a device with several (an NVR's channel); `None` for
    /// a device that is one camera. Cameras on the same device share its
    /// connection.
    pub channel: Option<u8>,
    /// Driver-specific connection details the driver needs to reconnect
    /// (opaque to the hub; stored with the camera).
    pub extra: serde_json::Value,
    /// The camera accepted its factory login: the brand's default user with
    /// an empty password, as after a factory reset. The hub's proof of a
    /// reset when someone takes over a camera another home claims
    /// (`contracts/homes.md` §3, ADR 0028).
    pub factory_login: bool,
}

/// A connected camera.
#[async_trait]
pub trait TalkSink: Send {
    fn sample_rate(&self) -> u32;
    async fn send_pcm(&mut self, samples: &[i16]) -> Result<(), DriverError>;
    async fn close(&mut self);
}

/// A connected camera.
#[async_trait]
pub trait CameraDriver: Send + Sync {
    fn host(&self) -> &str;

    fn stream_source(&self, stream: StreamId) -> StreamSource;

    /// This camera's streams come through its own frame source instead of
    /// its links' protocol (ADR 0059, `crate::frames`): one
    /// [`FrameSource::open`](crate::frames::FrameSource::open) per
    /// connection of a stream, when the engine starts it (Xiaomi and eufy
    /// fetch the maker's keys and reach the camera there, ADR 0060). `None`
    /// (the default): its links' scheme picks, RTSP or a factory's
    /// [`DriverFactory::frame_sources`].
    fn frame_source(&self) -> Option<Arc<dyn crate::frames::FrameSource>> {
        None
    }

    /// The model (as `DriverInfo::model` reported it) can't serve its main
    /// and sub streams at once: with both open it freezes now and then. The
    /// hub then keeps one open (`MediaEngine::set_single_stream`).
    fn single_stream(&self, _model: Option<&str>) -> bool {
        false
    }

    /// The camera's streams are opened only while someone watches or
    /// records, never kept warm, and dropped soon after (as a battery
    /// camera's): a Matter camera's WebRTC session holds one of the few the
    /// camera serves at once (ADR 0063).
    fn on_demand(&self) -> bool {
        false
    }

    /// The hub's network changed (the phone it runs on is back on Wi-Fi,
    /// or on another network): the hub tries the camera again at once
    /// (ADR 0048). A driver forgets what would hold that back, such as a
    /// failed login it remembers so as not to try again too soon.
    fn network_changed(&self) {}

    /// The certificate the hub trusts for this camera's `rtsps://` streams
    /// (its SHA-256 in hex, ADR 0055), told when the camera starts, when it
    /// was trusted on first use and when the owner accepts a new one. A
    /// driver that opens TLS connections of its own to them (the talk
    /// back-channel) checks it; `None`: none trusted yet.
    fn tls_pinned(&self, _fingerprint: Option<&str>) {}

    /// Whether the owner lets the camera's video come through its maker's
    /// cloud (`capabilities.cloud_video`, ADR 0061), told when the camera
    /// starts and on every change. Until it's `true` the driver fetches no
    /// video from the maker's servers, whoever asks.
    fn set_cloud_video(&self, _on: bool) {}

    /// The login the hub keeps for this camera, changed by itself: Ring's
    /// refresh token turns over as it's used (ADR 0061). Each new value
    /// replaces the stored password (sealed in Phone only); never logged.
    /// `None`: it never changes.
    fn login_updates(&self) -> Option<BoxStream<'static, String>> {
        None
    }

    /// Refresh capabilities after restore/reconnect or a configuration change.
    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        Ok(None)
    }

    /// The streams as the camera's encoder says now (after an encoder
    /// change, 2026-10-17): a lighter read than [`Self::refresh_info`],
    /// which the hub uses when this answers `None`.
    async fn encoder_streams(&self) -> Result<Option<Vec<StreamInfo>>, DriverError> {
        Ok(None)
    }

    async fn settings(&self, _section: &str) -> Result<crate::settings::CameraSettings, DriverError> {
        Err(DriverError::Unsupported("camera settings".into()))
    }

    async fn set_setting(
        &self,
        _section: &str,
        _patch: &crate::settings::SettingPatch,
    ) -> Result<crate::settings::CameraSettings, DriverError> {
        Err(DriverError::Unsupported("camera settings".into()))
    }

    /// Detection settings (`capabilities.detection_settings`).
    async fn detection(&self) -> Result<crate::detection::DetectionSettings, DriverError> {
        Err(DriverError::Unsupported("detection settings".into()))
    }

    /// Writes one kind's changes after checking them against a fresh read;
    /// returns the settings read back.
    async fn set_detection(&self, _patch: &crate::detection::DetectionPatch) -> Result<crate::detection::DetectionSettings, DriverError> {
        Err(DriverError::Unsupported("detection settings".into()))
    }

    /// Privacy masks (`capabilities.privacy_masks`).
    async fn privacy_masks(&self) -> Result<crate::detection::PrivacyMasks, DriverError> {
        Err(DriverError::Unsupported("privacy masks".into()))
    }

    /// Replaces the masks after checking against a fresh read; returns them
    /// read back.
    async fn set_privacy_masks(&self, _patch: &crate::detection::PrivacyMasksPatch) -> Result<crate::detection::PrivacyMasks, DriverError> {
        Err(DriverError::Unsupported("privacy masks".into()))
    }

    /// The camera's video encoders and what they send
    /// (`capabilities.codec_switch`, ADR 0051).
    async fn video_codec(&self) -> Result<crate::codec::CameraCodec, DriverError> {
        Err(DriverError::Unsupported("video codec".into()))
    }

    /// Switches every encoder that sends H.265 and can send `codec`
    /// (`h264`) to it; returns the encoders read back. The streams may
    /// change with it: the hub calls [`Self::refresh_info`] a moment later.
    async fn set_video_codec(&self, _codec: &str) -> Result<crate::codec::CameraCodec, DriverError> {
        Err(DriverError::Unsupported("video codec".into()))
    }

    /// A JPEG of the current frame; `Sub` asks for a small one (grid thumbnails).
    async fn snapshot(&self, stream: StreamId) -> Result<bytes::Bytes, DriverError>;

    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError>;

    /// Pan and tilt motor positions, when the camera reports them: the hub
    /// checks that a stop really stopped.
    async fn ptz_position(&self) -> Result<Option<(i64, i64)>, DriverError> {
        Ok(None)
    }

    /// The camera's Wi-Fi signal as it reports it (`None`: wired, or unknown).
    async fn wifi_signal(&self) -> Result<Option<i64>, DriverError> {
        Ok(None)
    }

    async fn siren(&self, on: bool, duration_seconds: Option<u32>) -> Result<(), DriverError>;

    async fn open_talk(&self) -> Result<Box<dyn TalkSink>, DriverError> {
        Err(DriverError::Unsupported("talk".into()))
    }

    /// Whether the camera is in privacy mode (camera asleep, no video).
    async fn privacy(&self) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("privacy mode".into()))
    }

    /// Switch privacy mode; returns the state the camera reports afterwards.
    async fn set_privacy(&self, _on: bool) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("privacy mode".into()))
    }

    /// The floodlight, when `capabilities.light`.
    async fn light(&self) -> Result<crate::api::LightState, DriverError> {
        Err(DriverError::Unsupported("light".into()))
    }

    /// Switch or dim the floodlight; returns the state read back.
    async fn set_light(&self, _req: &crate::api::LightRequest) -> Result<crate::api::LightState, DriverError> {
        Err(DriverError::Unsupported("light".into()))
    }

    // ---- PTZ presets, guard, patrol, calibration; siren and light
    // settings (2026-10-17). Unsupported unless the capabilities say so.
    // Writes check a fresh read and return what the camera reads back.

    /// Saved positions (`capabilities.ptz.presets`).
    async fn ptz_presets(&self) -> Result<crate::ptz::PtzPresets, DriverError> {
        Err(DriverError::Unsupported("PTZ presets".into()))
    }

    /// Saves where the camera points now as a new preset.
    async fn save_ptz_preset(&self, _name: &str) -> Result<crate::ptz::PtzPreset, DriverError> {
        Err(DriverError::Unsupported("PTZ presets".into()))
    }

    /// A new name for preset `id`; its position stays.
    async fn rename_ptz_preset(&self, _id: u32, _name: &str) -> Result<crate::ptz::PtzPreset, DriverError> {
        Err(DriverError::Unsupported("PTZ presets".into()))
    }

    async fn delete_ptz_preset(&self, _id: u32) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ presets".into()))
    }

    /// The guard position (`capabilities.ptz.guard`).
    async fn ptz_guard(&self) -> Result<crate::ptz::PtzGuard, DriverError> {
        Err(DriverError::Unsupported("PTZ guard".into()))
    }

    async fn set_ptz_guard(&self, _patch: &crate::ptz::GuardPatch) -> Result<crate::ptz::PtzGuard, DriverError> {
        Err(DriverError::Unsupported("PTZ guard".into()))
    }

    /// The patrol (`capabilities.ptz.patrol`).
    async fn ptz_patrol(&self) -> Result<crate::ptz::PtzPatrol, DriverError> {
        Err(DriverError::Unsupported("PTZ patrol".into()))
    }

    async fn set_ptz_patrol(&self, _patch: &crate::ptz::PatrolPatch) -> Result<crate::ptz::PtzPatrol, DriverError> {
        Err(DriverError::Unsupported("PTZ patrol".into()))
    }

    /// Recalibrates the motors (`capabilities.ptz.calibrate`): the camera
    /// turns to its limits and back.
    async fn ptz_calibrate(&self) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("PTZ calibration".into()))
    }

    /// The camera's own siren settings (`capabilities.siren_settings`); the
    /// hub adds its number of plays.
    async fn siren_settings(&self) -> Result<crate::siren::SirenSettings, DriverError> {
        Err(DriverError::Unsupported("siren settings".into()))
    }

    /// Writes the camera's part of `patch` (`plays` is the hub's). Never
    /// sounds the siren.
    async fn set_siren_settings(&self, _patch: &crate::siren::SirenPatch) -> Result<crate::siren::SirenSettings, DriverError> {
        Err(DriverError::Unsupported("siren settings".into()))
    }

    /// The floodlight's settings (`capabilities.light_settings`).
    async fn light_settings(&self) -> Result<crate::light::LightSettings, DriverError> {
        Err(DriverError::Unsupported("light settings".into()))
    }

    async fn set_light_settings(&self, _patch: &crate::light::LightSettingsPatch) -> Result<crate::light::LightSettings, DriverError> {
        Err(DriverError::Unsupported("light settings".into()))
    }

    /// Days of a month with recordings of `stream` on the camera's SD card.
    async fn sd_days(&self, _year: i32, _month: u32, _stream: StreamId) -> Result<Vec<u32>, DriverError> {
        Err(DriverError::Unsupported("SD card".into()))
    }

    /// One day's recordings of `stream` on the SD card (camera-local
    /// `date`), and the camera's clock to place their local times.
    async fn sd_files(&self, _date: chrono::NaiveDate, _stream: StreamId) -> Result<(Vec<SdFile>, CameraClock), DriverError> {
        Err(DriverError::Unsupported("SD card".into()))
    }

    /// When the camera records to its card, per trigger and hour (2026-10-17).
    async fn sd_schedule(&self) -> Result<crate::recordings::SdSchedule, DriverError> {
        Err(DriverError::Unsupported("card schedule".into()))
    }

    /// Writes the weeks in `patch` after checking it against a fresh read;
    /// answers what the camera has then.
    async fn set_sd_schedule(&self, _patch: &crate::recordings::SdSchedulePatch) -> Result<crate::recordings::SdSchedule, DriverError> {
        Err(DriverError::Unsupported("card schedule".into()))
    }

    /// The camera's card (`capabilities.card`, 2026-10-17): its state and
    /// space, overwrite, the streams it records.
    async fn camera_card(&self) -> Result<crate::card::CameraCard, DriverError> {
        Err(DriverError::Unsupported("the camera's card".into()))
    }

    /// Writes `patch` after checking it against a fresh read.
    async fn set_camera_card(&self, _patch: &crate::card::CardPatch) -> Result<crate::card::CameraCard, DriverError> {
        Err(DriverError::Unsupported("the camera's card".into()))
    }

    /// Formats the card `req` names, after checking it against a fresh
    /// read: **every recording on it goes**. Answers the card afterwards.
    async fn format_card(&self, _req: &crate::card::FormatRequest) -> Result<crate::card::CameraCard, DriverError> {
        Err(DriverError::Unsupported("formatting the camera's card".into()))
    }

    /// The camera's sounds (`capabilities.sounds`, 2026-10-17). Never plays
    /// anything.
    async fn sounds(&self) -> Result<crate::sounds::CameraSounds, DriverError> {
        Err(DriverError::Unsupported("sounds".into()))
    }

    /// Writes `patch` after checking it against a fresh read; never plays
    /// anything.
    async fn set_sounds(&self, _patch: &crate::sounds::SoundsPatch) -> Result<crate::sounds::CameraSounds, DriverError> {
        Err(DriverError::Unsupported("sounds".into()))
    }

    /// The camera has its own Record audio setting (Reolink: `sounds` →
    /// `recordAudio`), which the hub's clips follow ([`Self::record_audio`]).
    fn records_audio_setting(&self) -> bool {
        false
    }

    /// The camera's own Record audio, read from it. The E1 Pro's RTSP
    /// keeps its sound with it off, so the hub reads it rather than
    /// trusting the stream (2026-10-17).
    async fn record_audio(&self) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("record audio".into()))
    }

    /// A recording's bytes (`range`: inclusive byte range), streamed.
    async fn sd_download(&self, _name: &str, _range: Option<(u64, u64)>) -> Result<SdBody, DriverError> {
        Err(DriverError::Unsupported("SD card".into()))
    }

    /// Event stream. It ends when the connection drops; call again to resubscribe.
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError>;

    /// The camera posts its own alerts to `url` (a webhook; alerts through
    /// Camstead cloud when no hub runs, ADR 0018). Other webhooks the owner
    /// set stay as they are. True when it had to turn on a camera setting
    /// the webhook needs (Reolink's push), which
    /// [`Self::clear_alert_webhook`] then turns back off.
    async fn set_alert_webhook(&self, _url: &str) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("alert webhook".into()))
    }

    /// The camera stops posting to Camstead. `restore`: turn back off what
    /// [`Self::set_alert_webhook`] turned on.
    async fn clear_alert_webhook(&self, _restore: bool) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("alert webhook".into()))
    }

    /// Asks the camera to post its test to `url`: true when the address
    /// answered 2xx.
    async fn test_alert_webhook(&self, _url: &str) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("alert webhook".into()))
    }

    /// The camera uploads its own video to Camstead cloud (cloud recording
    /// without a hub, ADR 0034), as [`SelfUpload`] says. Its other upload
    /// settings are replaced: the camera's FTP is Camstead's while a plan
    /// is on.
    async fn set_self_upload(&self, _upload: &SelfUpload) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("camera upload".into()))
    }

    /// The camera stops uploading (its FTP off, the login cleared).
    async fn clear_self_upload(&self) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("camera upload".into()))
    }

    /// Asks the camera to send its test file with `upload`'s settings: true
    /// when the server took it.
    async fn test_self_upload(&self, _upload: &SelfUpload) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("camera upload".into()))
    }

    // ---- email alerts and FTP uploads (crate::delivery) -------------------

    /// The camera's own alert mails (`capabilities.camera_email`).
    async fn camera_email(&self) -> Result<crate::delivery::CameraEmail, DriverError> {
        Err(DriverError::Unsupported("camera email".into()))
    }

    /// Writes `patch` after checking it against a fresh read; returns the
    /// settings read back.
    async fn set_camera_email(&self, _patch: &crate::delivery::CameraEmailPatch) -> Result<crate::delivery::CameraEmail, DriverError> {
        Err(DriverError::Unsupported("camera email".into()))
    }

    /// The camera sends its test mail with what it has saved.
    async fn test_camera_email(&self) -> Result<crate::delivery::TestOutcome, DriverError> {
        Err(DriverError::Unsupported("camera email".into()))
    }

    /// The camera's own uploads to the owner's FTP server
    /// (`capabilities.camera_ftp`). The same settings carry Camstead's
    /// [`SelfUpload`] in Phone only.
    async fn camera_ftp(&self) -> Result<crate::delivery::CameraFtp, DriverError> {
        Err(DriverError::Unsupported("camera FTP".into()))
    }

    async fn set_camera_ftp(&self, _patch: &crate::delivery::CameraFtpPatch) -> Result<crate::delivery::CameraFtp, DriverError> {
        Err(DriverError::Unsupported("camera FTP".into()))
    }

    /// The camera uploads its test file with what it has saved.
    async fn test_camera_ftp(&self) -> Result<crate::delivery::TestOutcome, DriverError> {
        Err(DriverError::Unsupported("camera FTP".into()))
    }

    // ---- camera administration and advanced network (2026-10-17, ADR
    // 0041; crate::admin, crate::network). Unsupported unless
    // `capabilities.admin` says so. Passwords pass through and are never
    // kept or logged.

    /// The camera's users (`admin.users`), its login marked `hub`.
    async fn camera_users(&self) -> Result<crate::admin::CameraUsers, DriverError> {
        Err(DriverError::Unsupported("camera users".into()))
    }

    /// Adds a user (checked by the hub first); returns the users read back.
    async fn add_camera_user(&self, _user: &crate::admin::NewCameraUser) -> Result<crate::admin::CameraUsers, DriverError> {
        Err(DriverError::Unsupported("camera users".into()))
    }

    /// A new password for a user other than the hub's login.
    async fn set_camera_user_password(&self, _name: &str, _password: &str) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("camera users".into()))
    }

    /// Returns the users read back.
    async fn delete_camera_user(&self, _name: &str) -> Result<crate::admin::CameraUsers, DriverError> {
        Err(DriverError::Unsupported("camera users".into()))
    }

    /// A new password for the login the driver uses. Returns once the
    /// camera took it; the hub then checks the new one with a fresh
    /// connection ([`DriverFactory::connect`]) before it keeps it.
    async fn change_login_password(&self, _new: &str) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("camera users".into()))
    }

    /// The camera's time zone, daylight saving, formats and clock (`admin.time`).
    async fn camera_time(&self) -> Result<crate::admin::CameraTime, DriverError> {
        Err(DriverError::Unsupported("camera time".into()))
    }

    /// Writes `patch` (its zone already resolved by the hub) and sets the
    /// camera's clock to `now` (the hub's clock); returns what it reads back.
    async fn set_camera_time(
        &self,
        _patch: &crate::admin::CameraTimePatch,
        _now: chrono::DateTime<chrono::Utc>,
    ) -> Result<crate::admin::CameraTime, DriverError> {
        Err(DriverError::Unsupported("camera time".into()))
    }

    /// The firmware's version and what can be done with it (`admin.firmware`).
    async fn firmware(&self) -> Result<crate::admin::Firmware, DriverError> {
        Err(DriverError::Unsupported("firmware".into()))
    }

    /// Asks the camera whether its maker has a newer firmware (through the
    /// maker's servers): whether there is (`None`: it couldn't tell) and its
    /// version when said. Never installs anything.
    async fn check_firmware(&self) -> Result<(Option<bool>, Option<String>), DriverError> {
        Err(DriverError::Unsupported("firmware check".into()))
    }

    /// Sends a firmware file (checked by the hub first); the camera installs
    /// it and restarts.
    async fn install_firmware(&self, _name: &str, _file: bytes::Bytes) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("firmware upload".into()))
    }

    /// Restarts the camera now (`admin.restart`).
    async fn restart(&self) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("restart".into()))
    }

    /// Back to the factory's settings, users and password
    /// (`admin.factory_reset`): the camera can't stay with the hub.
    async fn factory_reset(&self) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("factory reset".into()))
    }

    /// Its address, DNS, services, UPnP and P2P (`admin.network`).
    async fn network(&self) -> Result<crate::network::NetworkSettings, DriverError> {
        Err(DriverError::Unsupported("network settings".into()))
    }

    /// Makes the camera's settings `next` (checked by the hub with
    /// `current.after(…)`, `current` a fresh read): services first, the
    /// address last, since the camera may drop off while its link restarts.
    /// Returns the settings read back, or `None` when the link was written
    /// and the camera can't be read where it was.
    async fn set_network(
        &self,
        _current: &crate::network::NetworkSettings,
        _next: &crate::network::NetworkSettings,
    ) -> Result<Option<crate::network::NetworkSettings>, DriverError> {
        Err(DriverError::Unsupported("network settings".into()))
    }

    // ---- the camera's Wi-Fi (2026-10-18, ADR 0045; crate::wifi).
    // Unsupported unless `capabilities.admin.wifi` says so. The password
    // passes through to the camera and is never kept or logged.

    /// The network it joins, how it's connected, its signal and band.
    async fn camera_wifi(&self) -> Result<crate::wifi::CameraWifi, DriverError> {
        Err(DriverError::Unsupported("Wi-Fi settings".into()))
    }

    /// The networks it sees now (`CameraWifi::can_scan`).
    async fn scan_wifi(&self) -> Result<crate::wifi::WifiNetworks, DriverError> {
        Err(DriverError::Unsupported("a Wi-Fi scan".into()))
    }

    /// The camera tries the network without keeping it
    /// (`CameraWifi::can_test`): whether it could join. Nothing changes
    /// either way.
    async fn test_wifi(&self, _ssid: &str, _password: &str) -> Result<bool, DriverError> {
        Err(DriverError::Unsupported("a Wi-Fi test".into()))
    }

    /// Makes the camera join `ssid` (checked by the hub first). It leaves
    /// the network it's on: `Offline` is a lost answer, after which it may
    /// have taken it.
    async fn set_camera_wifi(&self, _ssid: &str, _password: &str) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Wi-Fi settings".into()))
    }

    // ---- the camera's own rules (2026-10-17, ADR 0042)

    /// The rules the camera keeps itself (`capabilities.cameraRules`).
    async fn camera_rules(&self) -> Result<crate::camera_rules::CameraRules, DriverError> {
        Err(DriverError::Unsupported("camera rules".into()))
    }

    /// Switch one of them on or off; the rules read back after.
    async fn set_camera_rule(&self, _id: u32, _enabled: bool) -> Result<crate::camera_rules::CameraRules, DriverError> {
        Err(DriverError::Unsupported("camera rules".into()))
    }

    /// The owner removed the camera: the driver undoes what adding it did on
    /// the camera itself (a HomeKit accessory's pairing with the hub, ADR
    /// 0062; a Matter camera's hub fabric, ADR 0063), before
    /// [`Self::close`]; never when the hub merely stops or restarts the
    /// camera. Best effort: a camera that doesn't answer keeps it.
    async fn forget(&self) {}

    async fn close(&self);
}

/// What the user typed when adding a camera.
#[derive(Clone)]
pub struct ConnectRequest {
    pub host: String,
    pub username: String,
    pub password: String,
    /// Brand-specific options (e.g. `mainUrl`/`subUrl` for generic RTSP,
    /// `channel` for one camera of a Reolink NVR or Home Hub).
    pub options: serde_json::Value,
}

impl fmt::Debug for ConnectRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectRequest")
            .field("host", &self.host)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// Creates drivers for one brand.
#[async_trait]
pub trait DriverFactory: Send + Sync {
    /// Brand id stored with the camera, e.g. `"reolink"`.
    fn brand(&self) -> &str;

    /// A TCP port only this brand's cameras open: the hub scans the home
    /// network for it (`GET /v1/discovery`).
    fn discovery_port(&self) -> Option<u16> {
        None
    }

    /// Cameras the brand finds by itself (ONVIF's WS-Discovery, an external
    /// driver's own search). `lan` is the hub's own LAN addresses (no VPN,
    /// no virtual bridges); each one's /24 is the home network to search.
    async fn discover(&self, _lan: &[std::net::IpAddr]) -> Vec<Discovered> {
        Vec::new()
    }

    /// Whether `host` is this brand's camera, for an address added without
    /// a brand. Quick, and without credentials.
    async fn probe(&self, _host: &str) -> bool {
        false
    }

    /// Whether `host` may be this brand's camera when it sees no more than
    /// an open port (Xiongmai's DVRIP, which sends nothing before a login):
    /// asked only once every brand's [`Self::probe`] said no, so it never
    /// takes another brand's port. Without credentials.
    async fn guess(&self, _host: &str) -> bool {
        false
    }

    /// Where the camera's own ONVIF service answers with its local login
    /// (Tapo's Camera Account, ADR 0059) when the brand's own protocol
    /// needs a password the owner didn't give (the TP-Link one): `host`'s
    /// address with that port. `None`: the brand has no such second way.
    fn camera_account_onvif(&self, _host: &str) -> Option<String> {
        None
    }

    /// A brand added by signing in to the maker's cloud (Ring, ADR 0061)
    /// has no address: the host the hub keeps for the cameras of the
    /// account `username` signs in to, the same every time (it tells one
    /// account's cameras from another's). `None`: an address is needed.
    fn account_host(&self, _username: &str) -> Option<String> {
        None
    }

    /// A brand that finds its camera itself from what the owner typed when
    /// no address was given (a Matter setup code's discriminator, over mDNS
    /// on `lan`, ADR 0063): the address to add it at. `None`: it can't.
    async fn locate(&self, _options: &serde_json::Value, _lan: &[std::net::IpAddr]) -> Result<Option<String>, DriverError> {
        Ok(None)
    }

    /// First connection to a camera the user is adding: may switch on the
    /// camera's services, reads its details. A device with several cameras
    /// and no channel chosen answers [`DriverError::ChooseChannel`].
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError>;

    /// Logs in to `req.host` afresh with `req`'s login (never a session
    /// already open), reads what identifies the camera, and logs out: the
    /// hub's check that a new password or address works before it keeps it
    /// (`camstead_hub::admin`, ADR 0041).
    async fn check_login(&self, req: &ConnectRequest) -> Result<DriverInfo, DriverError> {
        let (driver, info) = self.connect(req).await?;
        driver.close().await;
        Ok(info)
    }

    /// Rebuild a driver for a camera added earlier, without contacting it.
    /// Cameras on the same device may share one connection to it.
    fn restore(&self, host: &str, username: &str, password: &str, extra: &serde_json::Value) -> Result<Arc<dyn CameraDriver>, DriverError>;

    /// Streams of this brand that aren't RTSP (ADR 0059): the media engine
    /// pulls links of each source's scheme through it (a camera's own
    /// [`CameraDriver::frame_source`] wins over it).
    fn frame_sources(&self) -> Vec<Arc<dyn crate::frames::FrameSource>> {
        Vec::new()
    }
}

/// The key under which the hub hands a driver the camera's cloud password
/// (the owner's password with the camera's maker, which the camera checks on
/// the home network: TP-Link's for Tapo, ADR 0059): in
/// [`ConnectRequest::options`] when it's added, and in `extra` for
/// [`DriverFactory::restore`]. It's sealed in the store like the camera's
/// password, never kept in `extra`: a driver never returns it in
/// [`DriverInfo::extra`], and the hub takes it out of anything it stores
/// ([`without_cloud_password`]).
pub const CLOUD_PASSWORD: &str = "cloudPassword";

/// `extra` with the cloud password in it, for [`DriverFactory::restore`].
pub fn with_cloud_password(extra: &serde_json::Value, password: Option<&str>) -> serde_json::Value {
    let mut extra = extra.clone();
    if let (Some(p), Some(o)) = (password.filter(|p| !p.is_empty()), extra.as_object_mut()) {
        o.insert(CLOUD_PASSWORD.into(), serde_json::Value::from(p));
    }
    extra
}

/// `extra` without a cloud password (what may be stored).
pub fn without_cloud_password(mut extra: serde_json::Value) -> serde_json::Value {
    if let Some(o) = extra.as_object_mut() {
        o.remove(CLOUD_PASSWORD);
    }
    extra
}

/// The cloud password the hub put in `options` or `extra`, if any.
pub fn cloud_password(value: &serde_json::Value) -> Option<&str> {
    value[CLOUD_PASSWORD].as_str().filter(|p| !p.is_empty())
}

/// A file on a camera's SD card. Times are the camera's local time.
#[derive(Debug, Clone, PartialEq)]
pub struct SdFile {
    /// The camera's own path, e.g. `Mp4Record/2026-10-08/RecS0A_….mp4`.
    pub name: String,
    pub start: chrono::NaiveDateTime,
    pub end: chrono::NaiveDateTime,
    pub size_bytes: u64,
    pub stream: StreamId,
    /// Recorded while daylight saving time was on.
    pub dst: bool,
}

/// A camera's clock: its local time now, and how much DST shifts it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraClock {
    pub local_now: chrono::NaiveDateTime,
    pub dst_offset_secs: i64,
    /// DST is on now (by the newest recording when the camera doesn't say).
    pub dst_now: bool,
}

/// A recording's bytes, streamed from the camera.
pub struct SdBody {
    pub total: u64,
    /// The inclusive range served, or the whole file.
    pub range: Option<(u64, u64)>,
    pub stream: BoxStream<'static, Result<bytes::Bytes, std::io::Error>>,
}

/// Where and when a camera uploads its own video (ADR 0034): over FTPS
/// (explicit TLS) to Camstead cloud's ingest, with the login the cloud gave.
#[derive(Clone, PartialEq, Eq)]
pub struct SelfUpload {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub stream: crate::api::StreamId,
    /// The hours of the camera's week it uploads all the time, Sunday 00:00
    /// first, in the camera's own clock (168; all of them for 24/7).
    pub continuous: Vec<bool>,
    /// Each event's video (motion, people, animals) too.
    pub events: bool,
    /// Files are cut at this size (MB): the ingest keeps whole files in
    /// memory.
    pub max_mb: u32,
}

impl std::fmt::Debug for SelfUpload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfUpload")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("stream", &self.stream)
            .field("events", &self.events)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloud_password_rides_along_but_is_never_kept() {
        let extra = serde_json::json!({ "child": "802A", "streamPort": 8800 });
        let with = with_cloud_password(&extra, Some("tp-link pw"));
        assert_eq!(cloud_password(&with), Some("tp-link pw"));
        assert_eq!(without_cloud_password(with), extra);
        assert_eq!(with_cloud_password(&extra, Some("")), extra, "an empty one isn't added");
        assert_eq!(with_cloud_password(&extra, None), extra);
        assert_eq!(cloud_password(&serde_json::json!({ "cloudPassword": "" })), None);
    }
}
