//! The brand catalog's wire format (`GET /v1/catalog`, ADR 0052): the
//! brands the hub has presets for, each preset's product line and the one
//! or two lines the owner reads before adding it. No secrets, no stream
//! URLs (a maker's help page is the only link): the
//! hub fills a preset's stream addresses itself when it adds the camera
//! (`AddCameraRequest::preset`).

use serde::{Deserialize, Serialize};

/// What a preset adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PresetKind {
    Camera,
    /// A recorder, or a device with several cameras: it takes a channel.
    Recorder,
    Doorbell,
}

/// Where a preset's facts come from (the research, ADR 0052). Nothing in the
/// catalog was tried on a real camera of that brand unless it says `tested`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verification {
    /// Not confirmed anywhere: kept out of the default list.
    Unverified,
    /// Forums, other projects, crowd-sourced camera lists.
    Community,
    /// The maker's documents or an open-source implementation's code.
    Source,
    /// Added through Camstead on a real camera of that line.
    Tested,
}

/// A recorder's channels, as its own screens number them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelRange {
    pub first: u16,
    pub max: u16,
}

/// How a preset asks for the cloud password: the owner's password with the
/// camera's maker, which the camera checks on the home network (TP-Link's
/// for Tapo, ADR 0059). Sent as `cloudPassword` with the add.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloudPassword {
    /// Beside the camera's own login (a Tapo Camera Account): either may be
    /// left empty, not both.
    Optional,
    /// Alone: a battery camera or a hub has no login of its own.
    Only,
}

/// How many wrong logins lock the hub out, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lockout {
    pub tries: u8,
    pub minutes: u16,
}

/// One product line of a brand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPreset {
    /// What `POST /v1/cameras` takes as `preset`.
    pub id: String,
    pub line: String,
    pub kind: PresetKind,
    /// The app family a white-label camera is set up with (XMEye, CamHi).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// A few model names, to tell lines apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<String>,
    /// A driver of the hub's own adds it (`reolink`): add with that brand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    /// Its stream address carries a per-camera token or a generated login:
    /// the owner pastes the link the maker's app shows (`mainUrl`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub link: bool,
    /// What such a link looks like (no login in it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_hint: Option<String>,
    /// The login is an API key the owner makes on the maker's console
    /// (UniFi Protect, ADR 0056): the form asks for the key alone, sent as
    /// `password` with any user name.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub api_key: bool,
    /// That key is a server's access token, not a console's API key (Home
    /// Assistant's long-lived token, ADR 0075): the same form, worded for a
    /// token and a server. Only with `api_key`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub token: bool,
    /// The login is the owner's account in the maker's cloud (Ring, ADR
    /// 0061): the form asks for its email and password, then the code the
    /// account sends (`409 code_needed`, sent again as `code`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sign_in: bool,
    /// The login is the owner's own OAuth client and the maker's consent
    /// page (Google Nest, ADR 0064): the form asks for the Device Access
    /// project id (`username`), the client's id and secret (`oauth.clientId`,
    /// `password`) and the Pub/Sub subscription; then `409
    /// maker_consent_needed` gives the page to open, and what the browser
    /// ends on goes back as `oauth.code`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oauth: bool,
    /// The owner signs in on the maker's own page in the phone's browser
    /// (SimpliSafe, ADR 0068): the form asks for the account's email
    /// (`username`, no password); `409 maker_consent_needed` gives the page
    /// to open, and the address it ends on goes back as `oauth.code`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub consent: bool,
    /// The sign-in (`signIn`) also asks for the developer API key the owner
    /// made on the maker's console, and its id (Wyze, ADR 0070), sent as
    /// `makerKey`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub maker_key: bool,
    /// The login is a setup code, typed or scanned: a HomeKit camera's
    /// (ADR 0062: the label's eight digits or its QR code, sent as
    /// `password` with the accessory's id as the user name) or the one a
    /// Matter camera's other app shows when it shares the camera (ADR 0063:
    /// sent as `matterCode`, the address optional). The preset's brand
    /// says which.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_code: bool,
    /// The camera takes no login at all (a GoPro on USB or its own Wi-Fi,
    /// ADR 0091; a Creality printer's camera, ADR 0093): the form asks for
    /// its address alone, sent with an empty user and password.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_login: bool,
    /// The form asks for the cloud password too, or only for it (ADR 0059).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_password: Option<CloudPassword>,
    /// The maker whose cloud hands out the keys this camera connects with
    /// (ADR 0060: Xiaomi, eufy): the form asks for that maker's account
    /// login and an opt-in, off by default, labelled with this name
    /// (`AddCameraRequest::maker_cloud`). With `sign_in` (Vivint, ADR 0072:
    /// its account's cameras, video on the LAN) the sign-in's form shows
    /// the opt-in and no address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker_cloud: Option<String>,
    /// A recorder: which channels it may have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<ChannelRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lockout: Option<Lockout>,
    /// One or two short lines: what to do on the camera first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup: Vec<String>,
    pub verified: Verification,
    /// Why it isn't in the default list (only with `?all=true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlisted: Option<String>,
}

/// How well a maker's help page matches the brand's steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    /// The page loaded and says what the steps say: the app links to it.
    High,
    /// The page loads but only partly matches: the app links to it.
    Medium,
    /// A general page, or none: the app shows the steps and no link.
    Low,
}

/// What to do on the camera before adding it: the lines the app shows in
/// its "Get it ready" sheet, and the maker's own page for them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogReady {
    /// Up to six short lines, one setting each.
    pub steps: Vec<String>,
    /// The maker's page (https). Left out when no page matches, and for a
    /// `low` match (a general page: the steps stand alone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub confidence: Confidence,
}

/// A brand and its lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogBrand {
    pub name: String,
    /// Other names it's sold under (OEMs), shown and searched like its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// Its place in the list's "Popular" section (1 is first); none for
    /// the brands only the A to Z list shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popular: Option<u32>,
    /// What to do on the camera first, and the maker's page for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<CatalogReady>,
    pub presets: Vec<CatalogPreset>,
}

/// `GET /v1/catalog`: brands by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogResponse {
    pub brands: Vec<CatalogBrand>,
}
