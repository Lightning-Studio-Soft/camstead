//! Email alerts and FTP uploads (`contracts/hub-api.md`, "Email alerts and
//! FTP uploads"): the camera's own (Reolink `GetEmailV20`, `GetFtpV20`)
//! and the hub's own mail for cameras without it.
//!
//! - Passwords are write-only. They are never in a reply or a log
//!   (`Debug` redacts them); `hasPassword` says whether one is set.
//! - A camera can show its logins and addresses masked (Reolink:
//!   `ca**ra@…`, `***********`), so a field left out of a patch stays as it
//!   is on the camera, and a masked value is never written back.
//! - Like detection settings, every editor carries the `revision` it read,
//!   and a write is checked against a fresh read first.
//!
//! Pure types and checks, testable without a camera or a mail server.

use std::collections::{BTreeSet, HashMap, VecDeque};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::api::{Detection, QuietHours, StreamId};
use crate::driver::DriverError;

/// Hours in a camera's week schedule.
pub const WEEK_HOURS: usize = 168;
/// The longest text a camera field takes (Reolink's `maxLen` for every one).
pub const MAX_TEXT: usize = 127;

/// What makes a camera mail or upload, as its schedule table names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    Motion,
    Person,
    Vehicle,
    Pet,
    /// Around the clock, whatever happens (Reolink's `TIMING`).
    Timer,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::Motion => "motion",
            Trigger::Person => "person",
            Trigger::Vehicle => "vehicle",
            Trigger::Pet => "pet",
            Trigger::Timer => "timer",
        }
    }
}

/// One trigger's week: 168 hours, Sunday 00:00 first, in the camera's own
/// clock; `1` where it mails or uploads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmWeek {
    pub trigger: Trigger,
    pub hours: String,
}

impl AlarmWeek {
    pub fn always(trigger: Trigger) -> Self {
        Self {
            trigger,
            hours: "1".repeat(WEEK_HOURS),
        }
    }

    pub fn never(trigger: Trigger) -> Self {
        Self {
            trigger,
            hours: "0".repeat(WEEK_HOURS),
        }
    }

    pub fn valid(&self) -> bool {
        valid_week(&self.hours)
    }

    /// Hours of the week it's on.
    pub fn count(&self) -> usize {
        self.hours.bytes().filter(|b| *b == b'1').count()
    }
}

/// 168 characters, each `0` or `1`.
pub fn valid_week(hours: &str) -> bool {
    hours.len() == WEEK_HOURS && hours.bytes().all(|b| b == b'0' || b == b'1')
}

/// A test mail or upload: whether the server took it. `reason` is a code,
/// not words: `unreachable`, `tls`, `login`, `refused` or `failed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestOutcome {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl TestOutcome {
    pub fn sent() -> Self {
        Self { ok: true, reason: None }
    }

    pub fn failed(reason: &str) -> Self {
        Self {
            ok: false,
            reason: Some(reason.into()),
        }
    }
}

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

fn unsupported(what: &str) -> DriverError {
    DriverError::Unsupported(what.into())
}

/// Text a camera or a mail header can take: at most `max` characters and no
/// control characters (a line break in a header is another header).
pub fn plain_text(value: &str, max: usize) -> bool {
    value.chars().count() <= max && !value.chars().any(char::is_control)
}

/// Roughly an email address: `local@domain`, no spaces, no control
/// characters. The server decides the rest.
pub fn looks_like_address(value: &str) -> bool {
    let Some((local, domain)) = value.rsplit_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && plain_text(value, 254)
        && !value
            .chars()
            .any(|c| c.is_whitespace() || c == '<' || c == '>' || c == ',' || c == ';')
}

/// A host name or address: no spaces, slashes, `ftp://`, or control
/// characters (Reolink wants the bare host).
pub fn looks_like_host(value: &str) -> bool {
    !value.is_empty()
        && plain_text(value, MAX_TEXT)
        && !value.contains("://")
        && !value.chars().any(|c| c.is_whitespace() || c == '/' || c == '\\' || c == '@')
}

fn check_weeks(current: &[AlarmWeek], patch: &[AlarmWeek]) -> Result<(), DriverError> {
    let mut seen = BTreeSet::new();
    for w in patch {
        if !w.valid() {
            return Err(invalid("a week is 168 hours of 0 and 1"));
        }
        if !current.iter().any(|c| c.trigger == w.trigger) {
            return Err(unsupported("a trigger the camera doesn't have"));
        }
        if !seen.insert(w.trigger) {
            return Err(invalid("a trigger twice"));
        }
    }
    Ok(())
}

/// `current` with `patch`'s weeks in their place.
fn weeks_with(current: &[AlarmWeek], patch: &[AlarmWeek]) -> Vec<AlarmWeek> {
    current
        .iter()
        .map(|c| patch.iter().find(|p| p.trigger == c.trigger).unwrap_or(c).clone())
        .collect()
}

fn revision<T: Serialize>(value: &T) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
}

// ---------------------------------------------------------- the camera's email

/// What a camera attaches to its alert mails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EmailAttachment {
    None,
    Picture,
    Video,
}

/// `GET /v1/cameras/{id}/email`: the camera's own alert mails.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraEmail {
    pub revision: String,
    pub enabled: bool,
    pub server: String,
    pub port: u16,
    /// Encrypted (the E1 Pro: STARTTLS).
    pub tls: bool,
    /// The sender's address, also the login, as the camera shows it.
    pub username: String,
    pub has_password: bool,
    /// The name mails come from.
    pub sender_name: String,
    /// One per slot the camera has (3 on Reolink), `""` for an empty one,
    /// as the camera shows them.
    pub recipients: Vec<String>,
    /// `None` when the camera's choice isn't one the hub names.
    pub attachment: Option<EmailAttachment>,
    pub attachments: Vec<EmailAttachment>,
    /// At most one mail this often.
    pub interval_seconds: u32,
    pub intervals: Vec<u32>,
    /// Which detections mail, hour by hour.
    pub schedule: Vec<AlarmWeek>,
    /// The camera shows logins and addresses masked: they can't be read
    /// back, only replaced.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub masked: bool,
}

impl std::fmt::Debug for CameraEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CameraEmail")
            .field("enabled", &self.enabled)
            .field("server", &self.server)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("hasPassword", &self.has_password)
            .field("recipients", &self.recipients.iter().filter(|r| !r.is_empty()).count())
            .field("attachment", &self.attachment)
            .field("intervalSeconds", &self.interval_seconds)
            .finish_non_exhaustive()
    }
}

impl CameraEmail {
    /// Fills in [`Self::revision`] from everything else.
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = revision(&self);
        self
    }

    /// Whether `patch` may be written over what the camera has now.
    pub fn check(&self, patch: &CameraEmailPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if let Some(server) = &patch.server
            && !server.is_empty()
            && !looks_like_host(server)
        {
            return Err(invalid("server"));
        }
        if patch.port == Some(0) {
            return Err(invalid("port"));
        }
        for text in [&patch.username, &patch.password, &patch.sender_name].into_iter().flatten() {
            if !plain_text(text, MAX_TEXT) {
                return Err(invalid("a field is too long or has a line break"));
            }
        }
        if let Some(slots) = &patch.recipients {
            if slots.len() != self.recipients.len() {
                return Err(invalid("one recipient per slot"));
            }
            if slots.iter().flatten().any(|r| !r.is_empty() && !looks_like_address(r)) {
                return Err(invalid("a recipient isn't an address"));
            }
        }
        if let Some(a) = patch.attachment
            && !self.attachments.contains(&a)
        {
            return Err(unsupported("attachment"));
        }
        if let Some(s) = patch.interval_seconds
            && !self.intervals.contains(&s)
        {
            return Err(invalid("interval"));
        }
        if let Some(weeks) = &patch.schedule {
            check_weeks(&self.schedule, weeks)?;
        }
        // Turning mail on needs somewhere to send it. (A reset camera is on
        // with no server, and can be put back that way.)
        let after = self.applied(patch);
        if patch.enabled == Some(true) && !self.enabled && after.server.is_empty() {
            return Err(invalid("a server first"));
        }
        Ok(())
    }

    /// It mails: on, with a server and someone to mail.
    pub fn in_use(&self) -> bool {
        self.enabled && !self.server.is_empty() && self.recipients.iter().any(|r| !r.is_empty())
    }

    /// What the camera should show once `patch` is written (masked fields as
    /// they were when unchanged).
    pub fn applied(&self, patch: &CameraEmailPatch) -> CameraEmail {
        let mut next = self.clone();
        if let Some(v) = patch.enabled {
            next.enabled = v;
        }
        if let Some(v) = &patch.server {
            next.server.clone_from(v);
        }
        if let Some(v) = patch.port {
            next.port = v;
        }
        if let Some(v) = patch.tls {
            next.tls = v;
        }
        if let Some(v) = &patch.username {
            next.username.clone_from(v);
        }
        if let Some(v) = &patch.password {
            next.has_password = !v.is_empty();
        }
        if let Some(v) = &patch.sender_name {
            next.sender_name.clone_from(v);
        }
        if let Some(slots) = &patch.recipients {
            for (slot, r) in next.recipients.iter_mut().zip(slots) {
                if let Some(r) = r {
                    slot.clone_from(r);
                }
            }
        }
        if let Some(a) = patch.attachment {
            next.attachment = Some(a);
        }
        if let Some(s) = patch.interval_seconds {
            next.interval_seconds = s;
        }
        if let Some(weeks) = &patch.schedule {
            next.schedule = weeks_with(&self.schedule, weeks);
        }
        next
    }

    /// Whether `read` (a fresh read after the write) shows `patch`. Masked
    /// fields only say whether they're set.
    pub fn shows(&self, patch: &CameraEmailPatch) -> bool {
        let want = CameraEmail::applied(self, patch);
        let masked_same = |a: &str, b: &str| a.is_empty() == b.is_empty();
        patch.enabled.is_none_or(|v| self.enabled == v)
            && patch.server.as_ref().is_none_or(|v| &self.server == v)
            && patch.port.is_none_or(|v| self.port == v)
            && patch.tls.is_none_or(|v| self.tls == v)
            && patch.username.as_ref().is_none_or(|v| masked_same(&self.username, v))
            && patch.password.as_ref().is_none_or(|v| self.has_password == !v.is_empty())
            && patch.sender_name.as_ref().is_none_or(|v| &self.sender_name == v)
            && self.recipients.len() == want.recipients.len()
            && self.recipients.iter().zip(&want.recipients).all(|(a, b)| masked_same(a, b))
            && patch.attachment.is_none_or(|v| self.attachment == Some(v))
            && patch.interval_seconds.is_none_or(|v| self.interval_seconds == v)
            && patch.schedule.as_ref().is_none_or(|_| self.schedule == want.schedule)
    }
}

/// `PUT /v1/cameras/{id}/email`: what's left out stays as it is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraEmailPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<bool>,
    /// Replaces the login (it reads back masked, so it's never sent back).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Write-only: replaces the password; `""` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_name: Option<String>,
    /// One per slot, in order: an address, `""` to empty it, `null` to
    /// keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipients: Option<Vec<Option<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<EmailAttachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_seconds: Option<u32>,
    /// The weeks to change; triggers left out stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Vec<AlarmWeek>>,
}

impl std::fmt::Debug for CameraEmailPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CameraEmailPatch")
            .field("enabled", &self.enabled)
            .field("server", &self.server)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("username", &self.username.as_ref().map(|_| "<set>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("recipients", &self.recipients.as_ref().map(Vec::len))
            .field("attachment", &self.attachment)
            .field("intervalSeconds", &self.interval_seconds)
            .field("schedule", &self.schedule.as_ref().map(Vec::len))
            .finish()
    }
}

// ------------------------------------------------------------ the camera's FTP

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FtpSecurity {
    /// Plain FTP: the login crosses the network unencrypted.
    Ftp,
    /// Explicit TLS (`AUTH TLS`) only.
    Ftps,
}

/// How the data connection is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FtpTransfer {
    Auto,
    Active,
    Passive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FtpContent {
    VideoAndPictures,
    Video,
    Pictures,
}

/// `GET /v1/cameras/{id}/ftp`: the camera's own uploads to an FTP server.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraFtp {
    pub revision: String,
    pub enabled: bool,
    pub server: String,
    pub port: u16,
    pub security: FtpSecurity,
    pub securities: Vec<FtpSecurity>,
    pub transfer: FtpTransfer,
    pub anonymous: bool,
    /// As the camera shows it.
    pub username: String,
    pub has_password: bool,
    /// The folder on the server, `a/b` (no leading or trailing `/`).
    pub folder: String,
    /// Which stream's video (ignored for pictures only).
    pub stream: StreamId,
    pub streams: Vec<StreamId>,
    pub content: FtpContent,
    pub contents: Vec<FtpContent>,
    /// A picture this often while the schedule uploads pictures.
    pub picture_interval_seconds: u32,
    pub picture_intervals: Vec<u32>,
    /// Which detections upload, hour by hour; `timer` uploads around the
    /// clock.
    pub schedule: Vec<AlarmWeek>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub masked: bool,
    /// Camstead's cloud recording uses the camera's FTP (Phone only, ADR
    /// 0034): it can't be changed here until the plan ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cloud_recording: bool,
}

impl std::fmt::Debug for CameraFtp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CameraFtp")
            .field("enabled", &self.enabled)
            .field("server", &self.server)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("hasPassword", &self.has_password)
            .field("stream", &self.stream)
            .field("content", &self.content)
            .field("cloudRecording", &self.cloud_recording)
            .finish_non_exhaustive()
    }
}

/// A folder the camera takes: `a/b`, no leading or trailing slash, no
/// backslash, no `..`.
pub fn valid_folder(folder: &str) -> bool {
    folder.is_empty()
        || (plain_text(folder, 255)
            && !folder.starts_with('/')
            && !folder.ends_with('/')
            && !folder.contains('\\')
            && !folder.contains("//")
            && folder.split('/').all(|p| p != ".." && p != "."))
}

impl CameraFtp {
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        let cloud = std::mem::take(&mut self.cloud_recording);
        self.revision = revision(&self);
        self.cloud_recording = cloud;
        self
    }

    /// Set to upload to a server of the owner's own: on, with a server.
    pub fn in_use(&self) -> bool {
        self.enabled && !self.server.is_empty()
    }

    pub fn check(&self, patch: &CameraFtpPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if let Some(server) = &patch.server
            && !server.is_empty()
            && !looks_like_host(server)
        {
            return Err(invalid("server"));
        }
        if patch.port == Some(0) {
            return Err(invalid("port"));
        }
        for text in [&patch.username, &patch.password].into_iter().flatten() {
            if !plain_text(text, MAX_TEXT) {
                return Err(invalid("a field is too long or has a line break"));
            }
        }
        if let Some(folder) = &patch.folder
            && !valid_folder(folder)
        {
            return Err(invalid("folder"));
        }
        if let Some(s) = patch.security
            && !self.securities.contains(&s)
        {
            return Err(unsupported("security"));
        }
        if let Some(s) = patch.stream
            && !self.streams.contains(&s)
        {
            return Err(unsupported("stream"));
        }
        if let Some(c) = patch.content
            && !self.contents.contains(&c)
        {
            return Err(unsupported("content"));
        }
        if let Some(s) = patch.picture_interval_seconds
            && !self.picture_intervals.contains(&s)
        {
            return Err(invalid("picture interval"));
        }
        if let Some(weeks) = &patch.schedule {
            check_weeks(&self.schedule, weeks)?;
        }
        // Turning uploads on needs a server (a reset camera is on with none).
        let after = self.applied(patch);
        if patch.enabled == Some(true) && !self.enabled && after.server.is_empty() {
            return Err(invalid("a server first"));
        }
        Ok(())
    }

    pub fn applied(&self, patch: &CameraFtpPatch) -> CameraFtp {
        let mut next = self.clone();
        if let Some(v) = patch.enabled {
            next.enabled = v;
        }
        if let Some(v) = &patch.server {
            next.server.clone_from(v);
        }
        if let Some(v) = patch.port {
            next.port = v;
        }
        if let Some(v) = patch.security {
            next.security = v;
        }
        if let Some(v) = patch.transfer {
            next.transfer = v;
        }
        if let Some(v) = patch.anonymous {
            next.anonymous = v;
        }
        if let Some(v) = &patch.username {
            next.username.clone_from(v);
        }
        if let Some(v) = &patch.password {
            next.has_password = !v.is_empty();
        }
        if let Some(v) = &patch.folder {
            next.folder.clone_from(v);
        }
        if let Some(v) = patch.stream {
            next.stream = v;
        }
        if let Some(v) = patch.content {
            next.content = v;
        }
        if let Some(v) = patch.picture_interval_seconds {
            next.picture_interval_seconds = v;
        }
        if let Some(weeks) = &patch.schedule {
            next.schedule = weeks_with(&self.schedule, weeks);
        }
        next
    }

    pub fn shows(&self, patch: &CameraFtpPatch) -> bool {
        let want = CameraFtp::applied(self, patch);
        let masked_same = |a: &str, b: &str| a.is_empty() == b.is_empty();
        patch.enabled.is_none_or(|v| self.enabled == v)
            && patch.server.as_ref().is_none_or(|v| &self.server == v)
            && patch.port.is_none_or(|v| self.port == v)
            && patch.security.is_none_or(|v| self.security == v)
            && patch.transfer.is_none_or(|v| self.transfer == v)
            && patch.anonymous.is_none_or(|v| self.anonymous == v)
            && patch.username.as_ref().is_none_or(|v| masked_same(&self.username, v))
            && patch.password.as_ref().is_none_or(|v| self.has_password == !v.is_empty())
            && patch.folder.as_ref().is_none_or(|v| &self.folder == v)
            && patch.content.is_none_or(|v| self.content == v)
            // Pictures alone have no stream.
            && (patch.stream.is_none() || self.content == FtpContent::Pictures || self.stream == want.stream)
            && patch.picture_interval_seconds.is_none_or(|v| self.picture_interval_seconds == v)
            && patch.schedule.as_ref().is_none_or(|_| self.schedule == want.schedule)
    }
}

/// `PUT /v1/cameras/{id}/ftp`: what's left out stays as it is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraFtpPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<FtpSecurity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<FtpTransfer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anonymous: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Write-only: replaces the password; `""` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<FtpContent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture_interval_seconds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Vec<AlarmWeek>>,
}

impl CameraFtpPatch {
    /// Turns the upload off and nothing else (a plan that needs the
    /// camera's FTP, with the owner's agreement).
    pub fn off(revision: &str) -> Self {
        Self {
            revision: revision.into(),
            enabled: Some(false),
            server: None,
            port: None,
            security: None,
            transfer: None,
            anonymous: None,
            username: None,
            password: None,
            folder: None,
            stream: None,
            content: None,
            picture_interval_seconds: None,
            schedule: None,
        }
    }
}

impl std::fmt::Debug for CameraFtpPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CameraFtpPatch")
            .field("enabled", &self.enabled)
            .field("server", &self.server)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("username", &self.username.as_ref().map(|_| "<set>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("folder", &self.folder)
            .field("stream", &self.stream)
            .field("content", &self.content)
            .field("schedule", &self.schedule.as_ref().map(Vec::len))
            .finish_non_exhaustive()
    }
}

// --------------------------------------------------------- the hub's own email

/// How the hub reaches its mail server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SmtpSecurity {
    /// TLS from the first byte (port 465).
    Tls,
    /// Plain, then `STARTTLS` (port 587); refused if the server can't.
    Starttls,
    /// No encryption: only for a mail relay on the home network.
    None,
}

/// The intervals the hub's own mail offers (seconds): at most one mail per
/// camera this often, like Reolink's.
pub const HUB_INTERVALS: [u32; 6] = [30, 60, 300, 600, 1800, 3600];
pub const DEFAULT_HUB_INTERVAL: u32 = 300;
/// Recipients of the hub's mail.
pub const MAX_RECIPIENTS: usize = 5;
/// Like push alerts through the relay (`contracts/push.md`): at most this
/// many mails a minute and a day, whatever the cameras.
pub const MAILS_PER_MINUTE: usize = 20;
pub const MAILS_PER_DAY: usize = 500;

/// One camera's mail: which detections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubEmailCamera {
    pub camera_id: String,
    pub kinds: Vec<Detection>,
}

/// `GET /v1/hub/email`: the hub mails alerts itself, for the cameras and
/// detections chosen, with the event's picture.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubEmail {
    /// This hub can mail (the hub inside the app in Phone only can't: it
    /// runs only while the app does).
    pub available: bool,
    pub enabled: bool,
    pub server: String,
    pub port: u16,
    pub security: SmtpSecurity,
    /// Empty: the server takes mail without a login.
    pub username: String,
    pub has_password: bool,
    pub from: String,
    pub recipients: Vec<String>,
    pub interval_seconds: u32,
    pub picture: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<QuietHours>,
    pub cameras: Vec<HubEmailCamera>,
    #[serde(with = "crate::time::option")]
    pub last_sent_at: Option<DateTime<Utc>>,
    /// The last alert mail's failure (a [`TestOutcome`] reason), cleared by
    /// the next one that goes.
    pub last_error: Option<String>,
}

impl std::fmt::Debug for HubEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubEmail")
            .field("enabled", &self.enabled)
            .field("server", &self.server)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("hasPassword", &self.has_password)
            .field("recipients", &self.recipients.len())
            .field("cameras", &self.cameras.len())
            .finish_non_exhaustive()
    }
}

/// `PUT /v1/hub/email`: the whole settings.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HubEmailRequest {
    pub enabled: bool,
    pub server: String,
    pub port: u16,
    pub security: SmtpSecurity,
    #[serde(default)]
    pub username: String,
    /// Write-only: absent keeps the saved one, `""` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    pub from: String,
    pub recipients: Vec<String>,
    pub interval_seconds: u32,
    pub picture: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<QuietHours>,
    pub cameras: Vec<HubEmailCamera>,
}

impl std::fmt::Debug for HubEmailRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubEmailRequest")
            .field("enabled", &self.enabled)
            .field("server", &self.server)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("recipients", &self.recipients.len())
            .field("cameras", &self.cameras.len())
            .finish_non_exhaustive()
    }
}

/// A mail server on the home network: a private, link-local or loopback
/// address, or a name only the home network knows (`localhost`, `.local`,
/// `.lan`, `.home.arpa`).
pub fn on_home_network(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => {
            let name = host.to_ascii_lowercase();
            name == "localhost" || [".local", ".lan", ".home.arpa"].iter().any(|s| name.ends_with(s))
        }
    }
}

impl HubEmailRequest {
    /// Why it can't be saved (`Ok` when it can). Cameras are the hub's to
    /// check.
    pub fn validate(&self) -> Result<(), String> {
        if !self.server.is_empty() && !looks_like_host(&self.server) {
            return Err("the server is a host name or address".into());
        }
        // A login never crosses the internet unencrypted.
        if self.security == SmtpSecurity::None && !self.username.is_empty() && !on_home_network(&self.server) {
            return Err("a login without encryption only to a server on the home network".into());
        }
        if self.port == 0 {
            return Err("port".into());
        }
        if !plain_text(&self.username, 254) || self.password.as_ref().is_some_and(|p| !plain_text(p, 254)) {
            return Err("the login is too long or has a line break".into());
        }
        if !self.from.is_empty() && !looks_like_address(&self.from) {
            return Err("from isn't an address".into());
        }
        if self.recipients.len() > MAX_RECIPIENTS {
            return Err(format!("at most {MAX_RECIPIENTS} recipients"));
        }
        if self.recipients.iter().any(|r| !looks_like_address(r)) {
            return Err("a recipient isn't an address".into());
        }
        if !HUB_INTERVALS.contains(&self.interval_seconds) {
            return Err("interval".into());
        }
        if let Some(h) = &self.quiet_hours {
            crate::access::validate_hours(h)?;
        }
        let mut ids = BTreeSet::new();
        if self.cameras.iter().any(|c| !ids.insert(c.camera_id.as_str())) {
            return Err("a camera twice".into());
        }
        if self.enabled && (self.server.is_empty() || self.from.is_empty() || self.recipients.is_empty()) {
            return Err("a server, a sender and a recipient first".into());
        }
        Ok(())
    }
}

/// Whether the hub mails an alert for `kind` on `camera_id` at `at`, by its
/// settings. (Home and Away are the alert pipeline's, as for pushes.) In
/// quiet hours only doorbell rings are mailed: a mail makes no sound, and
/// someone at the door is worth knowing about.
pub fn mails(
    enabled: bool,
    cameras: &[HubEmailCamera],
    quiet: Option<&QuietHours>,
    camera_id: &str,
    kind: Detection,
    at: DateTime<Utc>,
) -> bool {
    enabled
        && cameras.iter().any(|c| c.camera_id == camera_id && c.kinds.contains(&kind))
        && (kind == Detection::Visitor || !quiet.is_some_and(|h| crate::access::in_hours(h, at)))
}

/// When an alert happened, for a mail: `Sat 17 Oct 2026, 15:04` in the
/// hub's time zone (Home and Away's), or UTC when it can't be read.
pub fn local_text(at: DateTime<Utc>, time_zone: &str) -> String {
    let fallback = || format!("{} UTC", at.format("%a %-d %b %Y, %H:%M"));
    let Ok(tz) = crate::zones::get(time_zone) else {
        return fallback();
    };
    let Ok(ts) = jiff::Timestamp::from_second(at.timestamp()) else {
        return fallback();
    };
    ts.to_zoned(tz).strftime("%a %-d %b %Y, %H:%M").to_string()
}

/// The hub's mail rate: one mail per camera every `interval`, and at most
/// [`MAILS_PER_MINUTE`] and [`MAILS_PER_DAY`] in all. Pure: the time is
/// given.
#[derive(Debug, Default)]
pub struct MailGate {
    last: HashMap<String, DateTime<Utc>>,
    sent: VecDeque<DateTime<Utc>>,
}

impl MailGate {
    /// Whether a mail for `camera_id` may go at `at`; one that may is
    /// counted. A clock that went back lets it go rather than holding mail
    /// until it catches up.
    pub fn allow(&mut self, camera_id: &str, at: DateTime<Utc>, interval: Duration) -> bool {
        self.sent.retain(|t| *t <= at && at - *t < Duration::days(1));
        if self.last.get(camera_id).is_some_and(|t| *t <= at && at - *t < interval) {
            return false;
        }
        let minute = self.sent.iter().filter(|t| at - **t < Duration::minutes(1)).count();
        if minute >= MAILS_PER_MINUTE || self.sent.len() >= MAILS_PER_DAY {
            return false;
        }
        self.last.retain(|_, t| *t <= at && at - *t < Duration::hours(1));
        self.last.insert(camera_id.to_string(), at);
        self.sent.push_back(at);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Weekday::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn email() -> CameraEmail {
        CameraEmail {
            revision: String::new(),
            enabled: true,
            server: "smtp.example.com".into(),
            port: 465,
            tls: true,
            username: "ca**ra@example.com".into(),
            has_password: true,
            sender_name: "Porch".into(),
            recipients: vec!["o***r@example.com".into(), String::new(), String::new()],
            attachment: Some(EmailAttachment::Picture),
            attachments: vec![EmailAttachment::None, EmailAttachment::Picture, EmailAttachment::Video],
            interval_seconds: 300,
            intervals: vec![30, 60, 300, 600, 1800],
            schedule: vec![AlarmWeek::always(Trigger::Motion), AlarmWeek::never(Trigger::Person)],
            masked: true,
        }
        .sealed()
    }

    fn email_patch(e: &CameraEmail) -> CameraEmailPatch {
        CameraEmailPatch {
            revision: e.revision.clone(),
            enabled: None,
            server: None,
            port: None,
            tls: None,
            username: None,
            password: None,
            sender_name: None,
            recipients: None,
            attachment: None,
            interval_seconds: None,
            schedule: None,
        }
    }

    #[test]
    fn weeks_are_168_hours_of_zeros_and_ones() {
        assert!(AlarmWeek::always(Trigger::Timer).valid());
        assert_eq!(AlarmWeek::always(Trigger::Motion).count(), 168);
        assert!(!valid_week(&"1".repeat(167)));
        assert!(!valid_week(&format!("{}2", "1".repeat(167))));
    }

    #[test]
    fn email_patches_are_checked_against_what_the_camera_has() {
        let e = email();
        let mut p = email_patch(&e);
        assert_eq!(e.check(&p), Ok(()));
        p.revision = "stale".into();
        assert_eq!(e.check(&p), Err(DriverError::SettingChanged));

        let mut p = email_patch(&e);
        p.server = Some("smtp://x".into());
        assert!(matches!(e.check(&p), Err(DriverError::InvalidSetting(_))));
        let mut p = email_patch(&e);
        p.recipients = Some(vec![None, Some("me@example.com".into())]);
        assert!(matches!(e.check(&p), Err(DriverError::InvalidSetting(_))), "one per slot");
        p.recipients = Some(vec![None, Some("not an address".into()), Some(String::new())]);
        assert!(matches!(e.check(&p), Err(DriverError::InvalidSetting(_))));
        p.recipients = Some(vec![None, Some("me@example.com".into()), Some(String::new())]);
        assert_eq!(e.check(&p), Ok(()));
        let mut p = email_patch(&e);
        p.sender_name = Some("Porch\r\nBcc: x@y.z".into());
        assert!(matches!(e.check(&p), Err(DriverError::InvalidSetting(_))), "no header injection");
        let mut p = email_patch(&e);
        p.interval_seconds = Some(45);
        assert!(matches!(e.check(&p), Err(DriverError::InvalidSetting(_))));
        let mut p = email_patch(&e);
        p.schedule = Some(vec![AlarmWeek::always(Trigger::Vehicle)]);
        assert!(
            matches!(e.check(&p), Err(DriverError::Unsupported(_))),
            "no vehicles on this camera"
        );
        // Turned on with nowhere to send to; a reset camera's state (on, no
        // server) can be written back.
        let mut off = e.clone();
        off.enabled = false;
        let off = off.sealed();
        let mut p = email_patch(&off);
        p.enabled = Some(true);
        p.server = Some(String::new());
        assert!(matches!(off.check(&p), Err(DriverError::InvalidSetting(_))));
        let mut p = email_patch(&e);
        p.server = Some(String::new());
        assert_eq!(e.check(&p), Ok(()), "as after a reset");
        assert!(!e.applied(&p).in_use());
        assert!(e.in_use());
    }

    #[test]
    fn masked_fields_are_kept_unless_replaced() {
        let e = email();
        let mut p = email_patch(&e);
        p.recipients = Some(vec![None, Some("me@example.com".into()), None]);
        p.schedule = Some(vec![AlarmWeek::always(Trigger::Person)]);
        let want = e.applied(&p);
        assert_eq!(want.recipients[0], "o***r@example.com", "the masked slot stays");
        assert_eq!(want.recipients[1], "me@example.com");
        assert_eq!(want.schedule[0], AlarmWeek::always(Trigger::Motion), "motion untouched");
        assert_eq!(want.schedule[1], AlarmWeek::always(Trigger::Person));
        // Read back masked, it still shows the patch.
        let mut read = want.clone();
        read.recipients[1] = "m***e@example.com".into();
        assert!(read.shows(&p));
        read.recipients[1] = String::new();
        assert!(!read.shows(&p), "the slot didn't take");
        // The password: only set or not.
        let mut p = email_patch(&e);
        p.password = Some(String::new());
        assert!(!e.shows(&p));
        assert!(!e.applied(&p).has_password);
    }

    #[test]
    fn passwords_never_show_in_debug_output() {
        let e = email();
        let mut p = email_patch(&e);
        p.password = Some("hunter2-secret".into());
        p.username = Some("login@example.com".into());
        let shown = format!("{p:?} {e:?}");
        assert!(!shown.contains("hunter2-secret") && !shown.contains("login@example.com"));
        let ftp_patch = CameraFtpPatch {
            password: Some("hunter2-secret".into()),
            ..CameraFtpPatch::off("r")
        };
        assert!(!format!("{ftp_patch:?}").contains("hunter2-secret"));
        let req = HubEmailRequest {
            enabled: true,
            server: "smtp.example.com".into(),
            port: 587,
            security: SmtpSecurity::Starttls,
            username: "hub@example.com".into(),
            password: Some("hunter2-secret".into()),
            from: "hub@example.com".into(),
            recipients: vec!["me@example.com".into()],
            interval_seconds: 300,
            picture: true,
            quiet_hours: None,
            cameras: vec![],
        };
        assert!(!format!("{req:?}").contains("hunter2-secret"));
    }

    fn ftp() -> CameraFtp {
        CameraFtp {
            revision: String::new(),
            enabled: false,
            server: String::new(),
            port: 21,
            security: FtpSecurity::Ftps,
            securities: vec![FtpSecurity::Ftp, FtpSecurity::Ftps],
            transfer: FtpTransfer::Auto,
            anonymous: false,
            username: String::new(),
            has_password: false,
            folder: String::new(),
            stream: StreamId::Main,
            streams: vec![StreamId::Main, StreamId::Sub],
            content: FtpContent::VideoAndPictures,
            contents: vec![FtpContent::VideoAndPictures, FtpContent::Video, FtpContent::Pictures],
            picture_interval_seconds: 60,
            picture_intervals: vec![2, 5, 10, 60],
            schedule: vec![AlarmWeek::always(Trigger::Motion), AlarmWeek::never(Trigger::Timer)],
            masked: true,
            cloud_recording: false,
        }
        .sealed()
    }

    #[test]
    fn ftp_patches_are_checked() {
        let f = ftp();
        let mut p = CameraFtpPatch::off(&f.revision);
        p.enabled = Some(true);
        assert!(matches!(f.check(&p), Err(DriverError::InvalidSetting(_))), "no server yet");
        p.server = Some("nas.local".into());
        p.folder = Some("cams/porch".into());
        p.content = Some(FtpContent::Video);
        p.stream = Some(StreamId::Sub);
        p.schedule = Some(vec![AlarmWeek::always(Trigger::Timer)]);
        assert_eq!(f.check(&p), Ok(()));
        let after = f.applied(&p);
        assert!(after.in_use() && after.schedule[1] == AlarmWeek::always(Trigger::Timer));
        for bad in ["/cams", "cams/", "a\\b", "a/../b", "a//b"] {
            p.folder = Some(bad.into());
            assert!(matches!(f.check(&p), Err(DriverError::InvalidSetting(_))), "{bad}");
        }
        p.folder = None;
        p.picture_interval_seconds = Some(7);
        assert!(matches!(f.check(&p), Err(DriverError::InvalidSetting(_))));
    }

    #[test]
    fn the_cloud_recording_flag_isnt_part_of_the_revision() {
        let f = ftp();
        let mut used = f.clone();
        used.cloud_recording = true;
        assert_eq!(used.sealed().revision, f.revision);
    }

    #[test]
    fn hub_settings_validate() {
        let mut req = HubEmailRequest {
            enabled: true,
            server: "smtp.example.com".into(),
            port: 587,
            security: SmtpSecurity::Starttls,
            username: String::new(),
            password: None,
            from: "hub@example.com".into(),
            recipients: vec!["me@example.com".into()],
            interval_seconds: 300,
            picture: true,
            quiet_hours: None,
            cameras: vec![HubEmailCamera {
                camera_id: "c1".into(),
                kinds: vec![Detection::Person],
            }],
        };
        assert_eq!(req.validate(), Ok(()));
        req.recipients = vec!["me@example.com\r\nBcc: x@y.z".into()];
        assert!(req.validate().is_err(), "no header injection");
        req.recipients = vec![];
        assert!(req.validate().is_err(), "on with no one to mail");
        req.enabled = false;
        assert_eq!(req.validate(), Ok(()));
        req.interval_seconds = 1;
        assert!(req.validate().is_err());
        req.interval_seconds = 60;
        req.cameras.push(req.cameras[0].clone());
        assert!(req.validate().is_err(), "a camera twice");
        req.cameras.pop();
        // No encryption: a login only to a server at home.
        req.security = SmtpSecurity::None;
        req.username = "hub".into();
        assert!(req.validate().is_err());
        for home in ["192.168.1.10", "10.0.0.2", "127.0.0.1", "nas.local", "mail.home.arpa", "[fd00::1]"] {
            req.server = home.into();
            assert_eq!(req.validate(), Ok(()), "{home}");
        }
        req.server = "8.8.8.8".into();
        assert!(req.validate().is_err());
        req.username = String::new();
        assert_eq!(req.validate(), Ok(()), "no login, nothing to protect");
    }

    #[test]
    fn mail_follows_the_cameras_kinds_and_quiet_hours() {
        let cams = [HubEmailCamera {
            camera_id: "porch".into(),
            kinds: vec![Detection::Person, Detection::Visitor],
        }];
        let at = utc("2026-10-12T03:00:00Z"); // 23:00 in New York
        assert!(mails(true, &cams, None, "porch", Detection::Person, at));
        assert!(!mails(false, &cams, None, "porch", Detection::Person, at), "off");
        assert!(!mails(true, &cams, None, "porch", Detection::Motion, at), "not chosen");
        assert!(!mails(true, &cams, None, "garage", Detection::Person, at), "another camera");
        let nights = QuietHours {
            days: vec![Mon, Tue, Wed, Thu, Fri, Sat, Sun],
            start: "22:00".into(),
            end: "07:00".into(),
            time_zone: "America/New_York".into(),
        };
        assert!(!mails(true, &cams, Some(&nights), "porch", Detection::Person, at), "quiet");
        assert!(mails(true, &cams, Some(&nights), "porch", Detection::Visitor, at), "a ring still");
        // Midnight, and after the night.
        assert!(!mails(
            true,
            &cams,
            Some(&nights),
            "porch",
            Detection::Person,
            utc("2026-10-12T04:00:00Z")
        ));
        assert!(mails(
            true,
            &cams,
            Some(&nights),
            "porch",
            Detection::Person,
            utc("2026-10-12T11:00:00Z")
        ));
        // DST: Paris on 2026-10-25, 07:00 CET is 06:00 UTC.
        let paris = QuietHours {
            time_zone: "Europe/Paris".into(),
            ..nights
        };
        assert!(!mails(
            true,
            &cams,
            Some(&paris),
            "porch",
            Detection::Person,
            utc("2026-10-25T05:59:00Z")
        ));
        assert!(mails(
            true,
            &cams,
            Some(&paris),
            "porch",
            Detection::Person,
            utc("2026-10-25T06:00:00Z")
        ));
    }

    #[test]
    fn mail_times_are_local() {
        let at = utc("2026-10-17T19:04:30Z");
        assert_eq!(local_text(at, "America/New_York"), "Sat 17 Oct 2026, 15:04");
        assert_eq!(local_text(at, "Mars/Olympus"), "Sat 17 Oct 2026, 19:04 UTC");
        // The night DST ends in Paris: 02:30 happens twice; each is its own.
        assert_eq!(local_text(utc("2026-10-25T00:30:00Z"), "Europe/Paris"), "Sun 25 Oct 2026, 02:30");
        assert_eq!(local_text(utc("2026-10-25T01:30:00Z"), "Europe/Paris"), "Sun 25 Oct 2026, 02:30");
    }

    #[test]
    fn the_gate_holds_a_camera_for_its_interval_and_caps_the_hub() {
        let mut gate = MailGate::default();
        let t0 = utc("2026-10-17T12:00:00Z");
        let five = Duration::minutes(5);
        assert!(gate.allow("porch", t0, five));
        assert!(!gate.allow("porch", t0 + Duration::seconds(299), five));
        assert!(gate.allow("garage", t0 + Duration::seconds(1), five), "per camera");
        assert!(gate.allow("porch", t0 + five, five));
        // A clock set back lets mail through.
        assert!(gate.allow("porch", t0 - Duration::hours(1), five));

        // At most 20 a minute across cameras.
        let mut gate = MailGate::default();
        let n = (0..30)
            .filter(|i| gate.allow(&format!("c{i}"), t0 + Duration::seconds(*i), Duration::seconds(30)))
            .count();
        assert_eq!(n, MAILS_PER_MINUTE);
        assert!(gate.allow("late", t0 + Duration::seconds(61), Duration::seconds(30)));

        // And 500 a day.
        let mut gate = MailGate::default();
        let sent = (0..600)
            .filter(|i| gate.allow("c", t0 + Duration::minutes(*i), Duration::seconds(30)))
            .count();
        assert_eq!(sent, MAILS_PER_DAY);
        assert!(gate.allow("c", t0 + Duration::days(1), Duration::seconds(30)), "a day later");
    }
}
