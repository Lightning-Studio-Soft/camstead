//! Automations: "when this, do that", run by the hub for every camera and
//! driver (ADR 0038, `contracts/hub-api.md` → "Automations").
//!
//! - **When** ([`Trigger`]): a detection (motion, person, vehicle, pet, a
//!   doorbell press…) on some cameras or any, or the hub switching to Home
//!   or Away (someone arrives, everyone leaves).
//! - **If** ([`Conditions`]): only in Home or Away, only in set hours (days
//!   and local times in a time zone, past midnight, DST-safe: a guest's
//!   hours' rules).
//! - **Then** ([`Step`]s, in order, each after an optional delay): a push,
//!   the hub's email, a clip on a camera, its floodlight for a while, a PTZ
//!   preset, privacy mode, Home/Away, a webhook, an MQTT message, the siren.
//!
//! Pure types and functions of the time they're given; the hub's engine is
//! `camstead-hub`'s `automations`. Loops are cut by [`Gate`]: a rule never
//! runs again while it runs or within its cooldown after, an automation's
//! own mode change can set off at most [`MAX_DEPTH`] more, and the hub runs
//! at most [`RUNS_PER_MINUTE`] in all.

use std::collections::{HashMap, VecDeque};
use std::ops::RangeInclusive;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::access::{in_hours, validate_hours};
use crate::api::{Detection, GuestHours, ModeKind};

/// Rules a hub keeps.
pub const MAX_AUTOMATIONS: usize = 50;
/// Steps in one rule.
pub const MAX_STEPS: usize = 10;
/// Characters in a rule's name.
pub const MAX_NAME: usize = 60;
/// A rule waits at least this long before it can run again (loops, a
/// floodlight that sets off motion).
pub const COOLDOWN_SECONDS: RangeInclusive<u32> = 10..=86_400;
pub const DEFAULT_COOLDOWN_SECONDS: u32 = 60;
/// How long a step may wait before it runs.
pub const DELAY_SECONDS: RangeInclusive<u32> = 0..=3600;
/// A clip an automation records.
pub const RECORD_SECONDS: RangeInclusive<u32> = 5..=120;
/// How long a floodlight stays on.
pub const LIGHT_SECONDS: RangeInclusive<u32> = 5..=3600;
/// How long a siren an automation sounds plays (the API's own limit).
pub const SIREN_SECONDS: RangeInclusive<u32> = 1..=60;
/// Automations the hub runs a minute, all together.
pub const RUNS_PER_MINUTE: usize = 30;
/// A mode change made by an automation can set off others this deep.
pub const MAX_DEPTH: u8 = 3;
/// A webhook's address, its header's name and its secret.
pub const MAX_URL: usize = 2048;
pub const MAX_HEADER: usize = 64;
pub const MAX_SECRET: usize = 512;
/// The header a secret goes in when none is named.
pub const DEFAULT_SECRET_HEADER: &str = "X-Camstead-Secret";
/// `camera` on a step: the camera that set the rule off (detections).
pub const TRIGGER_CAMERA: &str = "trigger";
/// `camera` on a step: every camera that can.
pub const ALL_CAMERAS: &str = "all";
// ---- automations v2 (2026-10-17, ADR 0042)
/// Triggers in a combined trigger.
pub const COMBINED_TRIGGERS: RangeInclusive<usize> = 2..=5;
/// A combined trigger's window, and a camera condition's "lately".
pub const WITHIN_SECONDS: RangeInclusive<u32> = 1..=3600;
/// Conditions on cameras in one rule.
pub const MAX_CAMERA_CONDITIONS: usize = 5;
/// What a rule's window keeps of each trigger (the latest).
pub const MAX_HITS: usize = 16;

/// What sets a rule off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    /// A detection starts on one of `cameras` (none listed: any camera).
    Detection {
        detections: Vec<Detection>,
        #[serde(default)]
        cameras: Vec<String>,
    },
    /// The hub switches to `mode`, whoever switched it (the household rule:
    /// someone arrives or everyone left; a schedule; a person).
    Mode { mode: ModeKind },
    // ---- automations v2 (2026-10-17, ADR 0042)
    /// Several of the triggers above together: any one of them, or all of
    /// them within `withinSeconds` (in the order listed with `inOrder`:
    /// a person on the porch, then on the driveway, within 30 s).
    #[serde(rename_all = "camelCase")]
    Combined {
        #[serde(rename = "match")]
        matching: Match,
        /// `all` only: the first to the last within this long.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within_seconds: Option<u32>,
        /// `all` only: in the order listed.
        #[serde(default, skip_serializing_if = "is_false")]
        in_order: bool,
        triggers: Vec<Trigger>,
    },
}

/// How a combined trigger's triggers go together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Match {
    /// Any one of them sets the rule off.
    Any,
    /// Each of them, within the window.
    All,
}

/// Something the rules saw happen: a detection starting, or the hub
/// switching mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Happened<'a> {
    Detection { camera: &'a str, kind: Detection },
    Mode(ModeKind),
}

impl Trigger {
    /// The triggers a rule waits for: itself, or a combined trigger's own.
    pub fn leaves(&self) -> &[Trigger] {
        match self {
            Trigger::Combined { triggers, .. } => triggers,
            other => std::slice::from_ref(other),
        }
    }

    /// Whether this single trigger (not a combined one) is met by `what`.
    fn met_by(&self, what: Happened<'_>) -> bool {
        match (self, what) {
            (Trigger::Detection { detections, cameras }, Happened::Detection { camera, kind }) => {
                detections.contains(&kind) && (cameras.is_empty() || cameras.iter().any(|c| c == camera))
            }
            (Trigger::Mode { mode }, Happened::Mode(m)) => *mode == m,
            _ => false,
        }
    }

    /// Which of [`Trigger::leaves`] `what` meets (empty: none).
    pub fn matches(&self, what: Happened<'_>) -> Vec<usize> {
        self.leaves()
            .iter()
            .enumerate()
            .filter(|(_, t)| t.met_by(what))
            .map(|(i, _)| i)
            .collect()
    }

    /// `all` of several within a window: (how many, the window, in order).
    pub fn window(&self) -> Option<(usize, Duration, bool)> {
        match self {
            Trigger::Combined {
                matching: Match::All,
                within_seconds,
                in_order,
                triggers,
            } => Some((triggers.len(), Duration::seconds(i64::from(within_seconds.unwrap_or(0))), *in_order)),
            _ => None,
        }
    }

    fn has_detection(&self) -> bool {
        self.leaves().iter().any(|t| matches!(t, Trigger::Detection { .. }))
    }

    fn modes(&self) -> impl Iterator<Item = ModeKind> + '_ {
        self.leaves().iter().filter_map(|t| match t {
            Trigger::Mode { mode } => Some(*mode),
            _ => None,
        })
    }

    /// The first camera a detection trigger names ("the camera that saw it"
    /// for a test run).
    pub fn first_camera(&self) -> Option<&str> {
        self.leaves().iter().find_map(|t| match t {
            Trigger::Detection { cameras, .. } => cameras.first().map(String::as_str),
            _ => None,
        })
    }
}

/// Only then.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conditions {
    /// Only while the hub is in this mode (detections only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeKind>,
    /// Only within these hours (days are the days a span starts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<GuestHours>,
    /// Only while other cameras are so (ADR 0042), every one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cameras: Vec<CameraCondition>,
}

impl Conditions {
    fn is_empty(&self) -> bool {
        self.mode.is_none() && self.hours.is_none() && self.cameras.is_empty()
    }
}

/// A condition on a camera's state (ADR 0042): its privacy mode, whether
/// it's reachable, or what it saw lately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraCondition {
    pub camera: String,
    pub state: CameraIs,
    /// `seen` and `notSeen`: which detections (any of them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detections: Vec<Detection>,
    /// `seen` and `notSeen`: going on now, or within this long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_seconds: Option<u32>,
}

/// What a [`CameraCondition`] asks of its camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CameraIs {
    PrivacyOn,
    PrivacyOff,
    /// Reachable (privacy mode counts: the camera answers).
    Online,
    /// Not reachable (offline, still connecting, its login refused).
    Offline,
    /// One of `detections` is going on, or was within `withinSeconds`.
    Seen,
    /// None of `detections` is going on or was within `withinSeconds`.
    NotSeen,
}

/// What the hub knows about a camera now, for [`CameraCondition`]s.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraFacts {
    pub online: bool,
    pub privacy: bool,
    /// Detections going on now.
    pub active: Vec<Detection>,
    /// When each kind was last going on (its start or its end).
    pub last_seen: HashMap<Detection, DateTime<Utc>>,
}

impl CameraCondition {
    /// Whether it holds at `at` (`facts` None: the camera is gone, so no).
    pub fn holds(&self, facts: Option<&CameraFacts>, at: DateTime<Utc>) -> bool {
        let Some(f) = facts else { return false };
        let seen = || {
            let within = Duration::seconds(i64::from(self.within_seconds.unwrap_or(0)));
            self.detections
                .iter()
                .any(|k| f.active.contains(k) || f.last_seen.get(k).is_some_and(|t| *t <= at && at - *t <= within))
        };
        match self.state {
            CameraIs::PrivacyOn => f.privacy,
            CameraIs::PrivacyOff => f.online && !f.privacy,
            CameraIs::Online => f.online,
            CameraIs::Offline => !f.online,
            CameraIs::Seen => seen(),
            CameraIs::NotSeen => !seen(),
        }
    }

    fn validate(&self) -> Result<(), String> {
        validate_camera(&self.camera, false)?;
        if self.camera == ALL_CAMERAS {
            return Err("a condition is on one camera".into());
        }
        match self.state {
            CameraIs::Seen | CameraIs::NotSeen => {
                if self.detections.is_empty() {
                    return Err("pick what the camera saw".into());
                }
                let mut d = self.detections.clone();
                d.sort();
                d.dedup();
                if d.len() != self.detections.len() {
                    return Err("a detection is listed twice".into());
                }
                in_range("a condition's time", self.within_seconds.unwrap_or(0), &WITHIN_SECONDS)
            }
            _ if !self.detections.is_empty() || self.within_seconds.is_some() => {
                Err("only seen and notSeen name detections and a time".into())
            }
            _ => Ok(()),
        }
    }
}

/// A webhook's secret: never printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// What a rule does. `camera`: a camera id, [`TRIGGER_CAMERA`] (the camera
/// that saw it, detections only) or [`ALL_CAMERAS`] (every camera that can).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Action {
    /// An alert to the phones, through the alert pipeline (each phone's
    /// muted cameras and kinds, quiet hours and scope apply).
    Push,
    /// The hub's own email (`/v1/hub/email`'s server and recipients).
    Email,
    /// A clip on a camera, from a few seconds before, like an event's.
    #[serde(rename_all = "camelCase")]
    Record { camera: String, seconds: u32 },
    /// The floodlight on, then off after `seconds`.
    #[serde(rename_all = "camelCase")]
    Light {
        camera: String,
        seconds: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        brightness: Option<u8>,
    },
    /// Turn to a saved PTZ preset.
    #[serde(rename_all = "camelCase")]
    Preset { camera: String, preset: u32 },
    /// Privacy mode on or off.
    #[serde(rename_all = "camelCase")]
    Privacy { camera: String, on: bool },
    /// Switch the hub to Home or Away.
    #[serde(rename_all = "camelCase")]
    Mode { mode: ModeKind },
    /// POST the run as JSON ([`Payload`]) to `url`, 10 s at most. `secret`
    /// goes in the `header` header; it's write-only (`hasSecret`).
    #[serde(rename_all = "camelCase")]
    Webhook {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        header: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<Secret>,
        #[serde(default, skip_serializing_if = "is_false")]
        has_secret: bool,
    },
    /// Publish the run ([`Payload`]) on the MQTT bridge's
    /// `<prefix>/automation/<id>` (`contracts/mqtt.md`).
    Mqtt,
    /// Sound the siren for `seconds`. Loud: the app labels it so, and a
    /// test run never sounds it.
    #[serde(rename_all = "camelCase")]
    Siren { camera: String, seconds: u32 },
}

/// Each action's name on the wire (`StepResult.action`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActionKind {
    Push,
    Email,
    Record,
    Light,
    Preset,
    Privacy,
    Mode,
    Webhook,
    Mqtt,
    Siren,
}

impl Action {
    pub fn kind(&self) -> ActionKind {
        match self {
            Action::Push => ActionKind::Push,
            Action::Email => ActionKind::Email,
            Action::Record { .. } => ActionKind::Record,
            Action::Light { .. } => ActionKind::Light,
            Action::Preset { .. } => ActionKind::Preset,
            Action::Privacy { .. } => ActionKind::Privacy,
            Action::Mode { .. } => ActionKind::Mode,
            Action::Webhook { .. } => ActionKind::Webhook,
            Action::Mqtt => ActionKind::Mqtt,
            Action::Siren { .. } => ActionKind::Siren,
        }
    }

    /// The camera a step acts on, when it acts on one.
    pub fn camera(&self) -> Option<&str> {
        match self {
            Action::Record { camera, .. }
            | Action::Light { camera, .. }
            | Action::Preset { camera, .. }
            | Action::Privacy { camera, .. }
            | Action::Siren { camera, .. } => Some(camera),
            _ => None,
        }
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// One thing a rule does, after waiting `delaySeconds` (steps run in order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    #[serde(flatten)]
    pub action: Action,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub delay_seconds: u32,
}

/// `POST /v1/automations` and `PUT /v1/automations/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRequest {
    pub name: String,
    #[serde(default = "crate::api::yes")]
    pub enabled: bool,
    pub trigger: Trigger,
    #[serde(default, skip_serializing_if = "Conditions::is_empty")]
    pub conditions: Conditions,
    #[serde(default = "default_cooldown")]
    pub cooldown_seconds: u32,
    pub actions: Vec<Step>,
}

fn default_cooldown() -> u32 {
    DEFAULT_COOLDOWN_SECONDS
}

/// `PATCH /v1/automations/{id}`: switch a rule on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationPatch {
    pub enabled: bool,
}

/// A rule as the API shows it (webhook secrets as `hasSecret`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Automation {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger: Trigger,
    #[serde(default, skip_serializing_if = "Conditions::is_empty")]
    pub conditions: Conditions,
    pub cooldown_seconds: u32,
    pub actions: Vec<Step>,
    /// The last time it ran (a test run too); null before.
    pub last_run: Option<AutomationRun>,
    #[serde(with = "crate::time")]
    pub created_at: DateTime<Utc>,
}

/// `GET /v1/automations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationList {
    pub automations: Vec<Automation>,
    /// The MQTT bridge is on (`mqtt` steps publish).
    pub mqtt: bool,
    /// The hub's email can send (a server, a sender and a recipient; not
    /// the hub inside the app in Phone only).
    pub email: bool,
}

/// What set a run off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Cause {
    #[serde(rename_all = "camelCase")]
    Detection {
        camera_id: String,
        camera_name: String,
        detection: Detection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Mode {
        mode: ModeKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        changed_by: Option<String>,
    },
    /// The Test button (`POST /v1/automations/{id}/test`).
    Test,
}

/// How a step went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Ok,
    Failed,
    /// Not tried: see `reason`.
    Skipped,
}

/// Why a step failed or was skipped (`StepResult.reason`). Clients show
/// unknown ones generically.
pub mod reason {
    /// The camera didn't answer.
    pub const CAMERA_OFFLINE: &str = "camera_offline";
    /// The camera can't (no floodlight, no PTZ…), or the camera is gone.
    pub const UNSUPPORTED: &str = "unsupported";
    /// The camera is in privacy mode.
    pub const PRIVACY: &str = "privacy";
    /// The hub's email isn't set up.
    pub const NOT_SET_UP: &str = "not_set_up";
    /// The MQTT bridge is off.
    pub const MQTT_OFF: &str = "mqtt_off";
    /// The hub inside the app (Phone only) can't (email).
    pub const NEEDS_HUB: &str = "needs_hub";
    /// The alert already went out (Away mode pushes it anyway).
    pub const ALREADY_SENT: &str = "already_sent";
    /// A test run never sounds the siren.
    pub const TEST: &str = "test";
    /// No phone took it (none registered, all muted or quiet).
    pub const NOBODY: &str = "nobody";
    /// The hub's mail rate held it back.
    pub const RATE: &str = "rate";
    /// The webhook's server answered with an error, or didn't answer.
    pub const REFUSED: &str = "refused";
    pub const TIMEOUT: &str = "timeout";
    /// The disk is full: no new clips.
    pub const DISK_FULL: &str = "disk_full";
    /// Already in that mode, or the light was already on.
    pub const UNCHANGED: &str = "unchanged";
    /// Anything else (the hub's log says more).
    pub const FAILED: &str = "failed";
}

/// One step's result in a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub action: ActionKind,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl StepResult {
    pub fn ok(action: ActionKind) -> Self {
        Self {
            action,
            outcome: Outcome::Ok,
            reason: None,
        }
    }

    pub fn failed(action: ActionKind, reason: &str) -> Self {
        Self {
            action,
            outcome: Outcome::Failed,
            reason: Some(reason.into()),
        }
    }

    pub fn skipped(action: ActionKind, reason: &str) -> Self {
        Self {
            action,
            outcome: Outcome::Skipped,
            reason: Some(reason.into()),
        }
    }
}

/// A rule's run: when, why, and how each step went. `ok` when no step
/// failed (skipped steps don't count).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRun {
    #[serde(with = "crate::time")]
    pub at: DateTime<Utc>,
    pub cause: Cause,
    pub ok: bool,
    pub results: Vec<StepResult>,
}

/// What a webhook receives and the MQTT bridge publishes for a run
/// (`contracts/fixtures/automations/payload.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Payload {
    pub v: u32,
    pub hub_id: String,
    pub hub_name: String,
    pub automation: PayloadAutomation,
    #[serde(with = "crate::time")]
    pub at: DateTime<Utc>,
    pub cause: Cause,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayloadAutomation {
    pub id: String,
    pub name: String,
}

// ---------------------------------------------------------------- checks

/// Why a webhook address can't be used (`Ok` when it can): `http` or
/// `https`, a host, no login in it (that's what the secret is for).
pub fn validate_url(url: &str) -> Result<(), String> {
    if url.len() > MAX_URL {
        return Err(format!("a webhook address is at most {MAX_URL} characters"));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("a webhook address has no spaces".into());
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or("a webhook address starts with http:// or https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err("put the webhook's password in its secret, not in the address".into());
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.rsplit_once(':').map_or(
            authority,
            |(h, port)| {
                if port.chars().all(|c| c.is_ascii_digit()) { h } else { authority }
            },
        ),
    };
    if host.is_empty() {
        return Err("a webhook address needs a host".into());
    }
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    if lower == "metadata.google.internal" || lower == "instance-data" {
        return Err("that webhook address is reserved".into());
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>()
        && forbidden_webhook_ip(ip)
    {
        return Err("that webhook address is reserved".into());
    }
    Ok(())
}

fn forbidden_webhook_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_unspecified() || v4.is_link_local() || v4.is_broadcast() || v4.is_multicast(),
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return forbidden_webhook_ip(std::net::IpAddr::V4(v4));
            }
            v6.is_unspecified() || v6.is_unicast_link_local() || v6.is_multicast()
        }
    }
}

/// A header name: letters, digits and dashes, not one the hub sets itself.
pub fn validate_header(name: &str) -> Result<(), String> {
    const RESERVED: [&str; 6] = [
        "host",
        "content-length",
        "content-type",
        "transfer-encoding",
        "connection",
        "user-agent",
    ];
    if name.is_empty() || name.len() > MAX_HEADER || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("a header name is 1-{MAX_HEADER} letters, digits or dashes"));
    }
    if RESERVED.contains(&name.to_ascii_lowercase().as_str()) {
        return Err(format!("the hub sets {name} itself"));
    }
    Ok(())
}

fn validate_secret(secret: &str) -> Result<(), String> {
    if secret.len() > MAX_SECRET || !secret.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        return Err(format!("a secret is at most {MAX_SECRET} printable characters"));
    }
    Ok(())
}

fn validate_camera(camera: &str, detection: bool) -> Result<(), String> {
    match camera {
        TRIGGER_CAMERA if !detection => Err("only a detection has a camera that saw it".into()),
        "" => Err("pick a camera".into()),
        _ => Ok(()),
    }
}

fn in_range(what: &str, n: u32, range: &RangeInclusive<u32>) -> Result<(), String> {
    if range.contains(&n) {
        Ok(())
    } else {
        Err(format!("{what} is {}-{}", range.start(), range.end()))
    }
}

impl AutomationRequest {
    /// Why it can't be saved (`Ok` when it can). Camera ids are the hub's
    /// to check (`cameras_named`).
    pub fn validate(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(format!("a name is 1-{MAX_NAME} characters on one line"));
        }
        if let Trigger::Combined {
            matching,
            within_seconds,
            in_order,
            triggers,
        } = &self.trigger
        {
            if !COMBINED_TRIGGERS.contains(&triggers.len()) {
                return Err(format!(
                    "combine {}-{} triggers",
                    COMBINED_TRIGGERS.start(),
                    COMBINED_TRIGGERS.end()
                ));
            }
            if triggers.iter().any(|t| matches!(t, Trigger::Combined { .. })) {
                return Err("a combined trigger holds detections and mode changes only".into());
            }
            match (matching, within_seconds) {
                (Match::All, Some(w)) => in_range("the window", *w, &WITHIN_SECONDS)?,
                (Match::All, None) => return Err("all of several needs a window (withinSeconds)".into()),
                (Match::Any, _) if within_seconds.is_some() || *in_order => {
                    return Err("only all of several has a window and an order".into());
                }
                (Match::Any, _) => {}
            }
        }
        for leaf in self.trigger.leaves() {
            if let Trigger::Detection { detections, cameras } = leaf {
                if detections.is_empty() {
                    return Err("pick at least one detection".into());
                }
                let mut seen = cameras.clone();
                seen.sort();
                seen.dedup();
                if seen.len() != cameras.len() || cameras.iter().any(String::is_empty) {
                    return Err("a camera is listed twice".into());
                }
            }
        }
        let detection = self.trigger.has_detection();
        if self.conditions.mode.is_some() && self.trigger.modes().next().is_some() {
            return Err("a mode change can't also need a mode".into());
        }
        if let Some(h) = &self.conditions.hours {
            validate_hours(h)?;
        }
        if self.conditions.cameras.len() > MAX_CAMERA_CONDITIONS {
            return Err(format!("at most {MAX_CAMERA_CONDITIONS} conditions on cameras"));
        }
        for c in &self.conditions.cameras {
            c.validate()?;
        }
        in_range("the cooldown", self.cooldown_seconds, &COOLDOWN_SECONDS)?;
        if self.actions.is_empty() || self.actions.len() > MAX_STEPS {
            return Err(format!("a rule does 1-{MAX_STEPS} things"));
        }
        for step in &self.actions {
            in_range("a delay", step.delay_seconds, &DELAY_SECONDS)?;
            if let Some(camera) = step.action.camera() {
                validate_camera(camera, detection)?;
            }
            match &step.action {
                Action::Record { seconds, camera } => {
                    in_range("a clip", *seconds, &RECORD_SECONDS)?;
                    if camera == ALL_CAMERAS {
                        return Err("record on one camera".into());
                    }
                }
                Action::Light { seconds, brightness, .. } => {
                    in_range("the light's time", *seconds, &LIGHT_SECONDS)?;
                    if brightness.is_some_and(|b| b > 100) {
                        return Err("brightness is 0-100".into());
                    }
                }
                Action::Siren { seconds, .. } => in_range("the siren's time", *seconds, &SIREN_SECONDS)?,
                Action::Preset { camera, .. } if camera == ALL_CAMERAS => return Err("turn one camera to a preset".into()),
                Action::Webhook { url, header, secret, .. } => {
                    validate_url(url)?;
                    if let Some(h) = header {
                        validate_header(h)?;
                    }
                    if let Some(s) = secret {
                        validate_secret(&s.0)?;
                    }
                }
                Action::Mode { mode } if self.trigger.modes().any(|m| m == *mode) => {
                    return Err("a switch to a mode can't switch to it again".into());
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Every camera id the rule names (not `trigger` or `all`).
    pub fn cameras_named(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .trigger
            .leaves()
            .iter()
            .flat_map(|t| match t {
                Trigger::Detection { cameras, .. } => cameras.iter().map(String::as_str).collect(),
                _ => Vec::new(),
            })
            .collect();
        out.extend(self.conditions.cameras.iter().map(|c| c.camera.as_str()));
        out.extend(
            self.actions
                .iter()
                .filter_map(|s| s.action.camera())
                .filter(|c| *c != TRIGGER_CAMERA && *c != ALL_CAMERAS),
        );
        out.sort_unstable();
        out.dedup();
        out
    }

    /// A webhook step that leaves its secret out keeps the one saved for
    /// the same address and header (`before`); `""` clears it. A new
    /// address never gets an old secret.
    pub fn keep_secrets(&mut self, before: &AutomationRequest) {
        for step in &mut self.actions {
            let Action::Webhook { url, header, secret, .. } = &mut step.action else {
                continue;
            };
            match secret {
                Some(s) if s.0.is_empty() => *secret = None,
                Some(_) => {}
                None => {
                    *secret = before.actions.iter().find_map(|b| match &b.action {
                        Action::Webhook {
                            url: u,
                            header: h,
                            secret: Some(s),
                            ..
                        } if u == url && h == header => Some(s.clone()),
                        _ => None,
                    });
                }
            }
        }
    }

    /// The rule as the API shows it: secrets replaced by `hasSecret`.
    pub fn shown(&self, id: &str, created_at: DateTime<Utc>, last_run: Option<AutomationRun>) -> Automation {
        let actions = self
            .actions
            .iter()
            .map(|s| Step {
                action: match &s.action {
                    Action::Webhook { url, header, secret, .. } => Action::Webhook {
                        url: url.clone(),
                        header: header.clone(),
                        secret: None,
                        has_secret: secret.as_ref().is_some_and(|s| !s.0.is_empty()),
                    },
                    other => other.clone(),
                },
                delay_seconds: s.delay_seconds,
            })
            .collect();
        Automation {
            id: id.to_string(),
            name: self.name.trim().to_string(),
            enabled: self.enabled,
            trigger: self.trigger.clone(),
            conditions: self.conditions.clone(),
            cooldown_seconds: self.cooldown_seconds,
            actions,
            last_run,
            created_at,
        }
    }

    /// Whether a detection of `kind` on `camera_id` meets one of its
    /// triggers (for `all` of several, [`Windows`] says when it's complete).
    pub fn fires_on_detection(&self, camera_id: &str, kind: Detection) -> bool {
        !self.trigger.matches(Happened::Detection { camera: camera_id, kind }).is_empty()
    }

    /// Whether the hub switching to `mode` meets one of its triggers.
    pub fn fires_on_mode(&self, mode: ModeKind) -> bool {
        !self.trigger.matches(Happened::Mode(mode)).is_empty()
    }

    /// Whether its conditions hold with the hub in `mode` at `at`; `facts`
    /// says how each camera is now (None: no such camera).
    pub fn conditions_hold(&self, mode: ModeKind, at: DateTime<Utc>, facts: &dyn Fn(&str) -> Option<CameraFacts>) -> bool {
        self.conditions.mode.is_none_or(|m| m == mode)
            && self.conditions.hours.as_ref().is_none_or(|h| in_hours(h, at))
            && self.conditions.cameras.iter().all(|c| c.holds(facts(&c.camera).as_ref(), at))
    }
}

/// Every camera a step acts on: the trigger's for [`TRIGGER_CAMERA`], each
/// of `cameras` (those that can, the caller filters) for [`ALL_CAMERAS`],
/// else the one named.
pub fn targets<'a>(camera: &'a str, trigger_camera: Option<&'a str>, cameras: &'a [String]) -> Vec<&'a str> {
    match camera {
        TRIGGER_CAMERA => trigger_camera.into_iter().collect(),
        ALL_CAMERAS => cameras.iter().map(String::as_str).collect(),
        id => vec![id],
    }
}

// ---------------------------------------------------------------- the gate

/// Which runs may start: never a rule that's running or within its
/// cooldown after it last started or finished, never more than
/// [`RUNS_PER_MINUTE`] in all. Pure: the time is given.
#[derive(Debug, Default)]
pub struct Gate {
    rules: HashMap<String, RuleState>,
    recent: VecDeque<DateTime<Utc>>,
}

#[derive(Debug, Default, Clone, Copy)]
struct RuleState {
    running: bool,
    started: Option<DateTime<Utc>>,
    finished: Option<DateTime<Utc>>,
}

/// Why a run didn't start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// The rule is still running (its steps wait, a light is on…).
    Running,
    /// It ran less than its cooldown ago.
    Cooldown,
    /// The hub ran [`RUNS_PER_MINUTE`] automations in the last minute.
    Rate,
}

impl Gate {
    /// Whether rule `id` may run at `at`; one that may is counted as
    /// running until [`Gate::finished`]. A clock that went back doesn't
    /// hold a rule until it catches up.
    pub fn start(&mut self, id: &str, cooldown_seconds: u32, at: DateTime<Utc>) -> Result<(), Held> {
        let cooldown = Duration::seconds(i64::from(cooldown_seconds));
        let rule = self.rules.get(id).copied().unwrap_or_default();
        if rule.running {
            return Err(Held::Running);
        }
        let within = |t: Option<DateTime<Utc>>| t.is_some_and(|t| t <= at && at - t < cooldown);
        if within(rule.started) || within(rule.finished) {
            return Err(Held::Cooldown);
        }
        self.recent.retain(|t| *t <= at && at - *t < Duration::minutes(1));
        if self.recent.len() >= RUNS_PER_MINUTE {
            return Err(Held::Rate);
        }
        self.recent.push_back(at);
        self.rules.insert(
            id.to_string(),
            RuleState {
                running: true,
                started: Some(at),
                finished: rule.finished,
            },
        );
        Ok(())
    }

    /// Rule `id`'s run ended at `at`: its cooldown counts from here too.
    pub fn finished(&mut self, id: &str, at: DateTime<Utc>) {
        if let Some(r) = self.rules.get_mut(id) {
            r.running = false;
            r.finished = Some(at);
        }
    }

    /// A test run (the Test button): held only while the rule runs; it
    /// doesn't start the cooldown or count against the hub's rate.
    pub fn start_test(&mut self, id: &str) -> Result<(), Held> {
        let rule = self.rules.entry(id.to_string()).or_default();
        if rule.running {
            return Err(Held::Running);
        }
        rule.running = true;
        Ok(())
    }

    /// A test run ended.
    pub fn finished_test(&mut self, id: &str) {
        if let Some(r) = self.rules.get_mut(id) {
            r.running = false;
        }
    }

    /// A rule was changed or deleted: it starts afresh.
    pub fn forget(&mut self, id: &str) {
        if self.rules.get(id).is_some_and(|r| !r.running) {
            self.rules.remove(id);
        }
    }

    /// Whether rule `id` is running now.
    pub fn running(&self, id: &str) -> bool {
        self.rules.get(id).is_some_and(|r| r.running)
    }
}

// ---------------------------------------------------------------- windows

/// `all` of several triggers within a window (ADR 0042): what each rule's
/// triggers were met by lately. Pure: the time is given.
///
/// A rule is complete when each of its triggers was met by a different
/// thing (an event, a mode change), all within the window, and, in order,
/// each no earlier than the one before; the thing just seen must be one of
/// them (so nothing old completes it later). Then it starts afresh: the
/// same detections never count twice.
#[derive(Debug, Default)]
pub struct Windows {
    rules: HashMap<String, Vec<Vec<Hit>>>,
}

#[derive(Debug, Clone, PartialEq)]
struct Hit {
    at: DateTime<Utc>,
    key: String,
}

impl Windows {
    /// Rule `id` (`n` triggers, `within`, `in_order`) saw `key` at `at`,
    /// which meets its triggers `matched`. True when that completes it.
    #[allow(clippy::too_many_arguments)]
    pub fn observe(
        &mut self,
        id: &str,
        n: usize,
        within: Duration,
        in_order: bool,
        matched: &[usize],
        key: &str,
        at: DateTime<Utc>,
    ) -> bool {
        let slots = self.rules.entry(id.to_string()).or_default();
        if slots.len() != n {
            *slots = vec![Vec::new(); n];
        }
        // What fell out of the window (or lies ahead: a clock set back).
        for hits in slots.iter_mut() {
            hits.retain(|h| h.at <= at && at - h.at <= within);
        }
        let matched: Vec<usize> = matched.iter().copied().filter(|i| *i < n).collect();
        if matched.is_empty() {
            return false;
        }
        for &i in &matched {
            let hits = &mut slots[i];
            if !hits.iter().any(|h| h.key == key) {
                hits.push(Hit { at, key: key.to_string() });
                if hits.len() > MAX_HITS {
                    hits.remove(0);
                }
            }
        }
        // In order, only the last trigger can complete it.
        let ends: Vec<usize> = if in_order {
            matched.iter().copied().filter(|i| *i == n - 1).collect()
        } else {
            matched
        };
        let complete = ends.into_iter().any(|end| {
            let mut used = vec![key.to_string()];
            choose(slots, end, key, at, in_order, &mut used, n)
        });
        if complete {
            self.rules.remove(id);
        }
        complete
    }

    /// A rule changed, was switched or deleted: it starts afresh.
    pub fn forget(&mut self, id: &str) {
        self.rules.remove(id);
    }
}

/// Whether every slot but `end` (which takes the thing just seen, `key` at
/// `at`) can take a different hit, in order when asked. Slots are chosen
/// from the last back, each no later than the one after it in order.
fn choose(slots: &[Vec<Hit>], end: usize, key: &str, at: DateTime<Utc>, in_order: bool, used: &mut Vec<String>, n: usize) -> bool {
    fn go(slots: &[Vec<Hit>], order: &[usize], k: usize, later: DateTime<Utc>, in_order: bool, used: &mut Vec<String>) -> bool {
        let Some(&slot) = order.get(k) else { return true };
        let mut hits: Vec<&Hit> = slots[slot]
            .iter()
            .filter(|h| !used.contains(&h.key) && (!in_order || h.at <= later))
            .collect();
        // The latest first: it leaves the most room for those before it.
        hits.sort_by_key(|h| std::cmp::Reverse(h.at));
        for h in hits {
            used.push(h.key.clone());
            if go(slots, order, k + 1, h.at, in_order, used) {
                return true;
            }
            used.pop();
        }
        false
    }
    used.retain(|k| k == key);
    let order: Vec<usize> = (0..n).rev().filter(|i| *i != end).collect();
    go(slots, &order, 0, at, in_order, used)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Weekday::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn step(action: Action) -> Step {
        Step { action, delay_seconds: 0 }
    }

    /// Conditions without camera facts.
    fn holds(r: &AutomationRequest, mode: ModeKind, at: DateTime<Utc>) -> bool {
        r.conditions_hold(mode, at, &|_| None)
    }

    fn person_at_night() -> AutomationRequest {
        AutomationRequest {
            name: "Person at night".into(),
            enabled: true,
            trigger: Trigger::Detection {
                detections: vec![Detection::Person],
                cameras: vec!["porch".into()],
            },
            conditions: Conditions {
                mode: None,
                hours: Some(GuestHours {
                    days: vec![Mon, Tue, Wed, Thu, Fri, Sat, Sun],
                    start: "22:00".into(),
                    end: "06:00".into(),
                    time_zone: "Europe/Paris".into(),
                }),
                cameras: Vec::new(),
            },
            cooldown_seconds: 60,
            actions: vec![
                step(Action::Light {
                    camera: TRIGGER_CAMERA.into(),
                    seconds: 60,
                    brightness: None,
                }),
                step(Action::Push),
            ],
        }
    }

    fn webhook(url: &str, secret: Option<&str>) -> Step {
        step(Action::Webhook {
            url: url.into(),
            header: None,
            secret: secret.map(|s| Secret(s.into())),
            has_secret: false,
        })
    }

    #[test]
    fn a_detection_on_a_listed_camera_sets_it_off() {
        let r = person_at_night();
        assert!(r.fires_on_detection("porch", Detection::Person));
        assert!(!r.fires_on_detection("porch", Detection::Motion));
        assert!(!r.fires_on_detection("garage", Detection::Person));
        assert!(!r.fires_on_mode(ModeKind::Away));
        let mut any = r.clone();
        any.trigger = Trigger::Detection {
            detections: vec![Detection::Visitor, Detection::Person],
            cameras: vec![],
        };
        assert!(any.fires_on_detection("garage", Detection::Visitor), "no cameras listed: any");
        let away = AutomationRequest {
            trigger: Trigger::Mode { mode: ModeKind::Away },
            conditions: Conditions::default(),
            ..r
        };
        assert!(away.fires_on_mode(ModeKind::Away) && !away.fires_on_mode(ModeKind::Home));
        assert!(!away.fires_on_detection("porch", Detection::Person));
    }

    #[test]
    fn hours_run_past_midnight_and_keep_local_time_across_dst() {
        let r = person_at_night();
        let home = ModeKind::Home;
        // Paris, summer time (UTC+2) on 2026-10-17.
        assert!(!holds(&r, home, utc("2026-10-17T19:59:00Z")), "21:59");
        assert!(holds(&r, home, utc("2026-10-17T20:00:00Z")), "22:00");
        assert!(holds(&r, home, utc("2026-10-17T22:00:00Z")), "midnight");
        assert!(holds(&r, home, utc("2026-10-18T03:59:00Z")), "05:59");
        assert!(!holds(&r, home, utc("2026-10-18T04:00:00Z")), "06:00");
        // The night summer time ends (2026-10-25, 03:00 CEST → 02:00 CET):
        // 22:00 CEST is 20:00 UTC, 06:00 CET is 05:00 UTC.
        assert!(holds(&r, home, utc("2026-10-24T20:00:00Z")));
        assert!(holds(&r, home, utc("2026-10-25T04:59:00Z")), "05:59 CET");
        assert!(!holds(&r, home, utc("2026-10-25T05:00:00Z")), "06:00 CET");
        // Spring forward (2026-03-29, 02:00 CET → 03:00 CEST): 06:00 CEST is 04:00 UTC.
        assert!(holds(&r, home, utc("2026-03-29T03:59:00Z")));
        assert!(!holds(&r, home, utc("2026-03-29T04:00:00Z")));
    }

    #[test]
    fn a_night_belongs_to_the_day_it_starts() {
        let mut r = person_at_night();
        r.conditions.hours.as_mut().unwrap().days = vec![Fri];
        r.conditions.hours.as_mut().unwrap().time_zone = "UTC".into();
        // Friday 2026-10-16 22:00 to Saturday 06:00.
        assert!(holds(&r, ModeKind::Home, utc("2026-10-17T03:00:00Z")), "Sat 03:00");
        assert!(!holds(&r, ModeKind::Home, utc("2026-10-17T23:00:00Z")), "Sat 23:00");
        assert!(
            !holds(&r, ModeKind::Home, utc("2026-10-16T03:00:00Z")),
            "Fri 03:00 is Thursday's night"
        );
    }

    #[test]
    fn a_mode_condition() {
        let mut r = person_at_night();
        r.conditions = Conditions {
            mode: Some(ModeKind::Away),
            hours: None,
            cameras: Vec::new(),
        };
        let at = utc("2026-10-17T12:00:00Z");
        assert!(holds(&r, ModeKind::Away, at));
        assert!(!holds(&r, ModeKind::Home, at));
        r.conditions = Conditions::default();
        assert!(holds(&r, ModeKind::Home, at), "no conditions: always");
    }

    #[test]
    fn the_gate_holds_a_rule_while_it_runs_and_for_its_cooldown() {
        let mut g = Gate::default();
        let t0 = utc("2026-10-17T12:00:00Z");
        assert_eq!(g.start("a", 60, t0), Ok(()));
        assert!(g.running("a"));
        assert_eq!(g.start("a", 60, t0 + Duration::seconds(5)), Err(Held::Running));
        // Another rule isn't held.
        assert_eq!(g.start("b", 60, t0 + Duration::seconds(5)), Ok(()));
        // The light stayed on 90 s: the cooldown counts from the end too.
        g.finished("a", t0 + Duration::seconds(90));
        assert_eq!(g.start("a", 60, t0 + Duration::seconds(120)), Err(Held::Cooldown));
        assert_eq!(g.start("a", 60, t0 + Duration::seconds(150)), Ok(()));
        // A clock that went back lets it run.
        g.finished("a", t0 + Duration::seconds(151));
        assert_eq!(g.start("a", 60, t0 - Duration::hours(1)), Ok(()));
    }

    #[test]
    fn an_action_cant_set_off_its_own_rule_again_within_the_cooldown() {
        // Motion → floodlight on: the light itself makes motion a second
        // later, and again when it goes off.
        let mut g = Gate::default();
        let t0 = utc("2026-10-17T22:00:00Z");
        assert!(g.start("light", 60, t0).is_ok());
        assert_eq!(g.start("light", 60, t0 + Duration::seconds(1)), Err(Held::Running));
        g.finished("light", t0 + Duration::seconds(60));
        assert_eq!(
            g.start("light", 60, t0 + Duration::seconds(61)),
            Err(Held::Cooldown),
            "the light going off"
        );
        assert!(g.start("light", 60, t0 + Duration::seconds(121)).is_ok(), "real motion later");
    }

    #[test]
    fn the_hub_runs_at_most_so_many_a_minute() {
        let mut g = Gate::default();
        let t0 = utc("2026-10-17T12:00:00Z");
        for i in 0..RUNS_PER_MINUTE {
            assert!(g.start(&format!("r{i}"), 10, t0).is_ok());
        }
        assert_eq!(g.start("one more", 10, t0 + Duration::seconds(30)), Err(Held::Rate));
        assert!(g.start("one more", 10, t0 + Duration::seconds(61)).is_ok());
    }

    #[test]
    fn a_test_run_is_held_only_while_the_rule_runs() {
        let mut g = Gate::default();
        let t0 = utc("2026-10-17T12:00:00Z");
        assert!(g.start_test("a").is_ok());
        assert_eq!(g.start_test("a"), Err(Held::Running));
        assert_eq!(g.start("a", 60, t0), Err(Held::Running), "a real run waits for the test");
        g.finished_test("a");
        assert!(g.start("a", 60, t0).is_ok(), "a test starts no cooldown");
        assert_eq!(g.start_test("a"), Err(Held::Running));
        g.finished("a", t0 + Duration::seconds(1));
        assert!(g.start_test("a").is_ok(), "a test ignores the cooldown");
    }

    #[test]
    fn a_changed_rule_starts_afresh() {
        let mut g = Gate::default();
        let t0 = utc("2026-10-17T12:00:00Z");
        g.start("a", 600, t0).unwrap();
        g.forget("a");
        assert!(g.running("a"), "a running rule keeps its state");
        g.finished("a", t0);
        g.forget("a");
        assert!(g.start("a", 600, t0 + Duration::seconds(1)).is_ok());
    }

    #[test]
    fn what_cant_be_saved() {
        assert_eq!(person_at_night().validate(), Ok(()));
        type Change = Box<dyn Fn(&mut AutomationRequest)>;
        let bad: Vec<(&str, Change)> = vec![
            ("no name", Box::new(|r| r.name = "  ".into())),
            ("long name", Box::new(|r| r.name = "x".repeat(MAX_NAME + 1))),
            ("two lines", Box::new(|r| r.name = "a\nb".into())),
            (
                "no detection",
                Box::new(|r| {
                    r.trigger = Trigger::Detection {
                        detections: vec![],
                        cameras: vec![],
                    }
                }),
            ),
            (
                "a camera twice",
                Box::new(|r| {
                    r.trigger = Trigger::Detection {
                        detections: vec![Detection::Person],
                        cameras: vec!["a".into(), "a".into()],
                    }
                }),
            ),
            ("short cooldown", Box::new(|r| r.cooldown_seconds = 5)),
            ("no steps", Box::new(|r| r.actions.clear())),
            ("too many steps", Box::new(|r| r.actions = vec![step(Action::Push); MAX_STEPS + 1])),
            ("long delay", Box::new(|r| r.actions[1].delay_seconds = 3601)),
            (
                "bad hours",
                Box::new(|r| r.conditions.hours.as_mut().unwrap().time_zone = "Mars/Olympus".into()),
            ),
            (
                "short clip",
                Box::new(|r| {
                    r.actions[0] = step(Action::Record {
                        camera: "a".into(),
                        seconds: 1,
                    })
                }),
            ),
            (
                "record everywhere",
                Box::new(|r| {
                    r.actions[0] = step(Action::Record {
                        camera: ALL_CAMERAS.into(),
                        seconds: 30,
                    })
                }),
            ),
            (
                "bright",
                Box::new(|r| {
                    r.actions[0] = step(Action::Light {
                        camera: "a".into(),
                        seconds: 60,
                        brightness: Some(101),
                    })
                }),
            ),
            (
                "a long siren",
                Box::new(|r| {
                    r.actions[0] = step(Action::Siren {
                        camera: "a".into(),
                        seconds: 61,
                    })
                }),
            ),
            ("ftp", Box::new(|r| r.actions[0] = webhook("ftp://nas/x", None))),
            (
                "a login",
                Box::new(|r| r.actions[0] = webhook("https://me:pw@example.com/hook", None)),
            ),
            ("no host", Box::new(|r| r.actions[0] = webhook("https:///hook", None))),
            ("a space", Box::new(|r| r.actions[0] = webhook("https://example.com/a b", None))),
            (
                "a broken secret",
                Box::new(|r| r.actions[0] = webhook("https://example.com", Some("a\r\nb"))),
            ),
            (
                "a reserved header",
                Box::new(|r| {
                    r.actions[0] = step(Action::Webhook {
                        url: "https://example.com".into(),
                        header: Some("Host".into()),
                        secret: None,
                        has_secret: false,
                    })
                }),
            ),
        ];
        for (what, change) in bad {
            let mut r = person_at_night();
            change(&mut r);
            assert!(r.validate().is_err(), "{what}: {r:?}");
        }
        // A mode change: no camera that saw it, no mode condition, no
        // switch to the same mode.
        let mut away = AutomationRequest {
            trigger: Trigger::Mode { mode: ModeKind::Away },
            conditions: Conditions::default(),
            actions: vec![step(Action::Privacy {
                camera: ALL_CAMERAS.into(),
                on: false,
            })],
            ..person_at_night()
        };
        assert_eq!(away.validate(), Ok(()));
        away.actions[0] = step(Action::Privacy {
            camera: TRIGGER_CAMERA.into(),
            on: false,
        });
        assert!(away.validate().is_err());
        away.actions[0] = step(Action::Mode { mode: ModeKind::Away });
        assert!(away.validate().is_err());
        away.actions[0] = step(Action::Mode { mode: ModeKind::Home });
        assert_eq!(away.validate(), Ok(()));
        away.conditions.mode = Some(ModeKind::Home);
        assert!(away.validate().is_err());
    }

    #[test]
    fn webhook_addresses() {
        for ok in [
            "http://192.168.1.10:8123/api/webhook/abc",
            "https://example.com",
            "https://[fd00::1]:8443/x?y=1",
            "http://homeassistant.local:8123/api/webhook/x",
        ] {
            assert_eq!(validate_url(ok), Ok(()), "{ok}");
        }
        for bad in [
            "http://169.254.169.254/latest/meta-data/",
            "https://169.254.169.254/latest/meta-data/",
            "http://[fe80::1]:8080/hook",
            "http://[::ffff:169.254.169.254]/hook",
            "http://0.0.0.0:8080/hook",
            "http://[::]:8080/hook",
            "http://224.0.0.1/hook",
            "http://metadata.google.internal/computeMetadata/v1/",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
        assert_eq!(validate_header("Authorization"), Ok(()));
        assert!(validate_header("X Secret").is_err());
    }

    #[test]
    fn secrets_are_write_only_and_stay_with_their_address() {
        let saved = AutomationRequest {
            actions: vec![webhook("https://example.com/a", Some("s3cret"))],
            ..person_at_night()
        };
        let shown = saved.shown("id", utc("2026-10-17T12:00:00Z"), None);
        let json = serde_json::to_string(&shown).unwrap();
        assert!(!json.contains("s3cret") && json.contains("\"hasSecret\":true"), "{json}");
        assert!(!format!("{saved:?}").contains("s3cret"), "never in a log line");

        // Left out: kept for the same address.
        let mut same = saved.clone();
        same.actions = vec![webhook("https://example.com/a", None)];
        same.keep_secrets(&saved);
        assert_eq!(same.actions, saved.actions);
        // A new address never gets the old secret.
        let mut moved = saved.clone();
        moved.actions = vec![webhook("https://elsewhere.example/a", None)];
        moved.keep_secrets(&saved);
        assert!(matches!(&moved.actions[0].action, Action::Webhook { secret: None, .. }));
        // "" clears it.
        let mut cleared = saved.clone();
        cleared.actions = vec![webhook("https://example.com/a", Some(""))];
        cleared.keep_secrets(&saved);
        assert!(matches!(&cleared.actions[0].action, Action::Webhook { secret: None, .. }));
    }

    #[test]
    fn targets_follow_the_trigger_or_every_camera() {
        let all = vec!["a".to_string(), "b".to_string()];
        assert_eq!(targets(TRIGGER_CAMERA, Some("porch"), &all), vec!["porch"]);
        assert!(targets(TRIGGER_CAMERA, None, &all).is_empty());
        assert_eq!(targets(ALL_CAMERAS, None, &all), vec!["a", "b"]);
        assert_eq!(targets("c", Some("porch"), &all), vec!["c"]);
        let r = AutomationRequest {
            actions: vec![
                step(Action::Record {
                    camera: "garage".into(),
                    seconds: 30,
                }),
                step(Action::Light {
                    camera: TRIGGER_CAMERA.into(),
                    seconds: 60,
                    brightness: None,
                }),
            ],
            ..person_at_night()
        };
        assert_eq!(r.cameras_named(), vec!["garage", "porch"]);
    }

    // ------------------------------------------------ v2 (ADR 0042)

    fn person_on(camera: &str) -> Trigger {
        Trigger::Detection {
            detections: vec![Detection::Person],
            cameras: vec![camera.into()],
        }
    }

    fn all_of(triggers: Vec<Trigger>, within: u32, in_order: bool) -> Trigger {
        Trigger::Combined {
            matching: Match::All,
            within_seconds: Some(within),
            in_order,
            triggers,
        }
    }

    /// Feeds `what` (camera, event id, seconds after t0) to rule `r`'s
    /// window; which ones completed it.
    fn feed(r: &AutomationRequest, what: &[(&str, &str, i64)]) -> Vec<String> {
        let mut w = Windows::default();
        let t0 = utc("2026-10-17T12:00:00Z");
        let (n, within, in_order) = r.trigger.window().unwrap();
        let mut done = Vec::new();
        for (camera, key, s) in what {
            let m = r.trigger.matches(Happened::Detection {
                camera,
                kind: Detection::Person,
            });
            if w.observe("r", n, within, in_order, &m, key, t0 + Duration::seconds(*s)) {
                done.push(key.to_string());
            }
        }
        done
    }

    fn porch_then_driveway(in_order: bool) -> AutomationRequest {
        AutomationRequest {
            trigger: all_of(vec![person_on("porch"), person_on("driveway")], 30, in_order),
            conditions: Conditions::default(),
            ..person_at_night()
        }
    }

    #[test]
    fn all_of_two_within_the_window() {
        let r = porch_then_driveway(true);
        assert_eq!(r.validate(), Ok(()));
        // The porch, then the driveway 20 s later: it runs at the driveway.
        assert_eq!(feed(&r, &[("porch", "e1", 0), ("driveway", "e2", 20)]), ["e2"]);
        // 31 s later is outside the window.
        assert!(feed(&r, &[("porch", "e1", 0), ("driveway", "e2", 31)]).is_empty());
        // Exactly the window still counts.
        assert_eq!(feed(&r, &[("porch", "e1", 0), ("driveway", "e2", 30)]), ["e2"]);
        // The wrong way round doesn't, in order...
        assert!(feed(&r, &[("driveway", "e1", 0), ("porch", "e2", 10)]).is_empty());
        // ...but does when the order doesn't matter.
        let any_order = porch_then_driveway(false);
        assert_eq!(feed(&any_order, &[("driveway", "e1", 0), ("porch", "e2", 10)]), ["e2"]);
        // A later porch keeps it going: 0, 25 (porch again), 45 (driveway).
        assert_eq!(feed(&r, &[("porch", "e1", 0), ("porch", "e2", 25), ("driveway", "e3", 45)]), ["e3"]);
        // Something else in between doesn't matter.
        assert_eq!(feed(&r, &[("porch", "e1", 0), ("garage", "e2", 5), ("driveway", "e3", 10)]), ["e3"]);
    }

    #[test]
    fn a_completed_window_starts_afresh_and_nothing_counts_twice() {
        let r = porch_then_driveway(true);
        // Once complete, the same porch detection doesn't complete it again.
        assert_eq!(
            feed(&r, &[("porch", "e1", 0), ("driveway", "e2", 5), ("driveway", "e3", 10)]),
            ["e2"]
        );
        // Overlapping triggers: a person anywhere, then one on the porch.
        // One porch detection is only one of them; a second completes it.
        let mut overlap = porch_then_driveway(true);
        overlap.trigger = all_of(
            vec![
                Trigger::Detection {
                    detections: vec![Detection::Person],
                    cameras: vec![],
                },
                person_on("porch"),
            ],
            30,
            true,
        );
        assert!(feed(&overlap, &[("porch", "e1", 0)]).is_empty());
        assert_eq!(feed(&overlap, &[("porch", "e1", 0), ("porch", "e2", 3)]), ["e2"]);
        // Three in order: A, B, A again, C: A(0) B(5) C(12) is still a chain.
        let three = AutomationRequest {
            trigger: all_of(vec![person_on("a"), person_on("b"), person_on("c")], 30, true),
            ..porch_then_driveway(true)
        };
        assert_eq!(
            feed(&three, &[("a", "e1", 0), ("b", "e2", 5), ("a", "e3", 10), ("c", "e4", 12)]),
            ["e4"]
        );
        assert!(feed(&three, &[("a", "e1", 0), ("c", "e2", 5), ("b", "e3", 10)]).is_empty());
    }

    #[test]
    fn a_window_survives_a_clock_set_back_without_firing_from_the_future() {
        let r = porch_then_driveway(true);
        // The porch at +100 s, then the clock goes back: a driveway at +10 s
        // doesn't pair with a porch "in the future".
        assert!(feed(&r, &[("porch", "e1", 100), ("driveway", "e2", 10)]).is_empty());
        let mut w = Windows::default();
        let t0 = utc("2026-10-17T12:00:00Z");
        assert!(!w.observe("r", 2, Duration::seconds(30), true, &[0], "p", t0));
        w.forget("r");
        assert!(!w.observe("r", 2, Duration::seconds(30), true, &[1], "d", t0), "forgotten");
    }

    #[test]
    fn any_of_several_runs_on_each_and_mode_changes_join_in() {
        let r = AutomationRequest {
            trigger: Trigger::Combined {
                matching: Match::Any,
                within_seconds: None,
                in_order: false,
                triggers: vec![person_on("porch"), Trigger::Mode { mode: ModeKind::Away }],
            },
            conditions: Conditions::default(),
            ..person_at_night()
        };
        assert_eq!(r.validate(), Ok(()));
        assert!(r.fires_on_detection("porch", Detection::Person));
        assert!(!r.fires_on_detection("driveway", Detection::Person));
        assert!(r.fires_on_mode(ModeKind::Away) && !r.fires_on_mode(ModeKind::Home));
        assert!(r.trigger.window().is_none());
        assert_eq!(r.trigger.first_camera(), Some("porch"));
        // Away, then a person on the porch within a minute.
        let away_then = AutomationRequest {
            trigger: all_of(vec![Trigger::Mode { mode: ModeKind::Away }, person_on("porch")], 60, true),
            ..r.clone()
        };
        let mut w = Windows::default();
        let t0 = utc("2026-10-17T12:00:00Z");
        let (n, within, in_order) = away_then.trigger.window().unwrap();
        let m = away_then.trigger.matches(Happened::Mode(ModeKind::Away));
        assert!(!w.observe("a", n, within, in_order, &m, "mode:1", t0));
        let m = away_then.trigger.matches(Happened::Detection {
            camera: "porch",
            kind: Detection::Person,
        });
        assert_eq!(m, [1]);
        assert!(w.observe("a", n, within, in_order, &m, "e1", t0 + Duration::seconds(40)));
        // A step that switches to Away would set itself off: refused.
        let mut looping = away_then.clone();
        looping.actions = vec![step(Action::Mode { mode: ModeKind::Away })];
        assert!(looping.validate().is_err());
    }

    #[test]
    fn what_combined_triggers_and_camera_conditions_cant_be() {
        let base = porch_then_driveway(true);
        type Change = Box<dyn Fn(&mut AutomationRequest)>;
        let bad: Vec<(&str, Change)> = vec![
            ("one trigger", Box::new(|r| r.trigger = all_of(vec![person_on("porch")], 30, false))),
            (
                "six triggers",
                Box::new(|r| r.trigger = all_of(vec![person_on("porch"); 6], 30, false)),
            ),
            (
                "nested",
                Box::new(|r| {
                    r.trigger = all_of(
                        vec![person_on("porch"), all_of(vec![person_on("a"), person_on("b")], 5, false)],
                        30,
                        false,
                    )
                }),
            ),
            (
                "no window",
                Box::new(|r| {
                    r.trigger = Trigger::Combined {
                        matching: Match::All,
                        within_seconds: None,
                        in_order: false,
                        triggers: vec![person_on("a"), person_on("b")],
                    }
                }),
            ),
            (
                "a long window",
                Box::new(|r| r.trigger = all_of(vec![person_on("a"), person_on("b")], 3601, false)),
            ),
            (
                "any with a window",
                Box::new(|r| {
                    r.trigger = Trigger::Combined {
                        matching: Match::Any,
                        within_seconds: Some(30),
                        in_order: false,
                        triggers: vec![person_on("a"), person_on("b")],
                    }
                }),
            ),
            (
                "an empty detection",
                Box::new(|r| {
                    r.trigger = all_of(
                        vec![
                            person_on("a"),
                            Trigger::Detection {
                                detections: vec![],
                                cameras: vec![],
                            },
                        ],
                        30,
                        false,
                    )
                }),
            ),
            (
                "a mode condition with a mode trigger",
                Box::new(|r| {
                    r.trigger = all_of(vec![person_on("a"), Trigger::Mode { mode: ModeKind::Away }], 30, false);
                    r.conditions.mode = Some(ModeKind::Away);
                }),
            ),
            (
                "seen without kinds",
                Box::new(|r| r.conditions.cameras = vec![cond("garage", CameraIs::Seen, &[], Some(60))]),
            ),
            (
                "seen without a time",
                Box::new(|r| r.conditions.cameras = vec![cond("garage", CameraIs::Seen, &[Detection::Person], None)]),
            ),
            (
                "offline with kinds",
                Box::new(|r| r.conditions.cameras = vec![cond("garage", CameraIs::Offline, &[Detection::Person], None)]),
            ),
            (
                "the trigger's camera",
                Box::new(|r| r.conditions.cameras = vec![cond(TRIGGER_CAMERA, CameraIs::Offline, &[], None)]),
            ),
            (
                "every camera",
                Box::new(|r| r.conditions.cameras = vec![cond(ALL_CAMERAS, CameraIs::Offline, &[], None)]),
            ),
            (
                "six conditions",
                Box::new(|r| r.conditions.cameras = vec![cond("garage", CameraIs::Offline, &[], None); 6]),
            ),
        ];
        for (what, change) in bad {
            let mut r = base.clone();
            change(&mut r);
            assert!(r.validate().is_err(), "{what}: {r:?}");
        }
        let mut ok = base.clone();
        ok.conditions.cameras = vec![
            cond("garage", CameraIs::PrivacyOff, &[], None),
            cond("garden", CameraIs::NotSeen, &[Detection::Person, Detection::Pet], Some(120)),
        ];
        assert_eq!(ok.validate(), Ok(()));
        assert_eq!(ok.cameras_named(), vec!["driveway", "garage", "garden", "porch"]);
        assert_eq!(ok.trigger.first_camera(), Some("porch"));
    }

    fn cond(camera: &str, state: CameraIs, detections: &[Detection], within: Option<u32>) -> CameraCondition {
        CameraCondition {
            camera: camera.into(),
            state,
            detections: detections.to_vec(),
            within_seconds: within,
        }
    }

    #[test]
    fn conditions_on_another_cameras_state() {
        let at = utc("2026-10-17T12:00:00Z");
        let indoor = CameraFacts {
            online: true,
            privacy: true,
            active: vec![],
            last_seen: HashMap::from([(Detection::Person, at - Duration::seconds(50))]),
        };
        let gone = CameraFacts::default();
        let check = |c: &CameraCondition, f: Option<&CameraFacts>| c.holds(f, at);
        assert!(check(&cond("i", CameraIs::PrivacyOn, &[], None), Some(&indoor)));
        assert!(!check(&cond("i", CameraIs::PrivacyOff, &[], None), Some(&indoor)));
        assert!(
            check(&cond("i", CameraIs::Online, &[], None), Some(&indoor)),
            "privacy counts as reachable"
        );
        assert!(check(&cond("i", CameraIs::Offline, &[], None), Some(&gone)));
        assert!(
            !check(&cond("i", CameraIs::PrivacyOff, &[], None), Some(&gone)),
            "unknown while offline"
        );
        // A person 50 s ago: seen within a minute, not within 30 s.
        assert!(check(&cond("i", CameraIs::Seen, &[Detection::Person], Some(60)), Some(&indoor)));
        assert!(!check(&cond("i", CameraIs::Seen, &[Detection::Person], Some(30)), Some(&indoor)));
        assert!(check(&cond("i", CameraIs::NotSeen, &[Detection::Person], Some(30)), Some(&indoor)));
        assert!(!check(&cond("i", CameraIs::Seen, &[Detection::Pet], Some(3600)), Some(&indoor)));
        // Going on now counts whatever the time.
        let busy = CameraFacts {
            active: vec![Detection::Pet],
            ..gone.clone()
        };
        assert!(check(&cond("i", CameraIs::Seen, &[Detection::Pet], Some(1)), Some(&busy)));
        // A camera the hub no longer has: nothing holds.
        for state in [CameraIs::PrivacyOn, CameraIs::Offline, CameraIs::NotSeen] {
            assert!(!check(&cond("x", state, &[Detection::Person], Some(5)), None), "{state:?}");
        }
        // In a rule: all of them.
        let mut r = person_at_night();
        r.conditions = Conditions {
            cameras: vec![
                cond("indoor", CameraIs::PrivacyOn, &[], None),
                cond("garage", CameraIs::Offline, &[], None),
            ],
            ..Conditions::default()
        };
        let facts = |id: &str| match id {
            "indoor" => Some(indoor.clone()),
            "garage" => Some(CameraFacts::default()),
            _ => None,
        };
        assert!(r.conditions_hold(ModeKind::Home, at, &facts));
        let online_garage = |id: &str| match id {
            "indoor" => Some(indoor.clone()),
            _ => Some(CameraFacts {
                online: true,
                ..CameraFacts::default()
            }),
        };
        assert!(!r.conditions_hold(ModeKind::Home, at, &online_garage));
    }

    #[test]
    fn windows_and_the_gate_keep_a_combined_rule_from_looping() {
        // Porch then driveway within 30 s turns the floodlight on for 60 s;
        // the light makes motion and people "seen" again on both cameras.
        let r = porch_then_driveway(true);
        let (n, within, in_order) = r.trigger.window().unwrap();
        let (mut w, mut g) = (Windows::default(), Gate::default());
        let t0 = utc("2026-10-17T22:00:00Z");
        let mut runs = Vec::new();
        let mut see = |camera: &str, key: &str, s: i64, w: &mut Windows, g: &mut Gate| {
            let at = t0 + Duration::seconds(s);
            let m = r.trigger.matches(Happened::Detection {
                camera,
                kind: Detection::Person,
            });
            if w.observe("r", n, within, in_order, &m, key, at) {
                match g.start("r", r.cooldown_seconds, at) {
                    Ok(()) => runs.push(s),
                    Err(held) => runs.push(-(held as i64) - 1),
                }
            }
        };
        see("porch", "e1", 0, &mut w, &mut g);
        see("driveway", "e2", 10, &mut w, &mut g); // runs
        // The light comes on: both cameras see it again within the window.
        see("porch", "e3", 11, &mut w, &mut g);
        see("driveway", "e4", 12, &mut w, &mut g); // complete again: held, running
        g.finished("r", t0 + Duration::seconds(70)); // the light went off
        see("porch", "e5", 71, &mut w, &mut g);
        see("driveway", "e6", 72, &mut w, &mut g); // complete: held, cooldown
        // Real people a while later.
        see("porch", "e7", 200, &mut w, &mut g);
        see("driveway", "e8", 215, &mut w, &mut g); // runs
        let running = -(Held::Running as i64) - 1;
        let cooldown = -(Held::Cooldown as i64) - 1;
        assert_eq!(runs, [10, running, cooldown, 215]);
    }

    #[test]
    fn combined_triggers_and_camera_conditions_on_the_wire() {
        let r = AutomationRequest {
            conditions: Conditions {
                cameras: vec![
                    cond("garage", CameraIs::PrivacyOn, &[], None),
                    cond("garden", CameraIs::Seen, &[Detection::Person], Some(60)),
                ],
                ..Conditions::default()
            },
            ..porch_then_driveway(true)
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(
            v["trigger"],
            serde_json::json!({ "kind": "combined", "match": "all", "withinSeconds": 30, "inOrder": true,
                "triggers": [ { "kind": "detection", "detections": ["person"], "cameras": ["porch"] },
                              { "kind": "detection", "detections": ["person"], "cameras": ["driveway"] } ] })
        );
        assert_eq!(
            v["conditions"]["cameras"],
            serde_json::json!([ { "camera": "garage", "state": "privacyOn" },
                { "camera": "garden", "state": "seen", "detections": ["person"], "withinSeconds": 60 } ])
        );
        let back: AutomationRequest = serde_json::from_value(v).unwrap();
        assert_eq!(back, r);
    }
}
