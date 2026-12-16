//! Time lapse, built by the hub with no re-encoding (ADR 0039,
//! `contracts/hub-api.md` → "Time lapse").
//!
//! The hub keeps one of the stream's keyframes every `intervalSeconds`
//! (a keyframe decodes on its own) for `spanMinutes`, and writes each as
//! one frame of an MP4 that plays at `fps`. The file is a clip
//! (`Clip.timelapse`), kept, so it shows in History and is copied to the
//! storage target like any clip. Per camera: started and stopped by hand,
//! or every day at a local time.
//!
//! Pure types and functions of the time they're given; the writer is
//! `camstead-hub`'s `timelapse`.

use std::ops::RangeInclusive;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::api::StreamId;
use crate::modes::{instant, parse_hm, timestamp};

pub const INTERVAL_SECONDS: RangeInclusive<u32> = 1..=3600;
/// Up to a week.
pub const SPAN_MINUTES: RangeInclusive<u32> = 1..=10_080;
/// A daily time lapse ends before the next day's starts.
pub const MAX_DAILY_SPAN_MINUTES: u32 = 1440;
/// Playback rates whose frame lasts a whole number of 90 kHz ticks.
pub const FPS_CHOICES: [u32; 9] = [10, 12, 15, 20, 24, 25, 30, 50, 60];
/// Frames in one time lapse (about 28 minutes at 30 fps).
pub const MAX_FRAMES: u64 = 50_000;
/// A time lapse's file stops growing here (the clip ends early).
pub const MAX_BYTES: u64 = 1 << 30;

/// When and how a camera's time lapse is taken
/// (`PUT /v1/cameras/{id}/timelapse`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelapseSettings {
    /// One frame every this many seconds (at most one keyframe each).
    pub interval_seconds: u32,
    /// How long it lasts.
    pub span_minutes: u32,
    /// The playback rate.
    pub fps: u32,
    /// The stream it samples. On a camera that serves one stream at a time
    /// a Standard time lapse holds nothing: it takes sub's keyframes while
    /// sub flows (not while someone watches HD).
    pub stream: StreamId,
    /// Every day at a local time; null: only by hand.
    pub daily: Option<DailyStart>,
}

impl Default for TimelapseSettings {
    fn default() -> Self {
        Self {
            interval_seconds: 10,
            span_minutes: 60,
            fps: 30,
            stream: StreamId::Sub,
            daily: None,
        }
    }
}

/// Every day at `start` (`HH:MM`) in `timeZone` (IANA). A time skipped by
/// DST moves forward by the gap; one that happens twice is the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyStart {
    pub start: String,
    pub time_zone: String,
}

impl TimelapseSettings {
    /// Why the settings can't be saved (`Ok` when they can).
    pub fn validate(&self) -> Result<(), String> {
        if !INTERVAL_SECONDS.contains(&self.interval_seconds) {
            return Err(format!(
                "the interval is {}-{} seconds",
                INTERVAL_SECONDS.start(),
                INTERVAL_SECONDS.end()
            ));
        }
        if !SPAN_MINUTES.contains(&self.span_minutes) {
            return Err(format!("the span is {}-{} minutes", SPAN_MINUTES.start(), SPAN_MINUTES.end()));
        }
        if !FPS_CHOICES.contains(&self.fps) {
            return Err(format!("the playback rate is one of {FPS_CHOICES:?} fps"));
        }
        if self.frames() > MAX_FRAMES {
            return Err(format!("at most {MAX_FRAMES} frames: a longer interval or a shorter span"));
        }
        if let Some(d) = &self.daily {
            crate::zones::get(&d.time_zone).map_err(|_| format!("unknown time zone {}", d.time_zone))?;
            parse_hm(&d.start).ok_or("the daily time is HH:MM")?;
            if self.span_minutes > MAX_DAILY_SPAN_MINUTES {
                return Err("a daily time lapse lasts a day at most".into());
            }
        }
        Ok(())
    }

    /// Frames a whole span gives (one at the start, then one an interval).
    pub fn frames(&self) -> u64 {
        let span = u64::from(self.span_minutes) * 60;
        span.div_ceil(u64::from(self.interval_seconds.max(1)))
    }

    /// One frame's length in 90 kHz ticks.
    pub fn frame_ticks(&self) -> u32 {
        90_000 / self.fps.max(1)
    }

    pub fn span(&self) -> Duration {
        Duration::minutes(i64::from(self.span_minutes))
    }
}

/// A time lapse being taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelapseRun {
    /// Its clip (`GET /v1/clips/{id}`), `recording` until it ends.
    pub clip_id: String,
    #[serde(with = "crate::time")]
    pub started_at: DateTime<Utc>,
    #[serde(with = "crate::time")]
    pub ends_at: DateTime<Utc>,
    /// Frames kept so far.
    pub frames: u64,
    /// The stream it samples.
    pub stream: StreamId,
    /// Started by the daily time, not by hand.
    pub scheduled: bool,
    /// A frame came in the last two intervals (false while the camera
    /// sends nothing, in privacy mode, or while a single-stream camera
    /// serves HD).
    pub capturing: bool,
}

/// `GET /v1/cameras/{id}/timelapse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timelapse {
    pub settings: TimelapseSettings,
    pub running: Option<TimelapseRun>,
    /// The camera serves one stream at a time (the E1 family).
    pub single_stream: bool,
    pub streams: Vec<StreamId>,
    /// False for a battery camera (it would stay awake).
    pub available: bool,
}

/// Which keyframes a time lapse keeps: the first, then the first one at or
/// after each interval. After a hole (the camera offline) it goes on from
/// the next keyframe, never with a burst of frames to catch up. Pure: the
/// time is given in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sampler {
    interval_ms: i64,
    next_ms: Option<i64>,
}

impl Sampler {
    pub fn new(interval_seconds: u32) -> Self {
        Self {
            interval_ms: i64::from(interval_seconds.max(1)) * 1000,
            next_ms: None,
        }
    }

    /// Goes on from a time lapse that already kept a frame due at `next_ms`
    /// (a restart).
    pub fn resume(interval_seconds: u32, next_ms: i64) -> Self {
        Self {
            next_ms: Some(next_ms),
            ..Self::new(interval_seconds)
        }
    }

    /// Whether a keyframe that came at `now_ms` is kept.
    pub fn take(&mut self, now_ms: i64) -> bool {
        match self.next_ms {
            Some(next) if now_ms < next => false,
            Some(next) => {
                let mut due = next + self.interval_ms;
                if due <= now_ms {
                    // A hole longer than an interval: start the count again.
                    due = now_ms + self.interval_ms;
                }
                self.next_ms = Some(due);
                true
            }
            None => {
                self.next_ms = Some(now_ms + self.interval_ms);
                true
            }
        }
    }

    /// When the next frame is due.
    pub fn next_ms(&self) -> Option<i64> {
        self.next_ms
    }
}

/// The local date at `at` in `tz`.
pub fn local_date(tz: &str, at: DateTime<Utc>) -> Option<NaiveDate> {
    let zone = crate::zones::get(tz).ok()?;
    let d = zone.to_datetime(timestamp(at)?).date();
    NaiveDate::from_ymd_opt(i32::from(d.year()), d.month() as u32, d.day() as u32)
}

/// When `daily` starts on local `date`.
pub fn daily_start_on(daily: &DailyStart, date: NaiveDate) -> Option<DateTime<Utc>> {
    use chrono::Datelike;
    let zone = crate::zones::get(&daily.time_zone).ok()?;
    let time = parse_hm(&daily.start)?;
    let d = jiff::civil::Date::new(date.year() as i16, date.month() as i8, date.day() as i8).ok()?;
    let t = instant(&zone, d, time)?;
    DateTime::from_timestamp(t.as_second(), t.subsec_nanosecond() as u32)
}

/// A daily time lapse due at `now`: the local day it belongs to and when
/// it ends. `last_day` is the last day one was started; one that couldn't
/// start on time (the hub was off) still covers the rest of its span.
pub fn daily_due(settings: &TimelapseSettings, last_day: Option<NaiveDate>, now: DateTime<Utc>) -> Option<(NaiveDate, DateTime<Utc>)> {
    let daily = settings.daily.as_ref()?;
    let today = local_date(&daily.time_zone, now)?;
    // Yesterday's may still be on (a span past midnight).
    for day in [today.pred_opt()?, today] {
        if last_day.is_some_and(|d| d >= day) {
            continue;
        }
        let start = daily_start_on(daily, day)?;
        let end = start + settings.span();
        if start <= now && now < end {
            return Some((day, end));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn one_keyframe_an_interval_and_no_burst_after_a_hole() {
        let mut s = Sampler::new(10);
        // Keyframes every 2 s (the E1 Pro's main stream).
        let kept: Vec<i64> = (0..=60).step_by(2).map(|t| t * 1000).filter(|t| s.take(*t)).collect();
        assert_eq!(kept, vec![0, 10_000, 20_000, 30_000, 40_000, 50_000, 60_000]);
        // Keyframes every 4 s (the reset E1 Pro's sub): never early, the
        // count goes on from when each was due.
        let mut s = Sampler::new(10);
        let kept: Vec<i64> = (0..=60).step_by(4).map(|t| t * 1000).filter(|t| s.take(*t)).collect();
        assert_eq!(kept, vec![0, 12_000, 20_000, 32_000, 40_000, 52_000, 60_000]);
        // The camera went away for a minute: one frame when it's back, then
        // on from there.
        let mut s = Sampler::new(10);
        assert!(s.take(0));
        assert!(s.take(75_000));
        assert!(!s.take(80_000));
        assert!(s.take(85_000));
        assert_eq!(s.next_ms(), Some(95_000));
        // A restart goes on where it was.
        let mut r = Sampler::resume(10, 95_000);
        assert!(!r.take(94_000));
        assert!(r.take(95_000));
    }

    #[test]
    fn settings() {
        let s = TimelapseSettings::default();
        assert_eq!(s.validate(), Ok(()));
        assert_eq!(s.frames(), 360);
        assert_eq!(s.frame_ticks(), 3000);
        for fps in FPS_CHOICES {
            assert_eq!(90_000 % fps, 0, "{fps}");
        }
        let bad = [
            TimelapseSettings {
                interval_seconds: 0,
                ..s.clone()
            },
            TimelapseSettings {
                span_minutes: 10_081,
                ..s.clone()
            },
            TimelapseSettings { fps: 29, ..s.clone() },
            // A week at one a second.
            TimelapseSettings {
                interval_seconds: 1,
                span_minutes: 10_080,
                ..s.clone()
            },
            TimelapseSettings {
                daily: Some(DailyStart {
                    start: "6:00".into(),
                    time_zone: "UTC".into(),
                }),
                ..s.clone()
            },
            TimelapseSettings {
                daily: Some(DailyStart {
                    start: "06:00".into(),
                    time_zone: "Mars/Olympus".into(),
                }),
                ..s.clone()
            },
            TimelapseSettings {
                span_minutes: 1441,
                daily: Some(DailyStart {
                    start: "06:00".into(),
                    time_zone: "UTC".into(),
                }),
                ..s.clone()
            },
        ];
        for b in bad {
            assert!(b.validate().is_err(), "{b:?}");
        }
        // Ten minutes at one every 10 s: 60 frames, 2 s at 30 fps.
        let qa = TimelapseSettings { span_minutes: 10, ..s };
        assert_eq!(qa.frames(), 60);
    }

    #[test]
    fn a_daily_time_lapse_starts_once_a_day_at_local_time() {
        let s = TimelapseSettings {
            span_minutes: 120,
            daily: Some(DailyStart {
                start: "06:00".into(),
                time_zone: "America/New_York".into(),
            }),
            ..TimelapseSettings::default()
        };
        // 06:00 EDT is 10:00 UTC on 2026-10-17.
        assert_eq!(daily_due(&s, None, utc("2026-10-17T09:59:00Z")), None);
        assert_eq!(
            daily_due(&s, None, utc("2026-10-17T10:00:00Z")),
            Some((day("2026-10-17"), utc("2026-10-17T12:00:00Z")))
        );
        // Once a day.
        assert_eq!(daily_due(&s, Some(day("2026-10-17")), utc("2026-10-17T10:05:00Z")), None);
        // The hub was off at 06:00: it covers what's left of the span.
        assert_eq!(
            daily_due(&s, Some(day("2026-10-16")), utc("2026-10-17T11:00:00Z")),
            Some((day("2026-10-17"), utc("2026-10-17T12:00:00Z")))
        );
        assert_eq!(
            daily_due(&s, Some(day("2026-10-16")), utc("2026-10-17T12:00:00Z")),
            None,
            "the span is over"
        );
        // DST: 06:00 EST is 11:00 UTC on 2026-11-02.
        assert_eq!(daily_due(&s, Some(day("2026-11-01")), utc("2026-11-02T10:30:00Z")), None);
        assert!(daily_due(&s, Some(day("2026-11-01")), utc("2026-11-02T11:00:00Z")).is_some());
        // No daily time: never.
        assert_eq!(daily_due(&TimelapseSettings::default(), None, utc("2026-10-17T10:00:00Z")), None);
    }

    #[test]
    fn a_daily_span_past_midnight_belongs_to_the_day_it_starts() {
        let s = TimelapseSettings {
            span_minutes: 8 * 60,
            daily: Some(DailyStart {
                start: "22:00".into(),
                time_zone: "UTC".into(),
            }),
            ..TimelapseSettings::default()
        };
        // Started at 23:00 after a restart missed 22:00: still yesterday's at 01:00.
        assert_eq!(
            daily_due(&s, Some(day("2026-10-15")), utc("2026-10-17T01:00:00Z")),
            Some((day("2026-10-16"), utc("2026-10-17T06:00:00Z")))
        );
        assert_eq!(daily_due(&s, Some(day("2026-10-16")), utc("2026-10-17T01:00:00Z")), None);
    }

    #[test]
    fn a_skipped_local_time_moves_forward() {
        // New York skips 02:00-03:00 on 2026-03-08: 02:30 starts at 03:30 EDT (07:30Z).
        let d = DailyStart {
            start: "02:30".into(),
            time_zone: "America/New_York".into(),
        };
        assert_eq!(daily_start_on(&d, day("2026-03-08")), Some(utc("2026-03-08T07:30:00Z")));
        // 01:30 happens twice on 2026-11-01: the first (EDT, 05:30Z).
        let d = DailyStart {
            start: "01:30".into(),
            time_zone: "America/New_York".into(),
        };
        assert_eq!(daily_start_on(&d, day("2026-11-01")), Some(utc("2026-11-01T05:30:00Z")));
    }
}
