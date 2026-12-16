//! Camera administration (`contracts/hub-api.md`, "Camera administration"):
//! the camera's users and passwords, its clock and time zone, its firmware,
//! restarts and factory resets. Advanced network settings are
//! [`crate::network`].
//!
//! Passwords are write-only: nothing here serializes one back, and their
//! `Debug` hides them. The hub's own login is protected: the hub never
//! deletes it, and its password changes only through
//! `POST /v1/cameras/{id}/secure`, which sets a strong one the hub makes
//! itself ([`strong_password`]).

use std::fmt;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::detection::revision;
use crate::driver::DriverError;
use crate::ptz::Bounds;
use crate::random::Random;

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

fn unsupported(what: &str) -> DriverError {
    DriverError::Unsupported(what.into())
}

/// Why the hub won't do something to a camera's users: an API error code
/// (`409`) and its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: &'static str,
}

// ------------------------------------------------------------------ users

/// What one of the camera's users may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UserLevel {
    /// Everything, settings and users included.
    Admin,
    /// Watch only.
    Guest,
}

impl UserLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Guest => "guest",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "admin" => Some(Self::Admin),
            "guest" | "user" => Some(Self::Guest),
            _ => None,
        }
    }
}

/// One of the camera's own users (never its password).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraUser {
    pub name: String,
    pub level: UserLevel,
    /// The account the hub logs in with: never deleted, and its password
    /// changes only through "Secure this camera".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hub: bool,
}

/// `GET /v1/cameras/{id}/users`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraUsers {
    pub users: Vec<CameraUser>,
    /// Levels a new user can have.
    pub levels: Vec<UserLevel>,
    /// How long a user name and a password may be, in characters.
    pub name_length: Bounds,
    pub password_length: Bounds,
    /// The hub logs in with the camera's factory password (none): the app
    /// offers "Secure this camera". The hub's, not the camera's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub factory_password: bool,
}

/// `POST /v1/cameras/{id}/users`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCameraUser {
    pub name: String,
    pub password: String,
    pub level: UserLevel,
}

impl fmt::Debug for NewCameraUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewCameraUser")
            .field("name", &self.name)
            .field("level", &self.level)
            .finish_non_exhaustive()
    }
}

/// `PUT /v1/cameras/{id}/users/{name}/password`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PasswordRequest {
    pub password: String,
}

impl fmt::Debug for PasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordRequest").finish_non_exhaustive()
    }
}

/// A user name the hub creates: letters, digits, `.`, `_` and `-`. The
/// camera's own users may have other names; they can still be deleted.
pub fn valid_user_name(name: &str, length: Bounds) -> bool {
    let n = name.chars().count() as i64;
    length.accepts(n) && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A password a person typed: printable ASCII without spaces (what every
/// camera interface takes: its web page, RTSP, ONVIF, Baichuan), within the
/// camera's length.
pub fn valid_password(password: &str, length: Bounds) -> bool {
    let n = password.chars().count() as i64;
    length.accepts(n) && password.chars().all(|c| c.is_ascii_graphic())
}

/// Characters of a password the hub makes: letters and digits, which every
/// interface takes as they are (no escaping in RTSP or XML).
const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// How long a password the hub makes is: 24 of 62 characters, about 142
/// bits, under Reolink's 31.
pub const STRONG_LENGTH: usize = 24;

/// A random password of `len` letters and digits with at least one
/// capital, one small letter and one digit (some firmware asks for mixed
/// characters). Each character is drawn without bias (rejection sampling).
pub fn strong_password(rng: &dyn Random, len: usize) -> String {
    let len = len.max(3);
    loop {
        let mut out = String::with_capacity(len);
        while out.len() < len {
            let mut buf = [0u8; 32];
            rng.fill(&mut buf);
            for b in buf {
                // 248 = 4 × 62: bytes past it would favour the first letters.
                if b < 248 && out.len() < len {
                    out.push(ALPHABET[usize::from(b) % ALPHABET.len()] as char);
                }
            }
        }
        let has = |f: fn(&char) -> bool| out.chars().any(|c| f(&c));
        if has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase) && has(char::is_ascii_digit) {
            return out;
        }
    }
}

impl CameraUsers {
    pub fn user(&self, name: &str) -> Option<&CameraUser> {
        self.users.iter().find(|u| u.name == name)
    }

    pub fn hub_user(&self) -> Option<&CameraUser> {
        self.users.iter().find(|u| u.hub)
    }

    /// A new user: a name the hub can make that no user has (the camera
    /// compares names without case), a level the camera offers, a password
    /// within its rules.
    pub fn check_new(&self, new: &NewCameraUser) -> Result<(), DriverError> {
        if !valid_user_name(&new.name, self.name_length) {
            return Err(invalid("a user name is letters, digits, . _ or -, within the camera's length"));
        }
        if self.users.iter().any(|u| u.name.eq_ignore_ascii_case(&new.name)) {
            return Err(invalid("a user with this name exists"));
        }
        if !self.levels.contains(&new.level) {
            return Err(unsupported("this level"));
        }
        if !valid_password(&new.password, self.password_length) {
            return Err(invalid(
                "a password is printable characters without spaces, within the camera's length",
            ));
        }
        Ok(())
    }

    /// Deleting `name`: never the hub's login, nor the last admin.
    pub fn refuse_delete(&self, name: &str) -> Option<Refusal> {
        let user = self.user(name)?;
        if user.hub {
            return Some(Refusal {
                code: "hub_login",
                message: "the hub logs in with this user",
            });
        }
        let admins = self.users.iter().filter(|u| u.level == UserLevel::Admin).count();
        (user.level == UserLevel::Admin && admins <= 1).then_some(Refusal {
            code: "last_admin",
            message: "the camera needs an admin",
        })
    }

    /// A new password for `name` typed by someone: never the hub's login
    /// (that goes through "Secure this camera").
    pub fn refuse_password(&self, name: &str) -> Option<Refusal> {
        self.user(name)?.hub.then_some(Refusal {
            code: "hub_login",
            message: "the hub's login gets a new password through Secure",
        })
    }
}

// ------------------------------------------------------------------- time

/// How the camera shows hours on its picture and in its own apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HourFormat {
    #[serde(rename = "24h")]
    H24,
    #[serde(rename = "12h")]
    H12,
}

/// The order of the date on the camera's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFormat {
    /// Day, month, year.
    #[serde(rename = "DMY")]
    Dmy,
    #[serde(rename = "MDY")]
    Mdy,
    #[serde(rename = "YMD")]
    Ymd,
}

/// When daylight saving time starts or ends: the `week`th `weekday` of
/// `month` (week 5 is the last; weekday 0 is Sunday), at `hour:minute` of
/// the camera's local time (standard time for the start, summer time for
/// the end, as POSIX time zones say).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DstMoment {
    pub month: u8,
    pub week: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next.and_then(|d| d.pred_opt()).map_or(28, |d| d.day())
}

impl DstMoment {
    pub fn valid(&self) -> bool {
        (1..=12).contains(&self.month) && (1..=5).contains(&self.week) && self.weekday <= 6 && self.hour <= 23 && self.minute <= 59
    }

    /// Its day in `year`.
    pub fn date_in(&self, year: i32) -> Option<NaiveDate> {
        if !self.valid() {
            return None;
        }
        let month = u32::from(self.month);
        let first = NaiveDate::from_ymd_opt(year, month, 1)?;
        let first_weekday = first.weekday().num_days_from_sunday();
        let first_match = 1 + (u32::from(self.weekday) + 7 - first_weekday) % 7;
        let days = days_in_month(year, month);
        let mut day = first_match + 7 * (u32::from(self.week) - 1);
        if self.week == 5 || day > days {
            day = first_match + 7 * ((days - first_match) / 7);
        }
        NaiveDate::from_ymd_opt(year, month, day)
    }

    /// Its local time in `year`.
    pub fn local_in(&self, year: i32) -> Option<NaiveDateTime> {
        self.date_in(year)?.and_hms_opt(u32::from(self.hour), u32::from(self.minute), 0)
    }

    /// The rule that gives `local` (week 5 when it's the month's last such
    /// day): how a zone's transition becomes the camera's rule.
    pub fn of(local: NaiveDateTime) -> Self {
        let day = local.day();
        let days = days_in_month(local.year(), local.month());
        Self {
            month: local.month() as u8,
            week: if day + 7 > days { 5 } else { ((day - 1) / 7 + 1) as u8 },
            weekday: local.weekday().num_days_from_sunday() as u8,
            hour: local.hour() as u8,
            minute: local.minute() as u8,
        }
    }
}

/// Daylight saving time as the camera applies it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Dst {
    pub enabled: bool,
    /// How far clocks go forward (60 almost everywhere).
    pub offset_minutes: i32,
    pub start: DstMoment,
    pub end: DstMoment,
}

/// `GET /v1/cameras/{id}/time`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraTime {
    pub revision: String,
    /// The camera's standard time, minutes east of UTC (New York: -300).
    pub utc_offset_minutes: i32,
    /// The offsets the camera takes.
    pub offsets: Bounds,
    /// Absent when the camera has no daylight saving settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dst: Option<Dst>,
    /// How far daylight saving may move clocks, in minutes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dst_offsets: Vec<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hour_format: Option<HourFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_format: Option<DateFormat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub date_formats: Vec<DateFormat>,
    /// The camera's clock when it was read: its local time. Not part of the
    /// revision, nor are the fields after it.
    pub local_time: NaiveDateTime,
    /// The camera says daylight saving time is on now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dst_now: Option<bool>,
    /// The camera's clock minus the hub's (seconds), its zone applied; the
    /// hub fills it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drift_seconds: Option<i64>,
    /// The camera sets its clock from a time server (the `time` settings
    /// section has the server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ntp: Option<bool>,
    // Camera time from the hub (2026-10-17, ADR 0043).
    /// The hub keeps this camera in step with its own zone (the hub fills it
    /// in; not part of the revision).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<crate::hub_time::ZoneFollow>,
}

/// `PUT /v1/cameras/{id}/time`: what's left out stays. The camera's clock
/// is set from the hub's with every write, in the zone it ends up in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CameraTimePatch {
    pub revision: String,
    /// An IANA time zone (`America/New_York`): its standard offset and this
    /// year's daylight saving rule. Not with `utcOffsetMinutes` or `dst`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_minutes: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dst: Option<Dst>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hour_format: Option<HourFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_format: Option<DateFormat>,
}

/// A zone's standard offset (minutes east) and, when it has one, its
/// daylight saving rule as a camera takes it, from the transitions of the
/// year `now` is in (the hub's time zone database, jiff).
pub fn zone_rules(zone: &str, now: DateTime<Utc>) -> Result<(i32, Option<Dst>), DriverError> {
    use jiff::Timestamp;
    let tz = crate::zones::get(zone).map_err(|_| invalid("unknown time zone"))?;
    let year = now.year();
    let from = Timestamp::from_second(
        NaiveDate::from_ymd_opt(year, 1, 1)
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map_or(0, |d| d.and_utc().timestamp()),
    )
    .map_err(|_| invalid("year out of range"))?;
    let to = NaiveDate::from_ymd_opt(year + 1, 1, 1)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map_or(i64::MAX, |d| d.and_utc().timestamp());
    let minutes = |o: jiff::tz::Offset| o.seconds() / 60;
    let local =
        |ts: Timestamp, offset_secs: i32| DateTime::from_timestamp(ts.as_second() + i64::from(offset_secs), 0).map(|d| d.naive_utc());
    let mut start = None;
    let mut end = None;
    for t in tz.following(from) {
        if t.timestamp().as_second() >= to {
            break;
        }
        let before = tz.to_offset(Timestamp::from_second(t.timestamp().as_second() - 1).unwrap_or(t.timestamp()));
        let after = t.offset();
        if after.seconds() > before.seconds() && start.is_none() {
            start = Some((t.timestamp(), before, after));
        } else if after.seconds() < before.seconds() && end.is_none() {
            end = Some((t.timestamp(), before, after));
        }
        if start.is_some() && end.is_some() {
            break;
        }
    }
    match (start, end) {
        (Some((s_at, std, summer)), Some((e_at, summer_e, _))) => {
            let (Some(s_local), Some(e_local)) = (local(s_at, std.seconds()), local(e_at, summer_e.seconds())) else {
                return Err(invalid("time zone out of range"));
            };
            Ok((
                minutes(std),
                Some(Dst {
                    enabled: true,
                    offset_minutes: minutes(summer) - minutes(std),
                    start: DstMoment::of(s_local),
                    end: DstMoment::of(e_local),
                }),
            ))
        }
        // No summer time this year (or only a one-off change): its offset now.
        _ => {
            let ts = Timestamp::from_second(now.timestamp()).map_err(|_| invalid("time out of range"))?;
            Ok((minutes(tz.to_offset(ts)), None))
        }
    }
}

impl CameraTimePatch {
    /// The patch without its zone: the zone's offset and rule in their
    /// place (`current` keeps its DST moments when the zone has none, only
    /// switched off).
    pub fn resolve(&self, current: &CameraTime, now: DateTime<Utc>) -> Result<Self, DriverError> {
        let Some(zone) = &self.zone else {
            return Ok(self.clone());
        };
        if self.utc_offset_minutes.is_some() || self.dst.is_some() {
            return Err(invalid("a zone, or an offset and DST, not both"));
        }
        let (offset, dst) = zone_rules(zone, now)?;
        let dst = match (dst, current.dst) {
            (Some(d), Some(_)) => Some(d),
            (None, Some(c)) => Some(Dst { enabled: false, ..c }),
            (Some(_), None) => return Err(unsupported("daylight saving time")),
            (None, None) => None,
        };
        Ok(Self {
            zone: None,
            utc_offset_minutes: Some(offset),
            dst,
            ..self.clone()
        })
    }
}

impl CameraTime {
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        let settings = Self {
            local_time: NaiveDateTime::default(),
            dst_now: None,
            drift_seconds: None,
            ntp: None,
            follows: None,
            ..self.clone()
        };
        self.revision = revision(&settings);
        self
    }

    /// `patch` (without a zone) checked against what the camera takes.
    pub fn check(&self, patch: &CameraTimePatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if patch.zone.is_some() {
            return Err(invalid("resolve the zone first"));
        }
        if let Some(m) = patch.utc_offset_minutes
            && (!self.offsets.accepts(i64::from(m)) || m % 15 != 0)
        {
            return Err(invalid("an offset is whole quarter hours the camera takes"));
        }
        if let Some(d) = &patch.dst {
            if self.dst.is_none() {
                return Err(unsupported("daylight saving time"));
            }
            if !self.dst_offsets.is_empty() && !self.dst_offsets.contains(&d.offset_minutes) {
                return Err(invalid("a daylight saving offset the camera takes"));
            }
            if !d.start.valid() || !d.end.valid() {
                return Err(invalid(
                    "daylight saving starts and ends on a month, week 1-5, weekday 0-6 and a time",
                ));
            }
            if (d.start.month, d.start.week, d.start.weekday) == (d.end.month, d.end.week, d.end.weekday) {
                return Err(invalid("daylight saving starts and ends on different days"));
            }
        }
        if patch.hour_format.is_some() && self.hour_format.is_none() {
            return Err(unsupported("the hour format"));
        }
        if let Some(f) = patch.date_format
            && !self.date_formats.contains(&f)
        {
            return Err(unsupported("this date format"));
        }
        Ok(())
    }

    /// The settings after `patch` (without a zone); the clock as it was.
    pub fn applied(&self, patch: &CameraTimePatch) -> Self {
        Self {
            utc_offset_minutes: patch.utc_offset_minutes.unwrap_or(self.utc_offset_minutes),
            dst: patch.dst.or(self.dst),
            hour_format: patch.hour_format.or(self.hour_format),
            date_format: patch.date_format.or(self.date_format),
            ..self.clone()
        }
        .sealed()
    }

    /// Whether `after` (read back) has what `patch` asked for.
    pub fn shows(&self, patch: &CameraTimePatch) -> bool {
        patch.utc_offset_minutes.is_none_or(|m| m == self.utc_offset_minutes)
            && patch.dst.is_none_or(|d| self.dst == Some(d))
            && patch.hour_format.is_none_or(|f| self.hour_format == Some(f))
            && patch.date_format.is_none_or(|f| self.date_format == Some(f))
    }

    /// Daylight saving time is on at `at`, by the camera's rule.
    pub fn dst_at(&self, at: DateTime<Utc>) -> bool {
        let Some(dst) = self.dst.filter(|d| d.enabled) else {
            return false;
        };
        let std = Duration::minutes(i64::from(self.utc_offset_minutes));
        let summer = std + Duration::minutes(i64::from(dst.offset_minutes));
        let year = (at.naive_utc() + std).year();
        let (Some(start), Some(end)) = (dst.start.local_in(year), dst.end.local_in(year)) else {
            return false;
        };
        let (start, end) = (start - std, end - summer);
        let t = at.naive_utc();
        if start < end {
            start <= t && t < end
        } else {
            // The southern hemisphere: summer spans the new year.
            t >= start || t < end
        }
    }

    /// The camera's offset from UTC at `at`, minutes.
    pub fn offset_at(&self, at: DateTime<Utc>) -> i32 {
        self.utc_offset_minutes
            + if self.dst_at(at) {
                self.dst.map_or(0, |d| d.offset_minutes)
            } else {
                0
            }
    }

    /// What the camera's clock should say at `at`.
    pub fn local_at(&self, at: DateTime<Utc>) -> NaiveDateTime {
        at.naive_utc() + Duration::minutes(i64::from(self.offset_at(at)))
    }

    /// How far the camera's clock (as read at `read_at`) is from what it
    /// should say, in seconds (positive: fast).
    pub fn drift_at(&self, read_at: DateTime<Utc>) -> i64 {
        (self.local_time - self.local_at(read_at)).num_seconds()
    }
}

// --------------------------------------------------------------- firmware

/// `GET /v1/cameras/{id}/firmware`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Firmware {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The camera can ask its maker's servers whether there's a newer
    /// firmware (only when someone asks: `POST …/firmware/check`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub online_check: bool,
    /// The camera takes a firmware file sent through the hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub upload: bool,
    /// The file extensions it takes (`pak`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_types: Vec<String>,
    /// The last online check, as the hub remembers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<FirmwareCheck>,
    /// A file the hub sent is installing; the camera restarts when it's done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installing: Option<FirmwareInstall>,
}

/// `POST /v1/cameras/{id}/firmware/check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareCheck {
    #[serde(with = "crate::time")]
    pub checked_at: DateTime<Utc>,
    /// Absent: the camera couldn't tell (its maker's servers didn't answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// Where a firmware the hub sends is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallState {
    /// The hub is sending the file.
    Sending,
    /// The camera has it and installs it (it restarts by itself).
    Installing,
    /// The camera refused it or stopped answering while it was sent.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareInstall {
    pub file: String,
    pub state: InstallState,
    #[serde(with = "crate::time")]
    pub since: DateTime<Utc>,
}

/// The largest firmware file the hub sends on (Reolink's are 10-60 MB).
pub const FIRMWARE_MAX_BYTES: usize = 128 << 20;
/// Anything smaller isn't a camera's firmware.
pub const FIRMWARE_MIN_BYTES: usize = 64 << 10;

/// A firmware file the camera may take: a plain name (no folders, no `&`,
/// which Reolink's upload uses as a separator) with one of its extensions,
/// and a believable size.
pub fn check_firmware_file(name: &str, len: usize, file_types: &[String]) -> Result<(), DriverError> {
    let plain = !name.is_empty()
        && name.len() <= 160
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ' | '(' | ')' | '+'));
    if !plain {
        return Err(invalid("a firmware file name is letters, digits and . _ - only"));
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !file_types.iter().any(|t| t.eq_ignore_ascii_case(&ext)) {
        return Err(invalid("not a firmware file for this camera"));
    }
    if !(FIRMWARE_MIN_BYTES..=FIRMWARE_MAX_BYTES).contains(&len) {
        return Err(invalid("a firmware file is 64 KB to 128 MB"));
    }
    Ok(())
}

// ------------------------------------------------------ restart and reset

/// `POST /v1/cameras/{id}/factory-reset`: the camera's id, typed again, so
/// nothing resets a camera by accident.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FactoryResetRequest {
    pub confirm: String,
}

// What the hub can do to a camera's administration (`capabilities.admin`):
// in `camstead-driver-types`, with the rest of `Capabilities`.
pub use camstead_driver_types::api::AdminCaps;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::FakeRandom;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn users() -> CameraUsers {
        CameraUsers {
            users: vec![
                CameraUser {
                    name: "admin".into(),
                    level: UserLevel::Admin,
                    hub: true,
                },
                CameraUser {
                    name: "kid".into(),
                    level: UserLevel::Guest,
                    hub: false,
                },
            ],
            levels: vec![UserLevel::Guest, UserLevel::Admin],
            name_length: Bounds { min: 1, max: 31 },
            password_length: Bounds { min: 6, max: 31 },
            factory_password: false,
        }
    }

    #[test]
    fn strong_passwords_are_long_mixed_and_drawn_fresh() {
        let rng = FakeRandom::new(42);
        let a = strong_password(&rng, STRONG_LENGTH);
        let b = strong_password(&rng, STRONG_LENGTH);
        assert_eq!(a.len(), STRONG_LENGTH);
        assert_ne!(a, b);
        for p in [&a, &b] {
            assert!(p.chars().all(|c| c.is_ascii_alphanumeric()), "{p}");
            assert!(p.chars().any(|c| c.is_ascii_uppercase()) && p.chars().any(|c| c.is_ascii_lowercase()));
            assert!(p.chars().any(|c| c.is_ascii_digit()));
            assert!(valid_password(p, users().password_length));
        }
        // The same seed, the same password: the randomness is injected.
        assert_eq!(strong_password(&FakeRandom::new(42), STRONG_LENGTH), a);
    }

    #[test]
    fn every_character_is_equally_likely() {
        let rng = FakeRandom::new(1);
        let mut counts = std::collections::HashMap::new();
        for _ in 0..400 {
            for c in strong_password(&rng, 31).chars() {
                *counts.entry(c).or_insert(0u32) += 1;
            }
        }
        assert_eq!(counts.len(), 62);
        // 12 400 characters, 200 each on average.
        assert!(counts.values().all(|n| (130..=270).contains(n)), "{counts:?}");
    }

    #[test]
    fn new_users_follow_the_cameras_rules() {
        let u = users();
        let new = |name: &str, password: &str, level| NewCameraUser {
            name: name.into(),
            password: password.into(),
            level,
        };
        assert_eq!(u.check_new(&new("family", "s3cret-pw", UserLevel::Guest)), Ok(()));
        for bad in [
            new("", "s3cret-pw", UserLevel::Guest),
            new("has space", "s3cret-pw", UserLevel::Guest),
            new(&"x".repeat(32), "s3cret-pw", UserLevel::Guest),
            new("Admin", "s3cret-pw", UserLevel::Guest),
            new("family", "short", UserLevel::Guest),
            new("family", "has space1", UserLevel::Guest),
            new("family", "tab\there1", UserLevel::Guest),
            new("family", "émoji-pass", UserLevel::Guest),
            new("family", &"p".repeat(32), UserLevel::Guest),
        ] {
            assert!(matches!(u.check_new(&bad), Err(DriverError::InvalidSetting(_))), "{bad:?}");
        }
        let guests_only = CameraUsers {
            levels: vec![UserLevel::Guest],
            ..u.clone()
        };
        assert!(matches!(
            guests_only.check_new(&new("boss", "s3cret-pw", UserLevel::Admin)),
            Err(DriverError::Unsupported(_))
        ));
        // Passwords never show in logs.
        assert!(!format!("{:?}", new("family", "s3cret-pw", UserLevel::Guest)).contains("s3cret"));
        assert!(
            !format!(
                "{:?}",
                PasswordRequest {
                    password: "s3cret-pw".into()
                }
            )
            .contains("s3cret")
        );
    }

    #[test]
    fn the_hubs_login_and_the_last_admin_stay() {
        let u = users();
        assert_eq!(u.refuse_delete("admin").map(|r| r.code), Some("hub_login"));
        assert_eq!(u.refuse_password("admin").map(|r| r.code), Some("hub_login"));
        assert_eq!(u.refuse_delete("kid"), None);
        assert_eq!(u.refuse_password("kid"), None);
        // Nobody of that name: the camera says so.
        assert_eq!(u.refuse_delete("nobody"), None);
        let mut other = u.clone();
        other.users[0].hub = false;
        other.users[1].hub = true;
        assert_eq!(other.refuse_delete("admin").map(|r| r.code), Some("last_admin"));
        other.users.push(CameraUser {
            name: "second".into(),
            level: UserLevel::Admin,
            hub: false,
        });
        assert_eq!(other.refuse_delete("admin"), None);
    }

    fn time() -> CameraTime {
        // The E1 Pro after a reset (2026-10-17): UTC-8, DST off, US-like
        // start, EU-like end.
        CameraTime {
            revision: String::new(),
            utc_offset_minutes: -480,
            offsets: Bounds { min: -720, max: 780 },
            dst: Some(Dst {
                enabled: false,
                offset_minutes: 60,
                start: DstMoment {
                    month: 3,
                    week: 2,
                    weekday: 0,
                    hour: 2,
                    minute: 0,
                },
                end: DstMoment {
                    month: 10,
                    week: 5,
                    weekday: 0,
                    hour: 2,
                    minute: 0,
                },
            }),
            dst_offsets: vec![60, 120],
            hour_format: Some(HourFormat::H24),
            date_format: Some(DateFormat::Dmy),
            date_formats: vec![DateFormat::Mdy, DateFormat::Ymd, DateFormat::Dmy],
            local_time: NaiveDate::from_ymd_opt(2026, 10, 17).unwrap().and_hms_opt(13, 34, 10).unwrap(),
            dst_now: Some(false),
            drift_seconds: None,
            ntp: Some(true),
            follows: None,
        }
        .sealed()
    }

    fn new_york() -> CameraTime {
        let (offset, dst) = zone_rules("America/New_York", at("2026-10-17T21:34:10Z")).unwrap();
        CameraTime {
            utc_offset_minutes: offset,
            dst,
            ..time()
        }
        .sealed()
    }

    #[test]
    fn rules_land_on_their_days() {
        let second_sunday_march = DstMoment {
            month: 3,
            week: 2,
            weekday: 0,
            hour: 2,
            minute: 0,
        };
        assert_eq!(second_sunday_march.date_in(2026), NaiveDate::from_ymd_opt(2026, 3, 8));
        assert_eq!(second_sunday_march.date_in(2027), NaiveDate::from_ymd_opt(2027, 3, 14));
        let last_sunday_october = DstMoment {
            month: 10,
            week: 5,
            ..second_sunday_march
        };
        assert_eq!(last_sunday_october.date_in(2026), NaiveDate::from_ymd_opt(2026, 10, 25));
        // February's last Saturday in a leap year, and in another.
        let feb = DstMoment {
            month: 2,
            week: 5,
            weekday: 6,
            ..second_sunday_march
        };
        assert_eq!(feb.date_in(2028), NaiveDate::from_ymd_opt(2028, 2, 26));
        assert_eq!(feb.date_in(2027), NaiveDate::from_ymd_opt(2027, 2, 27));
        // A rule's day, back to the rule.
        let local = NaiveDate::from_ymd_opt(2026, 10, 25).unwrap().and_hms_opt(3, 0, 0).unwrap();
        assert_eq!(
            DstMoment::of(local),
            DstMoment {
                hour: 3,
                ..last_sunday_october
            }
        );
        assert!(
            !DstMoment {
                week: 6,
                ..second_sunday_march
            }
            .valid()
        );
    }

    #[test]
    fn zones_become_camera_rules() {
        let now = at("2026-10-17T21:34:10Z");
        let (offset, dst) = zone_rules("America/New_York", now).unwrap();
        assert_eq!(offset, -300);
        let dst = dst.unwrap();
        assert!(dst.enabled);
        assert_eq!(dst.offset_minutes, 60);
        // Second Sunday of March at 02:00 standard, first Sunday of November
        // at 02:00 summer time.
        assert_eq!((dst.start.month, dst.start.week, dst.start.weekday, dst.start.hour), (3, 2, 0, 2));
        assert_eq!((dst.end.month, dst.end.week, dst.end.weekday, dst.end.hour), (11, 1, 0, 2));
        let (offset, dst) = zone_rules("Europe/Paris", now).unwrap();
        assert_eq!(offset, 60);
        let dst = dst.unwrap();
        // Last Sunday of March at 02:00, of October at 03:00 (01:00 UTC both).
        assert_eq!((dst.start.month, dst.start.week, dst.start.hour), (3, 5, 2));
        assert_eq!((dst.end.month, dst.end.week, dst.end.hour), (10, 5, 3));
        // Southern hemisphere: summer ends in April, starts in October.
        let (offset, dst) = zone_rules("Australia/Sydney", now).unwrap();
        assert_eq!(offset, 600);
        let dst = dst.unwrap();
        assert_eq!((dst.start.month, dst.end.month), (10, 4));
        // No summer time: the offset, and nothing to switch.
        assert_eq!(zone_rules("Asia/Kolkata", now).unwrap(), (330, None));
        assert_eq!(zone_rules("UTC", now).unwrap(), (0, None));
        assert!(matches!(zone_rules("Mars/Olympus", now), Err(DriverError::InvalidSetting(_))));
    }

    #[test]
    fn the_cameras_clock_follows_its_rules_across_dst_and_midnight() {
        let ny = new_york();
        // Summer: UTC-4.
        assert_eq!(ny.offset_at(at("2026-10-17T21:34:10Z")), -240);
        assert_eq!(
            ny.local_at(at("2026-10-17T21:34:10Z")),
            NaiveDate::from_ymd_opt(2026, 10, 17).unwrap().and_hms_opt(17, 34, 10).unwrap()
        );
        // 2026-03-08 02:00 EST = 07:00 UTC starts it; 2026-11-01 02:00 EDT =
        // 06:00 UTC ends it.
        assert!(!ny.dst_at(at("2026-03-08T06:59:59Z")));
        assert!(ny.dst_at(at("2026-03-08T07:00:00Z")));
        assert!(ny.dst_at(at("2026-11-01T05:59:59Z")));
        assert!(!ny.dst_at(at("2026-11-01T06:00:00Z")));
        // Midnight UTC is the evening before in New York, and a new year in
        // UTC is still December there.
        assert_eq!(
            ny.local_at(at("2027-01-01T03:00:00Z")),
            NaiveDate::from_ymd_opt(2026, 12, 31).unwrap().and_hms_opt(22, 0, 0).unwrap()
        );
        // Sydney's summer spans the new year.
        let (offset, dst) = zone_rules("Australia/Sydney", at("2026-06-01T00:00:00Z")).unwrap();
        let syd = CameraTime {
            utc_offset_minutes: offset,
            dst,
            ..time()
        };
        assert_eq!(syd.offset_at(at("2026-01-15T00:00:00Z")), 660);
        assert_eq!(syd.offset_at(at("2026-06-15T00:00:00Z")), 600);
        assert_eq!(syd.offset_at(at("2026-12-15T00:00:00Z")), 660);
        // DST switched off: the standard offset all year.
        let reset = time();
        assert_eq!(reset.offset_at(at("2026-07-01T00:00:00Z")), -480);
        // The reset E1 Pro read 13:34:10 at 21:34:10 UTC: right for UTC-8.
        assert_eq!(reset.drift_at(at("2026-10-17T21:34:10Z")), 0);
        assert_eq!(reset.drift_at(at("2026-10-17T21:33:10Z")), 60);
    }

    #[test]
    fn time_patches_follow_the_cameras_ranges() {
        let t = time();
        let base = CameraTimePatch {
            revision: t.revision.clone(),
            zone: None,
            utc_offset_minutes: None,
            dst: None,
            hour_format: None,
            date_format: None,
        };
        assert_eq!(t.check(&base), Ok(()));
        let ny = CameraTimePatch {
            zone: Some("America/New_York".into()),
            ..base.clone()
        }
        .resolve(&t, at("2026-10-17T21:34:10Z"))
        .unwrap();
        assert_eq!(ny.utc_offset_minutes, Some(-300));
        assert!(ny.dst.unwrap().enabled);
        assert_eq!(t.check(&ny), Ok(()));
        let after = t.applied(&ny);
        assert!(after.shows(&ny) && !t.shows(&ny));
        assert_ne!(after.revision, t.revision);
        // A zone with no summer time keeps the camera's moments, switched off.
        let india = CameraTimePatch {
            zone: Some("Asia/Kolkata".into()),
            ..base.clone()
        }
        .resolve(&t, at("2026-10-17T21:34:10Z"))
        .unwrap();
        assert_eq!(india.utc_offset_minutes, Some(330));
        assert_eq!(india.dst.unwrap().start, t.dst.unwrap().start);
        assert!(!india.dst.unwrap().enabled);
        for bad in [
            CameraTimePatch {
                utc_offset_minutes: Some(800),
                ..base.clone()
            },
            CameraTimePatch {
                utc_offset_minutes: Some(-301),
                ..base.clone()
            },
            CameraTimePatch {
                dst: Some(Dst {
                    offset_minutes: 45,
                    ..t.dst.unwrap()
                }),
                ..base.clone()
            },
            CameraTimePatch {
                dst: Some(Dst {
                    end: t.dst.unwrap().start,
                    ..t.dst.unwrap()
                }),
                ..base.clone()
            },
        ] {
            assert!(matches!(t.check(&bad), Err(DriverError::InvalidSetting(_))), "{bad:?}");
        }
        let both = CameraTimePatch {
            zone: Some("UTC".into()),
            utc_offset_minutes: Some(0),
            ..base.clone()
        };
        assert!(both.resolve(&t, at("2026-10-17T21:34:10Z")).is_err());
        let stale = CameraTimePatch {
            revision: "x".into(),
            ..base.clone()
        };
        assert_eq!(t.check(&stale), Err(DriverError::SettingChanged));
        // The clock isn't a setting: reading it again keeps the revision.
        let later = CameraTime {
            local_time: t.local_time + Duration::seconds(5),
            ..t.clone()
        }
        .sealed();
        assert_eq!(later.revision, t.revision);
        let no_formats = CameraTime {
            hour_format: None,
            date_formats: vec![],
            ..t.clone()
        }
        .sealed();
        let fmt = CameraTimePatch {
            revision: no_formats.revision.clone(),
            hour_format: Some(HourFormat::H12),
            ..base.clone()
        };
        assert!(matches!(no_formats.check(&fmt), Err(DriverError::Unsupported(_))));
    }

    #[test]
    fn firmware_files_are_plain_names_of_believable_size() {
        let types = vec!["pak".to_string(), "paks".to_string()];
        let mb = 1 << 20;
        assert_eq!(
            check_firmware_file("IPC_NT1NA45MP.4417_2412122130.E1-Pro.pak", 20 * mb, &types),
            Ok(())
        );
        assert_eq!(check_firmware_file("FW.PAKS", 20 * mb, &types), Ok(()));
        for (name, len) in [
            ("../etc/passwd.pak", 20 * mb),
            ("a&b.pak", 20 * mb),
            ("firmware.zip", 20 * mb),
            ("firmware", 20 * mb),
            (".pak", 20 * mb),
            ("tiny.pak", 1024),
            ("huge.pak", 200 * mb),
        ] {
            assert!(check_firmware_file(name, len, &types).is_err(), "{name}");
        }
    }

    #[test]
    fn admin_capabilities_are_left_out_when_there_are_none() {
        assert!(AdminCaps::default().is_none());
        let caps = AdminCaps {
            users: true,
            restart: true,
            ..AdminCaps::default()
        };
        assert_eq!(
            serde_json::to_value(caps).unwrap(),
            serde_json::json!({ "users": true, "restart": true })
        );
        assert_eq!(
            serde_json::from_value::<AdminCaps>(serde_json::json!({})).unwrap(),
            AdminCaps::default()
        );
    }
}
