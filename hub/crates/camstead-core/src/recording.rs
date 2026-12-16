//! Cloud recording (phase 4b, `contracts/recording.md`, ADR 0029): what a
//! camera's plan asks the hub to upload, what the hub measures for the price,
//! the hub ↔ cloud exchange, the hub API's view, the storage layout, and when
//! a stream records. Schedules are pure functions of the time they're given
//! (in the hub's time zone), so DST and midnight are testable.
//!
//! Camstead cloud reads the same types (`camstead_domain::recording`
//! re-exports them), so the hub and the cloud never disagree on a field.

use std::fmt;

use chrono::{DateTime, Utc};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::api::{ModeKind, StreamId, Weekday};
use crate::modes::{instant, parse_hm, timestamp, weekday};

/// The retentions the cloud can give a stream, in days. Each has its own
/// lifecycle rule on the bucket (`r<days>/`). A camera's own plan chooses up
/// to [`PLAN_MAX_RETENTION_DAYS`]; 180 is only the cloud bundles' sub stream
/// (ADR 0118), whose rule moves clips to R2 Infrequent Access after 30 days.
pub const RETENTION_DAYS: [u32; 8] = [1, 3, 7, 14, 30, 60, 90, 180];
/// The longest retention a camera's own plan (the plan builder) can ask.
pub const PLAN_MAX_RETENTION_DAYS: u32 = 90;
/// Windows a schedule can have.
pub const MAX_WINDOWS: usize = 7;
/// Continuous recording is cut into segments of about this long (at the
/// next keyframe).
pub const SEGMENT_SECONDS: u32 = 60;
/// Minutes in a week (the schedule coverage's unit).
pub const WEEK_MINUTES: u32 = 7 * 1440;

/// What a stream records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordWhat {
    /// Each event's video.
    Events,
    /// 24/7.
    Continuous,
    /// Continuous while the schedule is on.
    Schedule,
}

/// A time window on some days (`HH:MM` in the hub's time zone). An `end`
/// before the `start` runs past midnight; `start == end` is the whole day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleWindow {
    pub days: Vec<Weekday>,
    pub start: String,
    pub end: String,
}

/// When a `schedule` stream records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordSchedule {
    /// During these windows.
    Hours { rules: Vec<ScheduleWindow> },
    /// While the hub is in this mode.
    Mode { mode: ModeKind },
}

/// The plan of one stream of a camera.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamPlan {
    pub stream: StreamId,
    pub record: RecordWhat,
    pub retention_days: u32,
    /// Only for `schedule`.
    pub schedule: Option<RecordSchedule>,
}

impl StreamPlan {
    /// Why this can't be a plan (`Ok` when it can).
    pub fn validate(&self) -> Result<(), String> {
        if !RETENTION_DAYS.contains(&self.retention_days) {
            return Err(format!("keep clips {RETENTION_DAYS:?} days"));
        }
        validate_schedule(self.record == RecordWhat::Schedule, self.schedule.as_ref())
    }
}

/// A schedule's windows (or mode) are valid, and only a schedule has one.
/// Shared by cloud plans and recording to the hub (`crate::timeline`).
pub fn validate_schedule(scheduled: bool, schedule: Option<&RecordSchedule>) -> Result<(), String> {
    match (scheduled, schedule) {
        (true, Some(RecordSchedule::Hours { rules })) => {
            if rules.is_empty() || rules.len() > MAX_WINDOWS {
                return Err(format!("a schedule has 1 to {MAX_WINDOWS} windows"));
            }
            for (i, w) in rules.iter().enumerate() {
                let n = i + 1;
                if w.days.is_empty() {
                    return Err(format!("window {n}: pick at least one day"));
                }
                let mut days = w.days.clone();
                days.sort();
                days.dedup();
                if days.len() != w.days.len() {
                    return Err(format!("window {n}: a day is listed twice"));
                }
                if parse_hm(&w.start).is_none() || parse_hm(&w.end).is_none() {
                    return Err(format!("window {n}: times are HH:MM"));
                }
            }
            Ok(())
        }
        (true, Some(RecordSchedule::Mode { .. })) => Ok(()),
        (true, None) => Err("a schedule needs its windows or a mode".into()),
        (false, Some(_)) => Err("only a schedule has a schedule".into()),
        (false, None) => Ok(()),
    }
}

/// A camera's streams: one or two, never the same twice, each valid.
pub fn validate_streams(streams: &[StreamPlan]) -> Result<(), String> {
    if streams.is_empty() || streams.len() > 2 {
        return Err("record one or two streams".into());
    }
    if streams.len() == 2 && streams[0].stream == streams[1].stream {
        return Err("a stream is listed twice".into());
    }
    streams.iter().try_for_each(StreamPlan::validate)
}

/// A field of [`CameraUsage`] that holds a default (not measured yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UsageField {
    MainBps,
    SubBps,
    EventsPerDay,
    EventSecondsPerDay,
    AwayPermille,
}

/// What the hub measured of a camera, for the price.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraUsage {
    pub main_bps: u64,
    pub sub_bps: u64,
    pub events_per_day: u32,
    pub event_seconds_per_day: u32,
    /// Share of time in Away, 0–1000.
    pub away_permille: u32,
    #[serde(default)]
    pub estimated: Vec<UsageField>,
}

/// Defaults until measured (`contracts/recording.md`).
pub const DEFAULT_MAIN_BPS: u64 = 3_000_000;
pub const DEFAULT_SUB_BPS: u64 = 512_000;
pub const DEFAULT_EVENTS_PER_DAY: u32 = 50;
pub const DEFAULT_EVENT_SECONDS_PER_DAY: u32 = 1250;
pub const DEFAULT_AWAY_PERMILLE: u32 = 500;

impl CameraUsage {
    /// Nothing measured.
    pub fn defaults() -> Self {
        Self {
            main_bps: DEFAULT_MAIN_BPS,
            sub_bps: DEFAULT_SUB_BPS,
            events_per_day: DEFAULT_EVENTS_PER_DAY,
            event_seconds_per_day: DEFAULT_EVENT_SECONDS_PER_DAY,
            away_permille: DEFAULT_AWAY_PERMILLE,
            estimated: vec![
                UsageField::MainBps,
                UsageField::SubBps,
                UsageField::EventsPerDay,
                UsageField::EventSecondsPerDay,
                UsageField::AwayPermille,
            ],
        }
    }

    pub fn bps(&self, stream: StreamId) -> u64 {
        match stream {
            StreamId::Main => self.main_bps,
            StreamId::Sub => self.sub_bps,
        }
    }

    /// The larger of each figure (the cloud prices from the larger of what
    /// the app sent and what the hub measured); a field is estimated only
    /// when both are.
    pub fn max_with(&self, other: &CameraUsage) -> CameraUsage {
        let mut estimated: Vec<UsageField> = self.estimated.iter().filter(|f| other.estimated.contains(f)).copied().collect();
        estimated.sort();
        estimated.dedup();
        CameraUsage {
            main_bps: self.main_bps.max(other.main_bps),
            sub_bps: self.sub_bps.max(other.sub_bps),
            events_per_day: self.events_per_day.max(other.events_per_day),
            event_seconds_per_day: self.event_seconds_per_day.max(other.event_seconds_per_day),
            away_permille: self.away_permille.max(other.away_permille).min(1000),
            estimated,
        }
    }
}

// ---- when a stream records ------------------------------------------------

/// Minutes of the week (Monday 00:00 = 0) the windows cover, each counted
/// once. The price's schedule share (`contracts/recording.md`).
pub fn covered_minutes(rules: &[ScheduleWindow]) -> u32 {
    let mut week = vec![false; WEEK_MINUTES as usize];
    for w in rules {
        let (Some(start), Some(end)) = (minute_of_day(&w.start), minute_of_day(&w.end)) else {
            continue;
        };
        let len = if end > start { end - start } else { 1440 - start + end };
        for day in &w.days {
            let base = day_index(*day) * 1440 + start;
            for i in 0..len {
                week[((base + i) % WEEK_MINUTES) as usize] = true;
            }
        }
    }
    week.iter().filter(|m| **m).count() as u32
}

fn minute_of_day(s: &str) -> Option<u32> {
    let t = parse_hm(s)?;
    Some(t.hour() as u32 * 60 + t.minute() as u32)
}

fn day_index(d: Weekday) -> u32 {
    match d {
        Weekday::Mon => 0,
        Weekday::Tue => 1,
        Weekday::Wed => 2,
        Weekday::Thu => 3,
        Weekday::Fri => 4,
        Weekday::Sat => 5,
        Weekday::Sun => 6,
    }
}

/// Whether a window is on at `at` in `tz` (an unknown zone is UTC).
fn window_on(w: &ScheduleWindow, tz: &TimeZone, at: DateTime<Utc>) -> bool {
    let (Some(start), Some(end), Some(now)) = (parse_hm(&w.start), parse_hm(&w.end), timestamp(at)) else {
        return false;
    };
    let today = tz.to_datetime(now).date();
    // On now: it started today, or yesterday and runs past midnight.
    for day in [today.yesterday().ok(), Some(today)].into_iter().flatten() {
        if !w.days.contains(&weekday(day)) {
            continue;
        }
        let end_day = if end > start {
            day
        } else {
            match day.tomorrow() {
                Ok(d) => d,
                Err(_) => continue,
            }
        };
        if let (Some(from), Some(to)) = (instant(tz, day, start), instant(tz, end_day, end))
            && from <= now
            && now < to
        {
            return true;
        }
    }
    false
}

fn zone(name: &str) -> TimeZone {
    crate::zones::get(name).unwrap_or(TimeZone::UTC)
}

/// Whether a schedule is on at `at` (`tz` is the hub's time zone, `mode` its
/// mode then).
pub fn schedule_on(schedule: &RecordSchedule, tz: &str, mode: ModeKind, at: DateTime<Utc>) -> bool {
    match schedule {
        RecordSchedule::Mode { mode: wanted } => *wanted == mode,
        RecordSchedule::Hours { rules } => {
            let tz = zone(tz);
            rules.iter().any(|w| window_on(w, &tz, at))
        }
    }
}

/// Whether a stream with this plan writes video at `at`. `event` is whether
/// one of the camera's events is on (or in its post-roll).
pub fn records_now(plan: &StreamPlan, tz: &str, mode: ModeKind, event: bool, at: DateTime<Utc>) -> bool {
    match plan.record {
        RecordWhat::Events => event,
        RecordWhat::Continuous => true,
        RecordWhat::Schedule => plan.schedule.as_ref().is_some_and(|s| schedule_on(s, tz, mode, at)),
    }
}

/// The hub's local date (`YYYY-MM-DD`) of `at`, for object keys.
pub fn local_date(tz: &str, at: DateTime<Utc>) -> String {
    match timestamp(at) {
        Some(t) => zone(tz).to_datetime(t).date().to_string(),
        None => at.format("%Y-%m-%d").to_string(),
    }
}

// ---- storage layout ------------------------------------------------------------

/// What a clip is in the bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudClipKind {
    Event,
    Continuous,
}

impl CloudClipKind {
    fn letter(self) -> char {
        match self {
            CloudClipKind::Event => 'e',
            CloudClipKind::Continuous => 'c',
        }
    }
}

/// `r<days>/<hubId>/<cameraId>/<stream>/`: where a stream of a plan writes.
pub fn stream_prefix(retention_days: u32, hub_id: &str, camera_id: &str, stream: StreamId) -> String {
    format!("r{retention_days}/{hub_id}/{camera_id}/{}/", stream.as_str())
}

/// `r<days>/<hubId>/<cameraId>/` for every retention: everything a camera
/// ever uploaded.
pub fn camera_prefixes(hub_id: &str, camera_id: &str) -> Vec<String> {
    RETENTION_DAYS.iter().map(|d| format!("r{d}/{hub_id}/{camera_id}/")).collect()
}

/// A clip's file name: `<startMs>_<durationMs>_<kind>_<id>.mp4[.sealed]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectName {
    pub start_ms: i64,
    pub duration_ms: u64,
    pub kind: CloudClipKind,
    pub id: String,
    pub sealed: bool,
}

impl fmt::Display for ObjectName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}_{}_{}_{}.mp4{}",
            self.start_ms,
            self.duration_ms,
            self.kind.letter(),
            self.id,
            if self.sealed { ".sealed" } else { "" }
        )
    }
}

impl ObjectName {
    pub fn parse(name: &str) -> Option<Self> {
        let (rest, sealed) = match name.strip_suffix(".mp4.sealed") {
            Some(r) => (r, true),
            None => (name.strip_suffix(".mp4")?, false),
        };
        let mut parts = rest.splitn(4, '_');
        let start_ms = parts.next()?.parse().ok()?;
        let duration_ms = parts.next()?.parse().ok()?;
        let kind = match parts.next()? {
            "e" => CloudClipKind::Event,
            "c" => CloudClipKind::Continuous,
            _ => return None,
        };
        let id = parts.next()?;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return None;
        }
        Some(Self {
            start_ms,
            duration_ms,
            kind,
            id: id.to_string(),
            sealed,
        })
    }
}

/// Where one clip is, without the hub and camera (they come from the
/// request): the hub API's opaque clip id is `r<days>~<stream>~<date>~<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipPlace {
    pub retention_days: u32,
    pub stream: StreamId,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub name: ObjectName,
}

impl ClipPlace {
    pub fn id(&self) -> String {
        format!("r{}~{}~{}~{}", self.retention_days, self.stream.as_str(), self.date, self.name)
    }

    /// Only ids the hub could have given: a known retention and stream, a
    /// real date and a clip name (nothing that could climb out of the
    /// camera's prefix).
    pub fn parse_id(id: &str) -> Option<Self> {
        let mut parts = id.splitn(4, '~');
        let retention_days: u32 = parts.next()?.strip_prefix('r')?.parse().ok()?;
        if !RETENTION_DAYS.contains(&retention_days) {
            return None;
        }
        let stream = match parts.next()? {
            "main" => StreamId::Main,
            "sub" => StreamId::Sub,
            _ => return None,
        };
        let date = parts.next()?;
        chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
        if date.len() != 10 {
            return None;
        }
        let name = ObjectName::parse(parts.next()?)?;
        Some(Self {
            retention_days,
            stream,
            date: date.to_string(),
            name,
        })
    }

    pub fn key(&self, hub_id: &str, camera_id: &str) -> String {
        format!(
            "{}{}/{}",
            stream_prefix(self.retention_days, hub_id, camera_id, self.stream),
            self.date,
            self.name
        )
    }
}

// ---- hub ↔ cloud: POST /v1/recording/hub -------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubCameraUsage {
    pub camera_id: String,
    pub name: String,
    pub usage: CameraUsage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubRecordingRequest {
    pub cameras: Vec<HubCameraUsage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HubCameraState {
    /// Upload these streams.
    Active,
    /// No uploads; clips readable until `deleteAt`.
    Ended,
}

/// A stream to upload, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubStream {
    #[serde(flatten)]
    pub plan: StreamPlan,
    pub prefix: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubRecordingCamera {
    pub camera_id: String,
    pub state: HubCameraState,
    pub streams: Vec<HubStream>,
    #[serde(with = "crate::time::option")]
    pub ended_at: Option<DateTime<Utc>>,
    #[serde(with = "crate::time::option")]
    pub delete_at: Option<DateTime<Utc>>,
}

/// The bucket (S3 API).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingStorage {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// The folder every key of this cloud lives under (`"dev/"` when dev
    /// and prod share a bucket); empty for the bucket's top. The hub's own
    /// keys stay `r<days>/…`: its stores put this in front of each.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub root: String,
}

/// Short-lived S3 credentials, scoped by the cloud.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingCredentials {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
    #[serde(with = "crate::time")]
    pub expires_at: DateTime<Utc>,
}

impl fmt::Debug for RecordingCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecordingCredentials")
            .field("access_key_id", &self.access_key_id)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubRecording {
    pub cameras: Vec<HubRecordingCamera>,
    pub storage: Option<RecordingStorage>,
    pub upload: Option<RecordingCredentials>,
    pub read: Option<RecordingCredentials>,
    #[serde(with = "crate::time")]
    pub check_again_at: DateTime<Utc>,
}

// ---- cameras that upload themselves: FTPS (ADR 0034) ------------------------

/// `POST /v1/recording/ftps` (hub-signed): a login for one of the hub's
/// cameras to upload its own clips with (no hub at home to record them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FtpsLoginRequest {
    pub camera_id: String,
}

/// The camera's FTPS login (explicit TLS). Each one replaces the camera's
/// last; the cloud keeps only a hash of the password, and the hub hands it
/// to the camera and keeps nothing.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FtpsLogin {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
}

impl fmt::Debug for FtpsLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FtpsLogin")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// `POST /v1/recording/ftps/auth` (the ingest server, with its token): who
/// is behind a login.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FtpsAuthRequest {
    pub user: String,
    pub password: String,
}

impl fmt::Debug for FtpsAuthRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FtpsAuthRequest").field("user", &self.user).finish_non_exhaustive()
    }
}

/// A login's camera and where its clips go now. `stream` is `None` while the
/// camera has no active plan (uploads are refused); otherwise `upload` may
/// put objects under `stream.prefix` only, until it expires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FtpsAuth {
    pub hub_id: String,
    pub camera_id: String,
    pub stream: Option<HubStream>,
    pub storage: Option<RecordingStorage>,
    pub upload: Option<RecordingCredentials>,
    /// Seal each clip to this key before storing it (ADR 0035); `None`: plain.
    #[serde(default)]
    pub seal_to: Option<SealTo>,
}

/// The account's current clip key: what the ingest seals with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SealTo {
    pub key_id: String,
    pub public_key: String,
}

// ---- encrypted with your key (ADR 0035) ---------------------------------------

/// `PUT /v1/recording/clip-key` (signed in).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipKeyRequest {
    pub public_key: String,
}

/// The account's clip key (`GET`/`PUT /v1/recording/clip-key`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipKey {
    pub key_id: String,
    pub public_key: String,
    #[serde(with = "crate::time")]
    pub set_at: DateTime<Utc>,
}

/// `PUT /v1/recording/clip-keys` (signed in): the keyring, sealed on the
/// phone with a key from the recovery code; opaque to the cloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipKeysRequest {
    pub sealed: String,
    pub code_key_id: String,
}

/// `GET /v1/recording/clip-keys`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipKeys {
    pub sealed: String,
    pub code_key_id: String,
    #[serde(with = "crate::time")]
    pub updated_at: DateTime<Utc>,
}

/// `PUT /v1/cloud-recording/keys` (owner, the hub inside the app): the
/// keyring the owner's phone holds, kept in the hub's memory only.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudRecordingKeys {
    pub keys: Vec<CloudRecordingKey>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudRecordingKey {
    pub key_id: String,
    /// The private key's raw 32 bytes, base64url: never logged.
    pub seed: String,
}

impl fmt::Debug for CloudRecordingKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids: Vec<&str> = self.keys.iter().map(|k| k.key_id.as_str()).collect();
        f.debug_struct("CloudRecordingKeys").field("keyIds", &ids).finish()
    }
}

impl fmt::Debug for CloudRecordingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudRecordingKey")
            .field("key_id", &self.key_id)
            .field("seed", &"<redacted>")
            .finish()
    }
}

// ---- hub API: /v1/cloud-recording --------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudCameraState {
    Active,
    Ended,
    Off,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadStatus {
    pub pending: u64,
    pub uploaded: u64,
    pub uploaded_bytes: u64,
    #[serde(with = "crate::time::option")]
    pub last_upload_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudRecordingCamera {
    pub camera_id: String,
    pub state: CloudCameraState,
    pub streams: Vec<StreamPlan>,
    /// Streams writing a segment now.
    pub recording: Vec<StreamId>,
    pub single_stream: bool,
    #[serde(with = "crate::time::option")]
    pub ended_at: Option<DateTime<Utc>>,
    #[serde(with = "crate::time::option")]
    pub delete_at: Option<DateTime<Utc>>,
    pub usage: CameraUsage,
    pub upload: UploadStatus,
    /// The camera uploads its own video (Phone only, ADR 0034): `upload`'s
    /// counts stay 0, `lastError` says why it isn't set when it isn't.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub self_upload: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudRecording {
    pub available: bool,
    #[serde(with = "crate::time::option")]
    pub checked_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub time_zone: String,
    pub cameras: Vec<CloudRecordingCamera>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudClip {
    pub id: String,
    pub camera_id: String,
    pub stream: StreamId,
    pub kind: CloudClipKind,
    #[serde(with = "crate::time")]
    pub started_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub sealed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudClipList {
    pub clips: Vec<CloudClip>,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    fn window(days: &[Weekday], start: &str, end: &str) -> ScheduleWindow {
        ScheduleWindow {
            days: days.to_vec(),
            start: start.into(),
            end: end.into(),
        }
    }

    fn hours(rules: Vec<ScheduleWindow>) -> RecordSchedule {
        RecordSchedule::Hours { rules }
    }

    fn on(s: &RecordSchedule, tz: &str, at: DateTime<Utc>) -> bool {
        schedule_on(s, tz, ModeKind::Home, at)
    }

    #[test]
    fn nights_belong_to_the_day_they_start() {
        // Friday 22:00 to Saturday 06:00 (2026-10-09 is a Friday).
        let s = hours(vec![window(&[Weekday::Fri], "22:00", "06:00")]);
        assert!(!on(&s, "UTC", utc(2026, 10, 9, 21, 59)));
        assert!(on(&s, "UTC", utc(2026, 10, 9, 22, 0)));
        assert!(on(&s, "UTC", utc(2026, 10, 10, 0, 0)), "midnight");
        assert!(on(&s, "UTC", utc(2026, 10, 10, 5, 59)));
        assert!(!on(&s, "UTC", utc(2026, 10, 10, 6, 0)), "the end is exclusive");
        assert!(!on(&s, "UTC", utc(2026, 10, 10, 23, 0)), "Saturday night isn't listed");
    }

    #[test]
    fn the_same_start_and_end_is_the_whole_day() {
        let s = hours(vec![window(&[Weekday::Sat, Weekday::Sun], "00:00", "00:00")]);
        assert!(!on(&s, "UTC", utc(2026, 10, 9, 23, 59)), "Friday");
        assert!(on(&s, "UTC", utc(2026, 10, 10, 0, 0)));
        assert!(on(&s, "UTC", utc(2026, 10, 11, 23, 59)));
        assert!(!on(&s, "UTC", utc(2026, 10, 12, 0, 0)), "Monday");
        assert_eq!(
            covered_minutes(&[window(&[Weekday::Sat, Weekday::Sun], "00:00", "00:00")]),
            2 * 1440
        );
    }

    #[test]
    fn spring_forward_and_fall_back() {
        // New York skips 02:00-03:00 on Sunday 2026-03-08: 01:00-05:00 lasts
        // three real hours (06:00Z to 09:00Z).
        let s = hours(vec![window(&[Weekday::Sun], "01:00", "05:00")]);
        let ny = "America/New_York";
        assert!(!on(&s, ny, utc(2026, 3, 8, 5, 59)));
        assert!(on(&s, ny, utc(2026, 3, 8, 6, 0)));
        assert!(on(&s, ny, utc(2026, 3, 8, 8, 59)));
        assert!(!on(&s, ny, utc(2026, 3, 8, 9, 0)));
        // A start inside the gap moves forward by it.
        let gap = hours(vec![window(&[Weekday::Sun], "02:30", "04:00")]);
        assert!(!on(&gap, ny, utc(2026, 3, 8, 7, 29)));
        assert!(on(&gap, ny, utc(2026, 3, 8, 7, 30)));
        // New York repeats 01:00-02:00 on 2026-11-01: 00:30-01:30 starts at
        // 04:30Z and ends at the first 01:30 (05:30Z).
        let twice = hours(vec![window(&[Weekday::Sun], "00:30", "01:30")]);
        assert!(on(&twice, ny, utc(2026, 11, 1, 4, 30)));
        assert!(!on(&twice, ny, utc(2026, 11, 1, 5, 30)));
        assert!(!on(&twice, ny, utc(2026, 11, 1, 6, 0)), "the second 01:00 isn't in it");
    }

    #[test]
    fn a_night_window_across_a_dst_change() {
        // Saturday 22:00 to Sunday 06:00 over New York's spring forward:
        // 03:00Z Sunday (22:00 EST Saturday) to 10:00Z (06:00 EDT).
        let s = hours(vec![window(&[Weekday::Sat], "22:00", "06:00")]);
        let ny = "America/New_York";
        assert!(on(&s, ny, utc(2026, 3, 8, 3, 0)));
        assert!(on(&s, ny, utc(2026, 3, 8, 9, 59)));
        assert!(!on(&s, ny, utc(2026, 3, 8, 10, 0)));
    }

    #[test]
    fn mode_schedules_follow_the_hub() {
        let away = RecordSchedule::Mode { mode: ModeKind::Away };
        assert!(schedule_on(&away, "UTC", ModeKind::Away, utc(2026, 10, 12, 12, 0)));
        assert!(!schedule_on(&away, "UTC", ModeKind::Home, utc(2026, 10, 12, 12, 0)));
    }

    #[test]
    fn what_records_when() {
        let at = utc(2026, 10, 12, 12, 0);
        let plan = |record, schedule| StreamPlan {
            stream: StreamId::Sub,
            record,
            retention_days: 7,
            schedule,
        };
        assert!(records_now(&plan(RecordWhat::Continuous, None), "UTC", ModeKind::Home, false, at));
        assert!(!records_now(&plan(RecordWhat::Events, None), "UTC", ModeKind::Home, false, at));
        assert!(records_now(&plan(RecordWhat::Events, None), "UTC", ModeKind::Home, true, at));
        let away = Some(RecordSchedule::Mode { mode: ModeKind::Away });
        assert!(records_now(
            &plan(RecordWhat::Schedule, away.clone()),
            "UTC",
            ModeKind::Away,
            false,
            at
        ));
        assert!(!records_now(&plan(RecordWhat::Schedule, away), "UTC", ModeKind::Home, true, at));
    }

    #[test]
    fn coverage_counts_each_minute_once() {
        // Weekdays 09:00-17:00: 5 × 8 h.
        let weekdays = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri];
        assert_eq!(covered_minutes(&[window(&weekdays, "09:00", "17:00")]), 5 * 480);
        // An overlapping window adds only what's new.
        assert_eq!(
            covered_minutes(&[window(&weekdays, "09:00", "17:00"), window(&[Weekday::Mon], "12:00", "18:00")]),
            5 * 480 + 60
        );
        // Sunday night wraps into Monday morning of the same week.
        assert_eq!(covered_minutes(&[window(&[Weekday::Sun], "22:00", "06:00")]), 480);
        assert_eq!(covered_minutes(&[]), 0);
        let all = [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ];
        assert_eq!(covered_minutes(&[window(&all, "07:00", "07:00")]), WEEK_MINUTES);
    }

    #[test]
    fn plans_are_checked() {
        let ok = StreamPlan {
            stream: StreamId::Sub,
            record: RecordWhat::Schedule,
            retention_days: 7,
            schedule: Some(hours(vec![window(&[Weekday::Mon], "22:00", "06:00")])),
        };
        assert!(validate_streams(std::slice::from_ref(&ok)).is_ok());
        let main = StreamPlan {
            stream: StreamId::Main,
            record: RecordWhat::Events,
            retention_days: 30,
            schedule: None,
        };
        assert!(validate_streams(&[ok.clone(), main.clone()]).is_ok());
        let bad = [
            vec![],
            vec![ok.clone(), ok.clone()],
            vec![StreamPlan {
                retention_days: 5,
                ..main.clone()
            }],
            vec![StreamPlan {
                schedule: None,
                ..ok.clone()
            }],
            vec![StreamPlan {
                schedule: Some(hours(vec![])),
                ..ok.clone()
            }],
            vec![StreamPlan {
                schedule: Some(hours(vec![window(&[], "22:00", "06:00")])),
                ..ok.clone()
            }],
            vec![StreamPlan {
                schedule: Some(hours(vec![window(&[Weekday::Mon, Weekday::Mon], "22:00", "06:00")])),
                ..ok.clone()
            }],
            vec![StreamPlan {
                schedule: Some(hours(vec![window(&[Weekday::Mon], "9:00", "06:00")])),
                ..ok.clone()
            }],
            vec![StreamPlan {
                schedule: Some(RecordSchedule::Mode { mode: ModeKind::Away }),
                ..main.clone()
            }],
        ];
        for streams in bad {
            assert!(validate_streams(&streams).is_err(), "{streams:?}");
        }
    }

    #[test]
    fn names_and_ids_round_trip_and_refuse_strangers() {
        let name = ObjectName {
            start_ms: 1_791_828_000_000,
            duration_ms: 60_000,
            kind: CloudClipKind::Continuous,
            id: "0192a8f0-0000-7000-8000-00000000c101".into(),
            sealed: true,
        };
        let text = name.to_string();
        assert_eq!(text, "1791828000000_60000_c_0192a8f0-0000-7000-8000-00000000c101.mp4.sealed");
        assert_eq!(ObjectName::parse(&text), Some(name.clone()));
        let place = ClipPlace {
            retention_days: 7,
            stream: StreamId::Sub,
            date: "2026-10-12".into(),
            name,
        };
        assert_eq!(ClipPlace::parse_id(&place.id()), Some(place.clone()));
        assert_eq!(
            place.key("hub", "cam"),
            "r7/hub/cam/sub/2026-10-12/1791828000000_60000_c_0192a8f0-0000-7000-8000-00000000c101.mp4.sealed"
        );
        for bad in [
            "r5~sub~2026-10-12~1_2_c_a.mp4",
            "r7~hd~2026-10-12~1_2_c_a.mp4",
            "r7~sub~2026-13-12~1_2_c_a.mp4",
            "r7~sub~../../x~1_2_c_a.mp4",
            "r7~sub~2026-10-12~1_2_c_../a.mp4",
            "r7~sub~2026-10-12~1_2_x_a.mp4",
            "r7~sub~2026-10-12~1_2_c_a.txt",
            "r7~sub~2026-10-12",
        ] {
            assert_eq!(ClipPlace::parse_id(bad), None, "{bad}");
        }
        assert_eq!(stream_prefix(30, "h", "c", StreamId::Main), "r30/h/c/main/");
        assert_eq!(camera_prefixes("h", "c").len(), RETENTION_DAYS.len());
    }

    #[test]
    fn local_dates_follow_the_zone() {
        // 2026-10-13 02:00Z is still the 12th in New York.
        assert_eq!(local_date("America/New_York", utc(2026, 10, 13, 2, 0)), "2026-10-12");
        assert_eq!(local_date("UTC", utc(2026, 10, 13, 2, 0)), "2026-10-13");
        assert_eq!(local_date("Nowhere/Else", utc(2026, 10, 13, 2, 0)), "2026-10-13");
    }

    #[test]
    fn usage_max_keeps_the_larger_and_estimates_only_when_both_do() {
        let mut a = CameraUsage::defaults();
        a.sub_bps = 900_000;
        a.estimated.retain(|f| *f != UsageField::SubBps);
        let mut b = CameraUsage::defaults();
        b.main_bps = 4_000_000;
        b.estimated.retain(|f| *f != UsageField::MainBps);
        let m = a.max_with(&b);
        assert_eq!((m.main_bps, m.sub_bps), (4_000_000, 900_000));
        assert!(!m.estimated.contains(&UsageField::MainBps));
        assert!(!m.estimated.contains(&UsageField::SubBps));
        assert!(m.estimated.contains(&UsageField::AwayPermille));
    }
}
