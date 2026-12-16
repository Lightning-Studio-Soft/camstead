//! Recording to the hub's own storage, and one timeline per camera and day
//! (ADR 0036, `contracts/hub-api.md` → "Recording to the hub" and
//! "Timeline").
//!
//! - A camera's [`LocalRecordingPlan`]: no clips at all, event clips (what
//!   the hub always did), 24/7 or a schedule. Schedules are the cloud plans'
//!   own ([`RecordSchedule`]: hours on days, or while Away/Home), decided by
//!   the same [`records_now`].
//! - Continuous video is kept as one-minute segments in the hub's clip
//!   store (a [`Clip`] with `continuous`), copied to the storage target like
//!   every clip.
//! - [`Timeline`] merges a day of the camera's event clips, manual
//!   recordings, continuous runs, the camera's SD card recordings and its
//!   cloud clips, with the gaps the hub saw.
//!
//! Pure types and functions; the hub's writer is `camstead-hub`'s
//! `local_recording`.

use std::ops::RangeInclusive;

use chrono::{DateTime, NaiveDate, Utc};
use jiff::civil;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::api::{Clip, Detection, ModeKind, StreamId};
use crate::recording::{CloudClipKind, RecordSchedule, RecordWhat, StreamPlan, records_now, validate_schedule};

/// What a camera records to the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalRecord {
    /// Nothing: events are still listed, with their pictures, but no video.
    Off,
    /// Each event's clip (the default, as before).
    #[default]
    Events,
    /// 24/7, plus event clips.
    Continuous,
    /// Continuous while the schedule is on, plus event clips.
    Schedule,
}

/// Days continuous video is kept (event clips follow Clip storage's own
/// "Delete after").
pub const LOCAL_RETENTION_DAYS: RangeInclusive<u32> = 1..=365;
pub const DEFAULT_LOCAL_RETENTION_DAYS: u32 = 7;

/// A camera's recording to the hub (`PUT /v1/cameras/{id}/local-recording`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRecordingPlan {
    pub record: LocalRecord,
    /// The stream continuous video comes from (one per camera).
    pub stream: StreamId,
    /// Days continuous video is kept.
    pub retention_days: u32,
    /// Only with `schedule`.
    #[serde(default)]
    pub schedule: Option<RecordSchedule>,
    /// The camera's sound in the hub's video of it (event clips, manual
    /// recordings, 24/7). A plan saved before the field reads as on.
    #[serde(default = "sound_on")]
    pub audio: bool,
}

fn sound_on() -> bool {
    true
}

impl Default for LocalRecordingPlan {
    fn default() -> Self {
        Self {
            record: LocalRecord::Events,
            stream: StreamId::Sub,
            retention_days: DEFAULT_LOCAL_RETENTION_DAYS,
            schedule: None,
            audio: true,
        }
    }
}

impl LocalRecordingPlan {
    /// Why this can't be saved (`Ok` when it can).
    pub fn validate(&self) -> Result<(), String> {
        if !LOCAL_RETENTION_DAYS.contains(&self.retention_days) {
            return Err(format!(
                "keep continuous video {} to {} days",
                LOCAL_RETENTION_DAYS.start(),
                LOCAL_RETENTION_DAYS.end()
            ));
        }
        validate_schedule(self.record == LocalRecord::Schedule, self.schedule.as_ref())
    }

    /// Whether event clips are recorded.
    pub fn event_clips(&self) -> bool {
        self.record != LocalRecord::Off
    }

    /// The continuous part as the cloud's plan shape (24/7 or scheduled),
    /// so both decide alike; `None` for off and events.
    pub fn continuous(&self) -> Option<StreamPlan> {
        let record = match self.record {
            LocalRecord::Continuous => RecordWhat::Continuous,
            LocalRecord::Schedule => RecordWhat::Schedule,
            LocalRecord::Off | LocalRecord::Events => return None,
        };
        Some(StreamPlan {
            stream: self.stream,
            record,
            retention_days: self.retention_days,
            schedule: self.schedule.clone(),
        })
    }

    /// Whether continuous video is wanted at `at` (`tz` is the hub's zone,
    /// `mode` its mode then).
    pub fn records_now(&self, tz: &str, mode: ModeKind, at: DateTime<Utc>) -> bool {
        self.continuous().is_some_and(|p| records_now(&p, tz, mode, false, at))
    }
}

/// Why the hub has no continuous video for a while it wanted some.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapReason {
    /// The camera sent no video (offline, rebooting, Wi-Fi, paused).
    NoVideo,
    /// The camera was in privacy mode.
    Privacy,
    /// The hub's disk was full (Clip storage's rule).
    DiskFull,
    /// The hub itself wasn't running (Phone only in the background, a
    /// restart).
    HubPaused,
}

/// What a camera's continuous recording is doing now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRecordingStatus {
    /// Continuous video is wanted now (24/7, or the schedule is on).
    pub recording: bool,
    /// Video is being written right now.
    pub capturing: bool,
    /// The stream being written: a single-stream camera's Standard plan
    /// follows HD while someone watches HD.
    pub stream: Option<StreamId>,
    /// While wanted and not capturing: since when, and why.
    #[serde(with = "crate::time::option")]
    pub waiting_since: Option<DateTime<Utc>>,
    pub reason: Option<GapReason>,
    /// The camera's continuous video on the hub (and its target).
    pub segments: u64,
    pub bytes: u64,
    #[serde(with = "crate::time::option")]
    pub oldest_at: Option<DateTime<Utc>>,
}

/// `GET /v1/cameras/{id}/local-recording`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRecording {
    pub plan: LocalRecordingPlan,
    /// The camera serves one stream at a time (the E1 family): continuous
    /// video never makes the hub hold both.
    pub single_stream: bool,
    /// Continuous video is possible (not a battery camera).
    pub continuous: bool,
    /// The camera's streams.
    pub streams: Vec<StreamId>,
    /// Whether there's sound to keep (left out by older hubs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<LocalAudio>,
    pub status: LocalRecordingStatus,
}

/// Sound in a camera's hub video (`LocalRecording.audio`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalAudio {
    /// The camera's stream carries audio the hub can keep (AAC-LC).
    pub available: bool,
    /// The camera has its own Record audio setting, which decides whether
    /// its streams carry sound at all (Reolink: `sounds` → `recordAudio`).
    pub follows_camera: bool,
}

// ---- the timeline -----------------------------------------------------------

/// One thing on a camera's day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum TimelineItem {
    /// Contiguous continuous segments on the hub (played through
    /// `GET /v1/cameras/{id}/segments?at=`).
    #[serde(rename_all = "camelCase")]
    Continuous {
        #[serde(with = "crate::time")]
        start: DateTime<Utc>,
        #[serde(with = "crate::time")]
        end: DateTime<Utc>,
        stream: StreamId,
        segments: u32,
        /// The last segment is still being written.
        recording: bool,
    },
    /// An event clip or a manual recording on the hub (`GET /v1/clips/{id}`).
    #[serde(rename_all = "camelCase")]
    Clip {
        #[serde(with = "crate::time")]
        start: DateTime<Utc>,
        #[serde(with = "crate::time")]
        end: DateTime<Utc>,
        clip_id: String,
        kinds: Vec<Detection>,
        manual: bool,
        kept: bool,
        recording: bool,
    },
    /// An event without video (recording off, the disk full).
    #[serde(rename_all = "camelCase")]
    Event {
        #[serde(with = "crate::time")]
        start: DateTime<Utc>,
        #[serde(with = "crate::time::option")]
        end: Option<DateTime<Utc>>,
        event_id: String,
        kind: Detection,
    },
    /// A recording on the camera's SD card (`GET …/recordings/{id}`).
    #[serde(rename_all = "camelCase")]
    Sd {
        #[serde(with = "crate::time")]
        start: DateTime<Utc>,
        #[serde(with = "crate::time")]
        end: DateTime<Utc>,
        recording_id: String,
        stream: StreamId,
    },
    /// A clip in Camstead cloud (`GET …/cloud-clips/{id}`).
    #[serde(rename_all = "camelCase")]
    Cloud {
        #[serde(with = "crate::time")]
        start: DateTime<Utc>,
        #[serde(with = "crate::time")]
        end: DateTime<Utc>,
        cloud_clip_id: String,
        stream: StreamId,
        kind: CloudClipKind,
    },
    /// Continuous video was wanted and the hub got none.
    #[serde(rename_all = "camelCase")]
    Gap {
        #[serde(with = "crate::time")]
        start: DateTime<Utc>,
        #[serde(with = "crate::time")]
        end: DateTime<Utc>,
        reason: GapReason,
        /// Still going on (`end` is now).
        ongoing: bool,
    },
}

impl TimelineItem {
    pub fn start(&self) -> DateTime<Utc> {
        match self {
            TimelineItem::Continuous { start, .. }
            | TimelineItem::Clip { start, .. }
            | TimelineItem::Event { start, .. }
            | TimelineItem::Sd { start, .. }
            | TimelineItem::Cloud { start, .. }
            | TimelineItem::Gap { start, .. } => *start,
        }
    }

    /// Sorting: by start, then the hub's own video before copies elsewhere.
    fn rank(&self) -> u8 {
        match self {
            TimelineItem::Continuous { .. } => 0,
            TimelineItem::Clip { .. } => 1,
            TimelineItem::Event { .. } => 2,
            TimelineItem::Cloud { .. } => 3,
            TimelineItem::Sd { .. } => 4,
            TimelineItem::Gap { .. } => 5,
        }
    }
}

/// Puts items in timeline order.
pub fn sort_items(items: &mut [TimelineItem]) {
    items.sort_by(|a, b| a.start().cmp(&b.start()).then(a.rank().cmp(&b.rank())));
}

/// Whether a source could be read for the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceStatus {
    Ok,
    /// Not there: no SD card, no cloud plan.
    Off,
    /// There but not readable now (the camera offline or asleep, the cloud
    /// out of reach).
    Unavailable,
    /// Not asked for (`sources=`).
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSources {
    pub hub: SourceStatus,
    pub sd: SourceStatus,
    pub cloud: SourceStatus,
}

/// `GET /v1/cameras/{id}/timeline?date=YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub camera_id: String,
    /// The hub's local day.
    pub date: String,
    pub time_zone: String,
    /// The day's first and last instant (23 or 25 hours across DST).
    #[serde(with = "crate::time")]
    pub from: DateTime<Utc>,
    #[serde(with = "crate::time")]
    pub to: DateTime<Utc>,
    pub items: Vec<TimelineItem>,
    pub sources: TimelineSources,
}

/// `GET /v1/cameras/{id}/segments?at=&limit=`: continuous segments in
/// order, the first one holding `at` (or the next after it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentPage {
    pub segments: Vec<Clip>,
}

/// Segments closer than this are one run on the timeline.
pub const RUN_JOIN_MS: i64 = 1000;

/// A continuous segment as the timeline sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentSpan {
    pub start: DateTime<Utc>,
    pub duration_ms: u64,
    pub stream: StreamId,
    pub recording: bool,
}

/// Contiguous segments of one stream joined into runs (`segments` sorted by
/// start).
pub fn continuous_runs(segments: &[SegmentSpan]) -> Vec<TimelineItem> {
    let mut out: Vec<TimelineItem> = Vec::new();
    for s in segments {
        let end = s.start + chrono::Duration::milliseconds(s.duration_ms as i64);
        if let Some(TimelineItem::Continuous {
            end: run_end,
            stream,
            segments,
            recording,
            ..
        }) = out.last_mut()
            && *stream == s.stream
            && (s.start - *run_end).num_milliseconds() <= RUN_JOIN_MS
        {
            *run_end = (*run_end).max(end);
            *segments += 1;
            *recording |= s.recording;
            continue;
        }
        out.push(TimelineItem::Continuous {
            start: s.start,
            end,
            stream: s.stream,
            segments: 1,
            recording: s.recording,
        });
    }
    out
}

/// The first and last instant of `date` in `tz` (an unknown zone is UTC):
/// midnight to midnight, 23 or 25 hours across DST.
pub fn day_bounds(tz: &str, date: NaiveDate) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    use chrono::Datelike;
    let zone = crate::zones::get(tz).unwrap_or(TimeZone::UTC);
    let d = civil::Date::new(date.year() as i16, date.month() as i8, date.day() as i8).ok()?;
    let midnight = |d: civil::Date| -> Option<DateTime<Utc>> {
        let t = crate::modes::instant(&zone, d, civil::Time::midnight())?;
        DateTime::from_timestamp(t.as_second(), t.subsec_nanosecond() as u32)
    };
    Some((midnight(d)?, midnight(d.tomorrow().ok()?)?))
}

// ---- exporting a span of continuous video (2026-10-17) ---------------------

/// The longest span one export joins.
pub const MAX_EXPORT_MS: i64 = 3_600_000;

/// `POST /v1/cameras/{id}/exports`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportRequest {
    #[serde(with = "crate::time")]
    pub from: DateTime<Utc>,
    #[serde(with = "crate::time")]
    pub to: DateTime<Utc>,
    /// One stream per export; left out: the one with the most video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamId>,
}

impl ExportRequest {
    /// Why this span can't be exported (`Ok` when it can).
    pub fn validate(&self) -> Result<(), String> {
        let ms = (self.to - self.from).num_milliseconds();
        if ms < 1000 {
            return Err("to is at least a second after from".into());
        }
        if ms > MAX_EXPORT_MS {
            return Err("an export is at most an hour".into());
        }
        Ok(())
    }
}

/// Where an export is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportState {
    Preparing,
    Ready,
    Failed,
}

/// `GET /v1/exports/{id}`: one MP4 joined from continuous segments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    pub id: String,
    pub camera_id: String,
    pub state: ExportState,
    /// Why it failed (an error code), else null.
    pub error: Option<String>,
    #[serde(with = "crate::time")]
    pub from: DateTime<Utc>,
    #[serde(with = "crate::time")]
    pub to: DateTime<Utc>,
    pub stream: StreamId,
    /// Where the video begins (the first keyframe kept), once ready.
    #[serde(with = "crate::time::option")]
    pub started_at: Option<DateTime<Utc>>,
    pub duration_ms: u64,
    pub size_bytes: u64,
    /// Segments joined.
    pub segments: u32,
    /// Holes in the span left out (gaps, the other stream's minutes).
    pub skipped_ms: u64,
    /// It has a sound track.
    pub audio: bool,
    #[serde(with = "crate::time::option")]
    pub expires_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Weekday;
    use crate::recording::ScheduleWindow;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn plans_validate_like_cloud_schedules() {
        let mut p = LocalRecordingPlan::default();
        assert!(p.validate().is_ok());
        assert!(p.event_clips() && p.continuous().is_none());
        p.retention_days = 0;
        assert!(p.validate().is_err());
        p.retention_days = 366;
        assert!(p.validate().is_err());
        p.retention_days = 30;
        p.record = LocalRecord::Schedule;
        assert!(p.validate().is_err(), "a schedule needs its windows");
        p.schedule = Some(RecordSchedule::Hours { rules: vec![] });
        assert!(p.validate().is_err());
        p.schedule = Some(RecordSchedule::Hours {
            rules: vec![ScheduleWindow {
                days: vec![Weekday::Mon],
                start: "22:00".into(),
                end: "06:00".into(),
            }],
        });
        assert!(p.validate().is_ok());
        p.record = LocalRecord::Continuous;
        assert!(p.validate().is_err(), "only a schedule has a schedule");
        p.schedule = None;
        assert!(p.validate().is_ok());
        p.record = LocalRecord::Off;
        assert!(!p.event_clips());
    }

    #[test]
    fn continuous_follows_the_schedule_across_midnight_and_the_mode() {
        let p = LocalRecordingPlan {
            record: LocalRecord::Schedule,
            stream: StreamId::Sub,
            retention_days: 7,
            schedule: Some(RecordSchedule::Hours {
                rules: vec![ScheduleWindow {
                    // Monday night into Tuesday.
                    days: vec![Weekday::Mon],
                    start: "22:00".into(),
                    end: "06:00".into(),
                }],
            }),
            audio: true,
        };
        let tz = "America/New_York";
        // 2026-10-19 is a Monday; 22:00 EDT is 02:00Z on the 20th.
        assert!(!p.records_now(tz, ModeKind::Home, at("2026-10-20T01:59:59Z")));
        assert!(p.records_now(tz, ModeKind::Home, at("2026-10-20T02:00:00Z")));
        assert!(p.records_now(tz, ModeKind::Home, at("2026-10-20T09:59:59Z")));
        assert!(!p.records_now(tz, ModeKind::Home, at("2026-10-20T10:00:00Z")));
        let away = LocalRecordingPlan {
            schedule: Some(RecordSchedule::Mode { mode: ModeKind::Away }),
            ..p
        };
        assert!(away.records_now(tz, ModeKind::Away, at("2026-10-20T12:00:00Z")));
        assert!(!away.records_now(tz, ModeKind::Home, at("2026-10-20T12:00:00Z")));
        let always = LocalRecordingPlan {
            record: LocalRecord::Continuous,
            schedule: None,
            ..LocalRecordingPlan::default()
        };
        assert!(always.records_now(tz, ModeKind::Home, at("2026-10-20T12:00:00Z")));
        assert!(!LocalRecordingPlan::default().records_now(tz, ModeKind::Home, at("2026-10-20T12:00:00Z")));
    }

    #[test]
    fn days_are_local_and_dst_days_have_23_or_25_hours() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let (from, to) = day_bounds("America/New_York", d("2026-10-17")).unwrap();
        assert_eq!((from, to), (at("2026-10-17T04:00:00Z"), at("2026-10-18T04:00:00Z")));
        // Fall back (1 Nov 2026): 25 hours.
        let (from, to) = day_bounds("America/New_York", d("2026-11-01")).unwrap();
        assert_eq!((to - from).num_hours(), 25);
        // Spring forward (8 Mar 2026): 23 hours.
        let (from, to) = day_bounds("America/New_York", d("2026-03-08")).unwrap();
        assert_eq!((to - from).num_hours(), 23);
        // An unknown zone is UTC.
        let (from, _) = day_bounds("Nowhere/Else", d("2026-10-17")).unwrap();
        assert_eq!(from, at("2026-10-17T00:00:00Z"));
    }

    #[test]
    fn contiguous_segments_are_one_run_and_gaps_split_them() {
        let seg = |s: &str, ms: u64, stream: StreamId| SegmentSpan {
            start: at(s),
            duration_ms: ms,
            stream,
            recording: false,
        };
        let runs = continuous_runs(&[
            seg("2026-10-17T10:00:00Z", 60_000, StreamId::Sub),
            // 2 ms late: the same run.
            seg("2026-10-17T10:01:00.002Z", 60_000, StreamId::Sub),
            // A 5 s gap: a new run.
            seg("2026-10-17T10:02:05Z", 30_000, StreamId::Sub),
            // HD while someone watched it: its own run.
            seg("2026-10-17T10:02:35Z", 10_000, StreamId::Main),
        ]);
        assert_eq!(runs.len(), 3, "{runs:?}");
        assert_eq!(
            runs[0],
            TimelineItem::Continuous {
                start: at("2026-10-17T10:00:00Z"),
                end: at("2026-10-17T10:02:00.002Z"),
                stream: StreamId::Sub,
                segments: 2,
                recording: false
            }
        );
        assert!(matches!(
            runs[2],
            TimelineItem::Continuous {
                stream: StreamId::Main,
                ..
            }
        ));
    }
}
