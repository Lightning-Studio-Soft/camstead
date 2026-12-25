//! Hub API v1 wire types (`contracts/hub-api.md`).
//!
//! Field names are `camelCase` on the wire. Optional fields serialize as
//! `null` unless the contract says they may be omitted.

use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// What a camera can do, its streams, PTZ and the light, the detection
// kinds and a device's channels: the driver protocol carries them too, so
// they are in the Apache-2.0 `camstead-driver-types`.
pub use camstead_driver_types::api::{
    Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, LightRequest, LightState, PtzCaps, PtzDirection, PtzRequest,
    StreamId, StreamInfo,
};

// ---------------------------------------------------------------- enums

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeKind {
    Home,
    Away,
}

impl ModeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ModeKind::Home => "home",
            ModeKind::Away => "away",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraStatus {
    Online,
    Offline,
    Connecting,
    AuthFailed,
    /// The camera is in privacy mode: reachable, but no video, snapshots or events.
    Privacy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Android,
    Ios,
    Web,
    Desktop,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Android => "android",
            Platform::Ios => "ios",
            Platform::Web => "web",
            Platform::Desktop => "desktop",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Platform::Android, Platform::Ios, Platform::Web, Platform::Desktop]
            .into_iter()
            .find(|p| p.as_str() == s)
    }
}

/// What a paired device may do (ADR 0009). A [`Scope`] narrows which
/// cameras it applies to; owners and admins always see every camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Everything, including roles and handing ownership to someone else.
    Owner,
    /// Cameras, groups, storage, automation, the activity log, and inviting
    /// or editing members, viewers and guests.
    Admin,
    /// Live view, history, PTZ, siren, light, privacy, talk, recording,
    /// Home/Away, keeping and trimming clips.
    Member,
    /// Live view and history only.
    Viewer,
    /// A viewer with an end date and, optionally, set hours.
    Guest,
}

impl Role {
    pub const ALL: [Role; 5] = [Role::Owner, Role::Admin, Role::Member, Role::Viewer, Role::Guest];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Member => "member",
            Role::Viewer => "viewer",
            Role::Guest => "guest",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// Owners and admins: cameras, groups, storage, automation, the activity
    /// log and people. They always see every camera.
    pub fn manages(self) -> bool {
        matches!(self, Role::Owner | Role::Admin)
    }

    /// Owners, admins and members: camera controls, Home/Away and clip edits.
    pub fn controls(self) -> bool {
        matches!(self, Role::Owner | Role::Admin | Role::Member)
    }

    /// Whether a device with this role may give `other` to someone (invite
    /// or edit): owners give any role but owner (that's a transfer), admins
    /// give member, viewer and guest.
    pub fn can_grant(self, other: Role) -> bool {
        match self {
            Role::Owner => other != Role::Owner,
            Role::Admin => matches!(other, Role::Member | Role::Viewer | Role::Guest),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushProvider {
    Fcm,
    Apns,
    Unifiedpush,
}

// ---------------------------------------------------------------- hub

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hub {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(with = "crate::time")]
    pub time: DateTime<Utc>,
    pub camera_count: u32,
    pub mode: ModeKind,
    pub public_key: String,
    /// `host:port` on the home network.
    #[serde(default)]
    pub lan_addresses: Vec<String>,
    /// `host:port` that work away from home through the owner's VPN
    /// (Tailscale, WireGuard, ZeroTier, or `--advertise`).
    #[serde(default)]
    pub vpn_addresses: Vec<String>,
    /// The rendezvous and push relay this hub uses (Camstead's or the owner's
    /// own); absent when the hub is LAN and VPN only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_url: Option<String>,
}

/// `GET /v1/hub/cloud` (owner): how the hub is reached away from home
/// (ADR 0014).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSettings {
    pub mode: CloudMode,
    /// The helper in use (Camstead's or the owner's own); absent when off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The owner has made a choice (a fresh hub stays home only until then).
    pub chosen: bool,
    /// Set on the hub (`--cloud-url`, `--no-cloud`, add-on option): the app
    /// can't change it.
    pub locked: bool,
    pub status: CloudStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudMode {
    /// Camstead's hosted helpers (mycamstead.com).
    Camstead,
    /// The owner's own helper (`url`).
    Custom,
    /// Home network (and VPN) only.
    Off,
}

impl CloudMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CloudMode::Camstead => "camstead",
            CloudMode::Custom => "custom",
            CloudMode::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudStatus {
    Off,
    Connecting,
    Online,
}

/// `PUT /v1/hub/cloud` (owner).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudRequest {
    pub mode: CloudMode,
    /// Required for `custom`: the helper's base URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// `GET /v1/ice`: the ICE servers a phone uses for live video away from home.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IceConfig {
    pub ice_servers: Vec<IceServer>,
    /// When the TURN credentials stop working; ask again before then.
    #[serde(with = "crate::time")]
    pub expires_at: DateTime<Utc>,
    /// The home's free relay allowance on Camstead cloud (ADR 0015); absent
    /// when Camstead's relay isn't in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<RelayStatus>,
}

/// Where a home stands with Camstead's relay this month (`relay.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayStatus {
    pub state: RelayState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::time::option")]
    pub resets_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RelayState {
    Ok,
    /// 80 % of the allowance used.
    Warning,
    /// Allowance used: live video and video downloads over the relay wait
    /// until `resetsAt`; controls keep working.
    Limited,
    /// Free relay paused for everyone (the monthly budget) until `resetsAt`.
    Paused,
    /// No relay provider is set up.
    Unavailable,
}

impl RelayState {
    /// Live video and video downloads over a TURN relay wait.
    pub fn blocks_video(self) -> bool {
        matches!(self, RelayState::Limited | RelayState::Paused)
    }
}

/// `POST /v1/relay/ice` (cloud API, hub-signed; `relay.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayIceRequest {
    pub device_id: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IceServer {
    /// `stun:host:port` or `turn:host:port?transport=udp|tcp`.
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

impl std::fmt::Debug for IceServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IceServer")
            .field("urls", &self.urls)
            .field("username", &self.username)
            .field("credential", &self.credential.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubPatch {
    pub name: Option<String>,
}

// ---------------------------------------------------------------- pairing

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    pub code: String,
    pub device_name: String,
    pub platform: Platform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    // ---- access requests (2026-10-26, ADR 0107)
    /// The access requests this app understands (1). With a console code
    /// on a hub that has an owner, it asks for approval (`202
    /// PairRequested`); an app without it gets `403 approval_needed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<u32>,
    /// With `requests`: lowercase hex SHA-256 of a token the app made
    /// itself, its device token once approved (the token never travels).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_hash: Option<String>,
}

/// `202` from `POST /v1/pair` (ADR 0107): an owner or admin approves or
/// denies; the app waits with `GET /v1/pair/requests/{requestId}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequested {
    pub request_id: String,
    #[serde(with = "crate::time")]
    pub expires_at: DateTime<Utc>,
    pub hub: Hub,
}

/// Where an access request stands (ADR 0107).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PairRequestState {
    Pending,
    Approved,
    Denied,
    Expired,
    /// The asking phone gave up (`DELETE`); only owners and admins hear it.
    Cancelled,
}

impl PairRequestState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => Self::Pending,
            "approved" => Self::Approved,
            "denied" => Self::Denied,
            "expired" => Self::Expired,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }
}

/// `GET /v1/pair/requests/{id}` (the asking phone, with its own token).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequestStatus {
    pub state: PairRequestState,
    /// Approved: the role it was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Approved: its device id (its token is now its device token).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

/// A pending access request, as owners and admins see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequestInfo {
    pub id: String,
    pub device_name: String,
    pub platform: Platform,
    #[serde(with = "crate::time")]
    pub requested_at: DateTime<Utc>,
    #[serde(with = "crate::time")]
    pub expires_at: DateTime<Utc>,
    /// Asked through the rendezvous, away from the home network (left out
    /// when not).
    #[serde(default, skip_serializing_if = "is_false")]
    pub away: bool,
}

/// `GET /v1/pair/requests` (owner, admin): pending requests, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairRequestList {
    pub requests: Vec<PairRequestInfo>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResponse {
    pub device_id: String,
    pub token: String,
    pub role: Role,
    pub hub: Hub,
}

impl fmt::Debug for PairResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairResponse")
            .field("device_id", &self.device_id)
            .field("token", &"<redacted>")
            .field("role", &self.role)
            .field("hub", &self.hub)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCode {
    pub uri: String,
    #[serde(with = "crate::time")]
    pub expires_at: DateTime<Utc>,
}

// ---------------------------------------------------------------- cameras

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Camera {
    pub id: String,
    pub name: String,
    pub brand: String,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub host: String,
    pub status: CameraStatus,
    pub capabilities: Capabilities,
    pub streams: Vec<StreamInfo>,
    pub activity: BTreeMap<Detection, bool>,
    #[serde(with = "crate::time::option")]
    pub last_event_at: Option<DateTime<Utc>>,
    /// The hub lost the camera's password (Phone only, after the key that
    /// sealed it was lost; ADR 0044) and doesn't log in until it's given
    /// again (`PUT /v1/cameras/{id}/password`). Its status is `auth_failed`.
    /// Omitted when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_password: bool,
    /// An `rtsps://` camera shows another certificate than the one the hub
    /// pinned when it was added (ADR 0055): its video is refused until the
    /// owner accepts the new one (`POST /v1/cameras/{id}/certificate`).
    /// Omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_changed: Option<CertificateChange>,
    /// Its video comes only through its maker's cloud
    /// (`capabilities.cloud_video`, ADR 0061): whether the owner let it.
    /// Omitted for every other camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_video: Option<CloudVideo>,
    /// The hub's privacy zones (ADR 0112), when on: areas the app draws
    /// black over this camera's video. The video itself still holds them.
    /// Omitted when off or none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub privacy_zones: Vec<crate::detection::MaskArea>,
}

/// Video through the maker's cloud, per camera (ADR 0061). Off until the
/// owner says so: no video is fetched from the maker's servers before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudVideo {
    /// Never answered: the app asks the first time the owner opens its
    /// live view.
    Ask,
    On,
    /// "Not now": off, and not asked again (the camera's settings have
    /// the switch).
    Off,
}

impl CloudVideo {
    pub fn is_on(self) -> bool {
        self == Self::On
    }
}

/// `PUT /v1/cameras/{id}/cloud-video` (owner, admin; ADR 0061).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudVideoRequest {
    pub on: bool,
}

/// A camera's TLS certificate, changed (ADR 0055): SHA-256s as hex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateChange {
    /// The one the hub trusts.
    pub pinned: String,
    /// The one the camera shows now.
    pub offered: String,
}

/// `PUT /v1/cameras/{id}/password` (ADR 0044): the camera's password given
/// again; `cloudPassword` too for a camera kept with one (Tapo's TP-Link
/// password, ADR 0059), where an empty `password` keeps the camera's own
/// login (its Camera Account) as it is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraPasswordRequest {
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_password: Option<String>,
    /// The code a maker's login sent: Ring's, when the owner signs in again
    /// after `409 maker_code_needed` (ADR 0061).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker_code: Option<String>,
    /// Google Nest's sign-in again (ADR 0064): with an empty `password`, the
    /// hub keeps the camera's client and asks for Google's consent
    /// (`409 maker_consent_needed`); `code` then carries what it ended on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthSignIn>,
    /// The developer API key the owner made on the maker's console, with
    /// its id, for a sign-in again (Wyze's, ADR 0070).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker_key: Option<MakerApiKey>,
}

/// A developer API key the owner made on the maker's own console, and its
/// id (Wyze's, from developer-api-console.wyze.com, ADR 0070): sent only
/// to the maker's sign-in, with the account's email and password. Used
/// once, never stored or logged.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MakerApiKey {
    pub key_id: String,
    pub api_key: String,
}

impl fmt::Debug for MakerApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MakerApiKey").field("key_id", &self.key_id).finish_non_exhaustive()
    }
}

/// Google Nest's sign-in (ADR 0064): the owner's own OAuth client (its
/// secret is the request's `password`), where the events come from, and
/// what Google's consent page sent the browser to.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OAuthSignIn {
    /// The OAuth client's id (`….apps.googleusercontent.com`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// The Pub/Sub subscription the events come on
    /// (`projects/{cloud project}/subscriptions/{name}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<String>,
    /// The address the browser ended on after the consent page (or the
    /// code alone). Used once, never stored or logged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl fmt::Debug for OAuthSignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthSignIn")
            .field("client_id", &self.client_id)
            .field("subscription", &self.subscription)
            .field("code", &self.code.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl fmt::Debug for CameraPasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CameraPasswordRequest").finish_non_exhaustive()
    }
}

/// `POST /v1/cameras/{id}/certificate` (owner, ADR 0055): the certificate
/// the owner accepts, the `offered` one they were shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateAccept {
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraList {
    pub cameras: Vec<Camera>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCameraRequest {
    pub host: String,
    pub username: String,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `reolink` (default) or `rtsp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_url: Option<String>,
    /// One camera of a Reolink NVR or Home Hub (0-based, as the device
    /// numbers them). Without it, adding such a device answers
    /// `choose_channel` with its [`DeviceChannels`]. With [`Self::preset`],
    /// a recorder's channel as its own screens number it (from 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    /// Take over a camera another home claims, after a factory reset
    /// (`contracts/homes.md` §3): the camera must accept its factory login.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub take_over: bool,
    /// A brand preset from `GET /v1/catalog` (ADR 0052): the hub fills the
    /// preset's stream addresses for `host`, tries them, and adds the camera
    /// with ONVIF where the preset says it answers, else as an RTSP camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The owner's password with the camera's maker, which the camera checks
    /// on the home network (TP-Link's, for a Tapo preset with
    /// `cloudPassword`, ADR 0059). Stored sealed like the camera's password,
    /// never sent anywhere but the camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_password: Option<String>,
    /// The owner turned on "Uses the maker's servers to connect" (ADR
    /// 0060): a camera whose keys come from its maker's cloud is refused
    /// without it (`maker_cloud_off`). `username`/`password` are then the
    /// maker account's login.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub maker_cloud: bool,
    /// The code the maker's login sent, after `maker_code_needed` (also
    /// Ring's two-step code when signing in, ADR 0061).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker_code: Option<String>,
    /// The maker account's country, two letters (eufy routes accounts by
    /// it; the app sends the phone's region). `US` when it's left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// A Matter camera's setup code (ADR 0063): the 11- or 21-digit manual
    /// code or the QR code's `MT:` text, as the camera's other app shows it
    /// when it shares the camera. Never stored or logged. Without a `host`,
    /// the hub looks for the camera by the code over mDNS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matter_code: Option<String>,
    /// Google Nest's sign-in (ADR 0064): `username` is the Device Access
    /// project id, `password` the OAuth client's secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthSignIn>,
    /// Wyze's sign-in (ADR 0070): the developer API key and its id the
    /// owner made on Wyze's console, beside the account's email
    /// (`username`) and password. Never stored or logged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker_key: Option<MakerApiKey>,
    /// A camera moving from the hub inside the app ("Move to a hub", ADR
    /// 0018): what that hub knew of it. The hub keeps the camera from it
    /// without connecting first (that hub checked it when it added it) and
    /// connects afterwards, as after a restart. Sent only by the move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<MovedCamera>,
}

impl fmt::Debug for AddCameraRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AddCameraRequest")
            .field("host", &self.host)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("name", &self.name)
            .field("brand", &self.brand)
            .field("main_url", &self.main_url)
            .field("sub_url", &self.sub_url)
            .field("channel", &self.channel)
            .field("take_over", &self.take_over)
            .field("preset", &self.preset)
            .field("cloud_password", &self.cloud_password.as_ref().map(|_| "<redacted>"))
            .field("maker_cloud", &self.maker_cloud)
            .field("maker_code", &self.maker_code.as_ref().map(|_| "<redacted>"))
            .field("country", &self.country)
            .field("matter_code", &self.matter_code.as_ref().map(|_| "<redacted>"))
            .field("oauth", &self.oauth)
            .field("maker_key", &self.maker_key)
            .field("moved", &self.moved.as_ref().map(|m| &m.id))
            .finish()
    }
}

/// [`AddCameraRequest::moved`]: a camera leaving the hub inside the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedCamera {
    /// Its id on the hub it leaves: the app removes it there once it moved.
    pub id: String,
    /// What that hub stored of it (model, streams, capabilities, the
    /// driver's details; never a password): the new hub keeps the camera
    /// from it.
    pub info: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraPatch {
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredDevice {
    pub host: String,
    pub brand: String,
    pub name: Option<String>,
    pub model: Option<String>,
    pub added: bool,
    /// The brand preset it looks like (ADR 0052): what the hub heard from it
    /// (its maker's discovery reply, web server, open ports, MAC prefix).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// That preset's brand, to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand_name: Option<String>,
    /// The device's own id from its discovery (a HomeKit accessory's
    /// pairing id, ADR 0062): sent back as the login's user name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// A HomeKit accessory with a controller already (Apple Home): it must
    /// be removed from there before the hub can pair with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryResponse {
    pub devices: Vec<DiscoveredDevice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SirenRequest {
    pub on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrivacyRequest {
    pub on: bool,
}

// ---------------------------------------------------------------- live

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveOffer {
    pub stream: StreamId,
    pub sdp: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveAnswer {
    pub session_id: String,
    pub sdp: String,
    /// The stream the hub serves: the one asked for, or another the phone
    /// can play when it can't play that one (an H.265 stream and an offer
    /// without H.265, ADR 0049). Left out by older hubs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamId>,
    /// Its video codec, `h264` or `h265`. Left out by older hubs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
}

// ---------------------------------------------------------------- events

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub camera_id: String,
    pub kind: Detection,
    #[serde(with = "crate::time")]
    pub started_at: DateTime<Utc>,
    #[serde(with = "crate::time::option")]
    pub ended_at: Option<DateTime<Utc>>,
    pub has_snapshot: bool,
    #[serde(default)]
    pub has_clip: bool,
    #[serde(default)]
    pub clip_id: Option<String>,
    /// What the hub's local AI found in its picture (ADR 0113); absent
    /// until it looked, or with the AI off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<EventAi>,
}

/// What the hub's local AI found in an event's picture (ADR 0113).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventAi {
    /// The hub, not the camera, raised this event (the camera didn't say
    /// this kind).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_hub: bool,
    /// The most specific words for what was seen ("dog", "truck"), most
    /// sure first.
    #[serde(default)]
    pub labels: Vec<String>,
    /// Where (ADR 0112's boxes).
    #[serde(default)]
    pub boxes: Vec<crate::hub_zones::Position>,
    /// One line about the picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventPage {
    pub events: Vec<Event>,
    pub next_before: Option<String>,
}

// ---------------------------------------------------------------- cloud alerts

/// Alerts through Camstead cloud (`GET`/`PUT /v1/alerts/cloud`, ADR 0018):
/// for the hub inside the app, which runs only while the app does. Each
/// camera posts its own alerts to the cloud, which pushes them to the phones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAlerts {
    pub enabled: bool,
    pub cameras: Vec<CloudAlertCamera>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAlertCamera {
    pub camera_id: String,
    pub state: CloudAlertState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloudAlertState {
    /// The camera posts its alerts (Away mode).
    Armed,
    /// Set up, quiet at home (alerts follow Away mode, as the hub's own).
    Home,
    /// No phone can receive them yet (none registered for push).
    NoPhone,
    /// The camera can't post alerts by itself.
    Unsupported,
    /// The camera or the cloud didn't take it; tried again later.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAlertsRequest {
    pub enabled: bool,
}

// ---------------------------------------------------------------- mode

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mode {
    pub mode: ModeKind,
    #[serde(with = "crate::time")]
    pub since: DateTime<Utc>,
    pub changed_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModeRequest {
    pub mode: ModeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

/// `mode` from `start` to `end` (local `HH:MM` in the automation's time zone)
/// on `days`, the days it starts. An end at or before the start runs past
/// midnight into the next day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRule {
    pub days: Vec<Weekday>,
    pub start: String,
    pub end: String,
    pub mode: ModeKind,
}

/// `GET`/`PUT /v1/mode/automation`: when the hub switches Home/Away by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeAutomation {
    /// Away when every phone that shares its presence has left, Home when one is back.
    pub presence: bool,
    pub schedule: Vec<ScheduleRule>,
    /// IANA name, e.g. `America/New_York`.
    pub time_zone: String,
}

impl Default for ModeAutomation {
    fn default() -> Self {
        Self {
            presence: false,
            schedule: Vec::new(),
            time_zone: "UTC".into(),
        }
    }
}

/// `PUT /v1/devices/current/presence`: this phone is at home (on the home
/// network) or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceRequest {
    pub home: bool,
}

/// A device's last presence report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicePresence {
    pub home: bool,
    #[serde(with = "crate::time")]
    pub at: DateTime<Utc>,
}

// ---------------------------------------------------------------- devices

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub role: Role,
    #[serde(with = "crate::time")]
    pub paired_at: DateTime<Utc>,
    #[serde(with = "crate::time::option")]
    pub last_seen_at: Option<DateTime<Utc>>,
    pub current: bool,
    /// Only for devices that share their presence for Home/Away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<DevicePresence>,
    /// Which cameras the role applies to; always everything for owners and
    /// admins.
    #[serde(default = "Scope::everything")]
    pub scope: Scope,
    /// Guests only: the end date and set hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest: Option<GuestAccess>,
    #[serde(default)]
    pub access: Access,
    /// With `access: outsideHours`, when access next starts.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::time::option")]
    pub access_from: Option<DateTime<Utc>>,
    // ---- share device v2 (2026-10-17, ADR 0042)
    /// Live view and history (left out when both are allowed, which owners
    /// and admins always are).
    #[serde(default, skip_serializing_if = "Permissions::is_full")]
    pub permissions: Permissions,
    /// The cameras it watches live right now (left out when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watching: Vec<String>,
    // ---- per-camera permissions (2026-10-18, ADR 0046)
    /// Cameras whose live view or history differ from `permissions` (left
    /// out when none; owners and admins have none).
    #[serde(default, skip_serializing_if = "CameraPermissions::is_empty")]
    pub camera_permissions: CameraPermissions,
}

/// Live view and history per camera (ADR 0046): camera id → what a device
/// may do with that camera. A camera without an entry follows the device's
/// `permissions`, so a camera added later gets those. Each entry has at
/// least one on; one that says what `permissions` says is left out.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CameraPermissions(pub BTreeMap<String, Permissions>);

impl CameraPermissions {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What applies to `camera`: its entry, else `default`.
    pub fn on(&self, camera: &str, default: Permissions) -> Permissions {
        self.0.get(camera).copied().unwrap_or(default)
    }

    /// Why it can't be saved (`Ok` when it can).
    pub fn validate(&self) -> Result<(), String> {
        match self.0.iter().find(|(_, p)| p.validate().is_err()) {
            Some((camera, _)) => Err(format!("camera {camera}: allow live view, history or both")),
            None => Ok(()),
        }
    }

    /// Without the entries that say what `default` says, or name a camera
    /// `keep` refuses (outside the scope, removed).
    pub fn normalized(mut self, default: Permissions, keep: impl Fn(&str) -> bool) -> Self {
        self.0.retain(|camera, p| *p != default && keep(camera));
        self
    }
}

/// What a device may do with the cameras in its scope (ADR 0042): watch
/// them live (live view, their picture now, pan and tilt, talk, manual
/// recording) and look back (events, clips, the card, the timeline, cloud
/// clips, exports, alerts). Owners and admins always have both; at least
/// one is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    #[serde(default = "yes")]
    pub live: bool,
    #[serde(default = "yes")]
    pub history: bool,
}

impl Permissions {
    pub const FULL: Self = Self { live: true, history: true };

    pub fn is_full(&self) -> bool {
        *self == Self::FULL
    }

    /// Why it can't be saved (`Ok` when it can).
    pub fn validate(&self) -> Result<(), String> {
        if self.live || self.history {
            Ok(())
        } else {
            Err("allow live view, history or both".into())
        }
    }
}

impl Default for Permissions {
    fn default() -> Self {
        Self::FULL
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceList {
    pub devices: Vec<Device>,
}

/// Which cameras a device's role applies to (ADR 0009): every camera, or
/// some groups (including cameras added to them later) plus some cameras.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub all: bool,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub cameras: Vec<String>,
}

impl Scope {
    pub fn everything() -> Self {
        Self {
            all: true,
            groups: Vec::new(),
            cameras: Vec::new(),
        }
    }

    /// `all: true` drops the lists; otherwise duplicates go, order stays.
    pub fn normalized(mut self) -> Self {
        if self.all {
            return Self::everything();
        }
        let mut seen = std::collections::HashSet::new();
        self.groups.retain(|g| seen.insert(g.clone()));
        seen.clear();
        self.cameras.retain(|c| seen.insert(c.clone()));
        self
    }
}

impl Default for Scope {
    fn default() -> Self {
        Self::everything()
    }
}

/// When a guest may use the hub: until `until`, and only during `hours`
/// when set (a dog walker on weekdays 9–5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestAccess {
    #[serde(with = "crate::time")]
    pub until: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<GuestHours>,
}

/// Local `HH:MM` from `start` to `end` on `days` (the days it starts) in
/// `timeZone` (IANA). An end at or before the start runs past midnight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestHours {
    pub days: Vec<Weekday>,
    pub start: String,
    pub end: String,
    pub time_zone: String,
}

/// Whether a device can use its cameras right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    #[default]
    Active,
    /// A guest outside their set hours.
    OutsideHours,
}

/// `PATCH /v1/devices/{id}`: change someone's role, scope or guest access.
/// Absent fields stay as they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceAccessPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest: Option<GuestAccess>,
    /// Live view and history (ignored for owners and admins; ADR 0042).
    /// Without `cameraPermissions` it applies to every camera, as older
    /// apps mean it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Permissions>,
    /// Per camera (ADR 0046): replaces every camera's entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_permissions: Option<CameraPermissions>,
}

/// `POST /v1/invites`: a one-time pairing link that gives a role and a scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteRequest {
    pub role: Role,
    #[serde(default)]
    pub scope: Scope,
    /// Required for guests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest: Option<GuestAccess>,
    /// 10 to 10080 (7 days); 1440 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_minutes: Option<u32>,
    /// Live view and history (both when absent; ignored for admins; ADR 0042).
    #[serde(default, skip_serializing_if = "Permissions::is_full")]
    pub permissions: Permissions,
    /// Per camera (ADR 0046): cameras that differ from `permissions`.
    #[serde(default, skip_serializing_if = "CameraPermissions::is_empty")]
    pub camera_permissions: CameraPermissions,
}

// ---------------------------------------------------------------- groups

/// A named set of cameras, shown as a section of the grid (ADR 0009). A
/// camera can be in several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    pub camera_ids: Vec<String>,
}

/// In the owner's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupList {
    pub groups: Vec<Group>,
}

/// `POST /v1/groups` and `PUT /v1/groups/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRequest {
    pub name: String,
    #[serde(default)]
    pub camera_ids: Vec<String>,
}

/// `PUT /v1/groups/order`: every group id, in the new order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupOrder {
    pub ids: Vec<String>,
}

/// What a device hears about (`GET`/`PUT /v1/devices/current/notifications`).
/// The rules (defaults, the older lists, quiet hours, snoozes) are in
/// [`crate::notify`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettings {
    /// Which kinds alert, by camera id, at Home and in Away (ADR 0019,
    /// 2026-12-13). The hub's answer names every camera the device sees
    /// with every kind it can report; what's stored, only what differs from
    /// the defaults ([`crate::notify::default_on`]). `None`: an app or a
    /// stored row from before it, which the lists below speak for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cameras: Option<BTreeMap<String, CameraAlerts>>,
    /// For older apps, as the next three: kinds this device doesn't hear
    /// about. The answer has the closest to `cameras` they can say.
    #[serde(default)]
    pub muted_kinds: Vec<Detection>,
    /// Cameras this device doesn't hear about (a camera's "Off").
    #[serde(default)]
    pub muted_cameras: Vec<String>,
    /// Cameras this device hears about in Home mode too (a camera's "Home
    /// and Away"; ADR 0019, 2026-12-09).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub home_cameras: Vec<String>,
    /// Kinds muted on one camera only, on top of [`Self::muted_kinds`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub camera_muted_kinds: BTreeMap<String, Vec<Detection>>,
    /// No alerts then (the device's own days, times and time zone). Events
    /// are still kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<QuietHours>,
    /// A picture with each alert, sealed and left with the hub's helper for
    /// an hour (ADR 0019). Off: text only, and nothing leaves the hub.
    #[serde(default = "crate::api::yes")]
    pub pictures: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            cameras: None,
            muted_kinds: Vec::new(),
            muted_cameras: Vec::new(),
            home_cameras: Vec::new(),
            camera_muted_kinds: BTreeMap::new(),
            quiet_hours: None,
            pictures: true,
        }
    }
}

/// One camera's alerts on one device: a switch per kind and mode.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraAlerts {
    /// What alerts while the home is in Home mode (or no mode is known).
    #[serde(default)]
    pub home: BTreeMap<Detection, bool>,
    /// What alerts in Away mode.
    #[serde(default)]
    pub away: BTreeMap<Detection, bool>,
    /// Nothing but doorbell rings until then. Left out when not snoozed.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::time::option")]
    pub snoozed_until: Option<DateTime<Utc>>,
}

/// `POST /v1/devices/current/notifications/snooze`: one camera, from now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnoozeRequest {
    pub camera_id: String,
    /// 1 to 10080 (7 days); 0 ends it.
    pub minutes: u32,
}

pub(crate) fn yes() -> bool {
    true
}

/// The same shape as a guest's hours: when alerts pause.
pub type QuietHours = GuestHours;

/// `PUT /v1/devices/current/push`. For `fcm` the token is the FCM token and
/// pushes go through the helper's relay; for `unifiedpush` it is the
/// distributor's endpoint URL, and the hub sends Web Push (RFC 8291) there
/// itself, encrypted to [`WebPushKeys`].
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRegistration {
    pub provider: Option<PushProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_push: Option<WebPushKeys>,
}

/// Tokens and endpoints are capabilities: never in logs.
impl std::fmt::Debug for PushRegistration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushRegistration")
            .field("provider", &self.provider)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("public_key", &self.public_key)
            .field("web_push", &self.web_push.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// The phone's Web Push keys (RFC 8291), base64url: the P-256 public key
/// (65 bytes, uncompressed) and the 16-byte authentication secret.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebPushKeys {
    pub p256dh: String,
    pub auth: String,
}

// ---------------------------------------------------------------- websocket

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum WsMessage {
    Camera {
        camera: Box<Camera>,
    },
    Event {
        event: Event,
        /// This device may show it as an alert (ADR 0109): true only on the
        /// update that announces a new event, and only where a push would
        /// go. The hub's broadcast marks the new events that may alert
        /// (its Home and Away); each device's view decides for itself
        /// (`camstead-hub`'s `access::Grant::alert`). Absent from older
        /// hubs: false.
        #[serde(default)]
        notify: bool,
    },
    Mode {
        mode: Mode,
    },
    Clip {
        clip: Clip,
    },
    ClipDeleted {
        clip_id: String,
        /// So scoped devices only hear about their cameras' clips.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        camera_id: Option<String>,
    },
    /// The groups changed (as `GET /v1/groups` answers for this device).
    Groups {
        groups: Vec<Group>,
    },
    /// This device's role, scope or guest access changed: refetch cameras.
    Access {
        device: Box<Device>,
    },
    /// A doorbell rang (a `visitor` event that rings, ADR 0023): the app
    /// shows its ring sheet. Only to devices that hear about it (their
    /// notification settings); `quiet` in their quiet hours.
    Ring {
        event: Event,
        camera_name: String,
        quiet: bool,
        /// This device may show it as an alert (ADR 0109), without a sound
        /// when `quiet`. Absent from older hubs: false.
        #[serde(default)]
        notify: bool,
    },
    /// A manual recording ended on its own (2026-10-17); its final `clip`
    /// message follows.
    RecordingStopped {
        camera_id: String,
        clip_id: String,
        reason: RecordingStopReason,
    },
    // ---- access requests (2026-10-26, ADR 0107): owners and admins only.
    /// Someone scanned the hub's code and asks to join.
    PairRequest {
        request: PairRequestInfo,
    },
    /// A request was approved, denied, cancelled or expired.
    PairRequestClosed {
        request_id: String,
        state: PairRequestState,
    },
    Ping,
}

// ---------------------------------------------------------------- errors

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
    /// `choose_channel`: the device's cameras, to choose from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<Box<DeviceChannels>>,
    /// `claimed`: another home claims the camera (`contracts/homes.md` §3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim: Option<ClaimDetail>,
    /// What other codes carry (`needs_key`: `{ "keyId" }`, ADR 0035).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

/// `error.claim`: the ticket to ask the camera's owner to join.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimDetail {
    /// An `ask+jwt` from Camstead cloud (`POST /v1/me/join-requests`).
    pub ask: String,
}

impl fmt::Debug for ClaimDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaimDetail").field("ask", &"<redacted>").finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

// ---------------------------------------------------------------- homes

/// `GET /v1/hub/account` (owner): the Camstead account the hub is linked to
/// (`contracts/homes.md` §1, §7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountLink {
    pub linked: bool,
    /// The account's email, masked (`s***@example.com`).
    pub email: Option<String>,
    #[serde(with = "crate::time::option")]
    pub linked_at: Option<DateTime<Utc>>,
    /// False when the hub can't reach Camstead cloud (`--no-cloud`).
    pub available: bool,
}

/// `GET /v1/me/account` (any paired phone): whose phone the caller is
/// (`contracts/homes.md` §1a, ADR 0126).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MyAccount {
    /// The hub has an owner account; without one it takes nobody's.
    pub linked: bool,
    /// The account this phone gave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// `PUT /v1/hub/account`: a link ticket from `POST /v1/homes/link-tickets`;
/// `PUT /v1/me/account`: a member ticket from `POST /v1/homes/member-tickets`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkAccountRequest {
    pub ticket: String,
}

impl fmt::Debug for LinkAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkAccountRequest").field("ticket", &"<redacted>").finish()
    }
}

/// `POST /v1/rejoin`: rejoin from the home network with a token
/// from Camstead cloud (`contracts/homes.md` §2).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RejoinRequest {
    pub token: String,
    pub device_name: String,
    pub platform: Platform,
    /// The phone's new Ed25519 pairing key (the token's `dpk`).
    pub public_key: String,
}

impl fmt::Debug for RejoinRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RejoinRequest")
            .field("token", &"<redacted>")
            .field("device_name", &self.device_name)
            .field("platform", &self.platform)
            .finish_non_exhaustive()
    }
}

fn viewer() -> Role {
    Role::Viewer
}

/// `POST /v1/join-requests/{id}/approve`: the role the invite gives
/// (`viewer` or `member`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JoinApproval {
    #[serde(default = "viewer")]
    pub role: Role,
}

/// `GET /v1/hub/backup` (owner): encrypted backups to Camstead cloud
/// (`contracts/homes.md` §4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSettings {
    pub enabled: bool,
    /// Which recovery code the backups need (`keyId`).
    pub key_id: Option<String>,
    #[serde(with = "crate::time::option")]
    pub last_at: Option<DateTime<Utc>>,
    /// `plan_required`, `not_linked`, `too_large` or `cloud_unreachable`.
    pub last_error: Option<String>,
    /// False when the hub can't reach Camstead cloud (`--no-cloud`).
    pub available: bool,
}

/// `PUT /v1/hub/backup`: `key` is the hub's backup key (base64url, 32
/// bytes), derived on the phone from the account's recovery code.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupRequest {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl fmt::Debug for BackupRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackupRequest")
            .field("enabled", &self.enabled)
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// `POST /v1/hub/restore`: a sealed backup of `hub_id` and its key.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRequest {
    pub hub_id: String,
    pub sealed: String,
    pub key: String,
}

impl fmt::Debug for RestoreRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestoreRequest")
            .field("hub_id", &self.hub_id)
            .field("sealed", &format_args!("{} chars", self.sealed.len()))
            .field("key", &"<redacted>")
            .finish()
    }
}

/// The calling phone's pairing with the restored hub (which restarts with
/// the backup's identity).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResponse {
    pub device_id: String,
    pub token: String,
    pub role: Role,
    pub hub: Hub,
    /// The restored certificate's fingerprint, to pin.
    pub cert_fingerprint: String,
}

impl fmt::Debug for RestoreResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestoreResponse")
            .field("device_id", &self.device_id)
            .field("token", &"<redacted>")
            .field("role", &self.role)
            .field("hub", &self.hub)
            .field("cert_fingerprint", &self.cert_fingerprint)
            .finish()
    }
}

/// `GET /v1/hub/history` (owner, admin): the key and stream of the hub's
/// cloud alert history (`contracts/homes.md` §6).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryAccess {
    /// The history key `H`, base64url (32 bytes).
    pub key: String,
    pub stream: String,
    pub days: u32,
    /// The hub is linked and uploads its alerts.
    pub enabled: bool,
}

impl fmt::Debug for HistoryAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryAccess")
            .field("key", &"<redacted>")
            .field("stream", &self.stream)
            .field("days", &self.days)
            .field("enabled", &self.enabled)
            .finish()
    }
}

// ---------------------------------------------------------------- clips

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub camera_id: String,
    #[serde(with = "crate::time")]
    pub started_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub kinds: Vec<Detection>,
    pub kept: bool,
    pub title: Option<String>,
    pub recording: bool,
    /// Video is being written right now (only while `recording`). A manual
    /// recording starts without it: it waits for the stream's next
    /// keyframe, then `startedAt` moves to that frame. It turns false
    /// again while the camera sends no video.
    #[serde(default)]
    pub capturing: bool,
    /// Recorded with Record (`POST /v1/cameras/{id}/recording`), not for an
    /// event.
    #[serde(default)]
    pub manual: bool,
    pub has_thumbnail: bool,
    #[serde(with = "crate::time::option")]
    pub expires_at: Option<DateTime<Utc>>,
    /// A minute of continuous video (recording to the hub, ADR 0036), not
    /// an event clip; left out when false. History lists these only once
    /// saved; the timeline shows them (`crate::timeline`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub continuous: bool,
    /// A time lapse (ADR 0039): one keyframe an interval, played at its own
    /// rate; kept, listed in History, left out of the timeline. Written
    /// only when true.
    #[serde(default, skip_serializing_if = "is_false")]
    pub timelapse: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipPage {
    pub clips: Vec<Clip>,
    pub next_before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrimRequest {
    pub start_ms: u64,
    pub end_ms: u64,
    pub save_as_new: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    pub clip_count: u64,
    pub clip_bytes: u64,
    pub kept_count: u64,
    pub kept_bytes: u64,
    pub retention_days: u32,
    pub disk_free_bytes: u64,
    pub disk_total_bytes: u64,
    /// New clips wait: the disk is past its "keep free" limit and the owner
    /// chose to stop recording, or below the hard floor (`disk.rs`).
    #[serde(default)]
    pub recording_paused: bool,
    /// Continuous video (recording to the hub, ADR 0036), not counted in
    /// `clipCount`/`clipBytes`; left out when there is none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub continuous_count: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub continuous_bytes: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}
/// A recording on a camera's SD card (`GET /v1/cameras/{id}/recordings`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    /// Opaque; plays at `GET /v1/cameras/{cameraId}/recordings/{id}`.
    pub id: String,
    #[serde(with = "crate::time")]
    pub start: DateTime<Utc>,
    #[serde(with = "crate::time")]
    pub end: DateTime<Utc>,
    pub size_bytes: u64,
    pub stream: StreamId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingList {
    pub recordings: Vec<Recording>,
}

/// Days of a month (camera-local) with recordings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingDays {
    pub days: Vec<u32>,
}

/// What happened, in the hub's activity log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuditAction {
    /// `detail`: the role.
    Paired,
    DeviceRemoved,
    /// `detail`: the role it gives.
    InviteCreated,
    HubRenamed,
    /// `detail`: `home` | `away`.
    Mode,
    AutomationSaved,
    CameraAdded,
    CameraRenamed,
    CameraRemoved,
    /// `detail`: the settings section.
    CameraSettings,
    /// `detail`: `on` | `off` (also for light and siren).
    Privacy,
    Light,
    Siren,
    /// Opened live video; `detail`: `main` | `sub`.
    Watched,
    Talked,
    RecordingStarted,
    RecordingStopped,
    EventDeleted,
    ClipDeleted,
    StorageSaved,
    /// How the hub is reached away from home; `detail`: `camstead` | `custom` | `off`.
    CloudChanged,
    /// Someone's role changed; `subject` is the device, `detail` the new role.
    RoleChanged,
    /// Which cameras someone sees changed; `detail`: `all` | `some`.
    AccessChanged,
    /// `subject` is the group (its name at the time).
    GroupCreated,
    /// Renamed or its cameras changed.
    GroupChanged,
    GroupDeleted,
    /// Linked to a Camstead account; `detail`: its masked email.
    AccountLinked,
    AccountUnlinked,
    /// Rejoined from the home network with the linked account; `detail`: the role.
    Rejoined,
    /// Restored from a backup; `detail`: the backup's date.
    Restored,
    /// A request to join was approved; `subject` is the camera, `detail` the role.
    JoinApproved,
    /// The hub's own email settings were saved (`/v1/hub/email`); `detail`: `on` | `off`.
    EmailSaved,
    /// An automation was made, changed, switched or deleted (ADR 0038);
    /// `subject` is the rule, `detail` `created` | `changed` | `on` | `off`
    /// | `deleted`.
    AutomationChanged,
    /// An automation ran; `detail` `ok` | `failed` | `test`.
    AutomationRan,
    /// The camera's card was formatted (2026-10-17); `subject` is the camera.
    CardFormatted,
    /// The hub's time zone, or camera time from the hub switched (ADR
    /// 0043); `detail`: the zone, `on` | `off`.
    HubTimeChanged,
    // ---- access requests (2026-10-26, ADR 0107)
    /// Someone asked to join with the hub's code; the actor and `subject`
    /// are the asking phone's name (`subjectId`: the request), `detail`
    /// `away` through the rendezvous.
    PairRequested,
    /// An owner or admin let them in; `subject` is the new device,
    /// `detail` the role. `paired` follows.
    PairApproved,
    /// An owner or admin said no; `subject` is the asking phone.
    PairDenied,
    // ---- AI and sound alerts switched (2026-12-05, ADR 0113, 0117)
    /// The hub's local AI or a camera's use of it was switched. For the
    /// hub (no subject), `detail` is `<task> on|off` (`detection on`,
    /// `search off`, `captions on`); for a camera (the subject), `on` | `off`.
    AiSwitched,
    /// A camera's sound alerts were switched; `subject` is the camera,
    /// `detail` `loud on|off` or `cry on|off`.
    SoundSwitched,
}

/// One line of the activity log (`GET /v1/audit`, owner).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: String,
    #[serde(with = "crate::time")]
    pub at: DateTime<Utc>,
    /// A paired device's name, or what the hub did by itself
    /// ("Schedule", "Everyone left").
    pub actor: String,
    /// The device, when a person did it.
    pub device_id: Option<String>,
    pub action: AuditAction,
    /// What it was done to: a camera's or device's name.
    pub subject: Option<String>,
    pub subject_id: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    pub next_before: Option<String>,
}

/// Where finished clips are copied (`GET/PUT /v1/storage/target`). The hub
/// always records to its own disk first.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClipTarget {
    /// Only the hub's own disk.
    Hub,
    /// A folder on the hub machine: a mounted NAS share, or Home Assistant's
    /// `/share` or `/media`.
    Folder { path: String },
    /// An S3-compatible bucket (AWS, Cloudflare R2, Backblaze B2, MinIO…).
    #[serde(rename_all = "camelCase")]
    S3 {
        /// e.g. `https://s3.eu-west-1.amazonaws.com` or `http://nas.local:9000`;
        /// empty means AWS for `region`.
        #[serde(default)]
        endpoint: String,
        region: String,
        bucket: String,
        /// Folder inside the bucket.
        #[serde(default)]
        prefix: String,
        access_key_id: String,
        /// Write-only: sent to save, never returned. Leaving it out keeps the
        /// saved one (same access key).
        #[serde(default, skip_serializing)]
        secret_access_key: Option<String>,
        /// Read-only: the hub holds a secret for this key.
        #[serde(default)]
        has_secret: bool,
    },
}

impl std::fmt::Debug for ClipTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hub => f.write_str("Hub"),
            Self::Folder { path } => f.debug_struct("Folder").field("path", path).finish(),
            Self::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                secret_access_key,
                has_secret,
            } => f
                .debug_struct("S3")
                .field("endpoint", endpoint)
                .field("region", region)
                .field("bucket", bucket)
                .field("prefix", prefix)
                .field("access_key_id", access_key_id)
                .field("secret_access_key", &secret_access_key.as_ref().map(|_| "<redacted>"))
                .field("has_secret", has_secret)
                .finish(),
        }
    }
}

/// `GET/PUT /v1/storage/target`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageTarget {
    pub target: ClipTarget,
    /// Unkept clips are deleted (everywhere) after this many days.
    pub retention_days: u32,
    /// Once a clip is on the target, the hub's own copy goes after this many
    /// days (0: as soon as it's copied). Ignored for `hub`.
    pub hub_days: u32,
    /// What the hub does when its disk falls below [`Self::keep_free_percent`].
    #[serde(default)]
    pub when_full: WhenFull,
    /// Keep at least this much of the hub's disk free (1–50 %).
    #[serde(default = "default_keep_free")]
    pub keep_free_percent: u8,
    /// Read-only; ignored on `PUT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<TargetStatus>,
}

fn default_keep_free() -> u8 {
    10
}

/// When the hub's disk is nearly full. Either way, clips already copied to a
/// folder or bucket first give up the hub's own file, and saved clips are
/// never deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenFull {
    /// Delete the oldest unsaved clips to make room.
    #[default]
    DeleteOldest,
    /// Keep every clip and pause new ones until there's room.
    StopRecording,
}

impl Default for StorageTarget {
    fn default() -> Self {
        Self {
            target: ClipTarget::Hub,
            retention_days: 30,
            hub_days: 2,
            when_full: WhenFull::default(),
            keep_free_percent: default_keep_free(),
            status: None,
        }
    }
}

/// How copying to the target is going.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetStatus {
    /// Finished clips not on the target yet.
    pub pending: u64,
    /// Clips on the target.
    pub copied: u64,
    #[serde(with = "crate::time::option")]
    pub last_copy_at: Option<DateTime<Utc>>,
    /// The last failure, cleared by the next success.
    pub last_error: Option<String>,
}

/// A manual recording is independent of event clips. Completed recordings
/// are kept until explicitly removed; `clip` is null when the camera is idle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualRecording {
    pub clip: Option<Clip>,
    pub can_stop: bool,
    pub limit_seconds: u32,
    /// The most a recording keeps (left out by older hubs: 60 MiB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_bytes: Option<u64>,
}

/// Why a manual recording ended on its own (`WsMessage::RecordingStopped`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingStopReason {
    /// It ran for `limitSeconds`.
    TimeLimit,
    /// The next fragment would have passed `limitBytes`.
    SizeLimit,
    /// The hub's disk filled (Clip storage's keep-free rule).
    DiskFull,
    /// The camera went into privacy mode.
    Privacy,
    /// The stream's picture changed (a new resolution or encoder settings):
    /// what came before is kept, and a new recording starts in the new
    /// picture (2026-10-17).
    StreamChanged,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualRecordRequest {
    pub stream: StreamId,
}
