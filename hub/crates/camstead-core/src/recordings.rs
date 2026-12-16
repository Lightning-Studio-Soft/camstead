//! Places a camera's local recording times on the UTC timeline. Cameras
//! report their SD card in local time; the hub learns the camera's offset
//! from its clock (`CameraClock`) and shifts recordings made in the other
//! half of the year by the DST amount.

use chrono::{DateTime, NaiveDateTime, Utc};

use serde::{Deserialize, Serialize};

use crate::api::StreamId;
use crate::delivery::{AlarmWeek, Trigger};
use crate::driver::{CameraClock, DriverError};

/// The camera's UTC offset now, rounded to a quarter hour (clocks drift).
pub fn offset_now(clock: &CameraClock, utc_now: DateTime<Utc>) -> i64 {
    let secs = (clock.local_now - utc_now.naive_utc()).num_seconds();
    (secs as f64 / 900.0).round() as i64 * 900
}

/// When a recording made at camera-local `local` happened. `dst`: it was
/// made in summer time.
pub fn to_utc(local: NaiveDateTime, dst: bool, clock: &CameraClock, utc_now: DateTime<Utc>) -> DateTime<Utc> {
    let standard = offset_now(clock, utc_now) - if clock.dst_now { clock.dst_offset_secs } else { 0 };
    let offset = standard + if dst { clock.dst_offset_secs } else { 0 };
    (local - chrono::Duration::seconds(offset)).and_utc()
}

// ---- the card's recording schedule (2026-10-17) -----------------------------

/// `GET /v1/cameras/{id}/sd-schedule`: when the camera records to its card,
/// hour by hour, per trigger (Reolink `GetRecV20`'s `schedule.table`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SdSchedule {
    pub revision: String,
    /// One week per trigger the camera has; `timer` is around the clock.
    pub schedule: Vec<AlarmWeek>,
    /// What the card records each time (Reolink: both streams).
    pub streams: Vec<StreamId>,
}

/// `PUT /v1/cameras/{id}/sd-schedule`: only the weeks that change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SdSchedulePatch {
    pub revision: String,
    pub schedule: Vec<AlarmWeek>,
}

impl SdSchedule {
    /// With its `revision` filled in from what it holds.
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = crate::detection::revision(&self);
        self
    }

    pub fn week(&self, trigger: Trigger) -> Option<&AlarmWeek> {
        self.schedule.iter().find(|w| w.trigger == trigger)
    }

    /// Whether `patch` can be written over this (a fresh read).
    pub fn check(&self, patch: &SdSchedulePatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        let mut seen = std::collections::BTreeSet::new();
        for w in &patch.schedule {
            if self.week(w.trigger).is_none() {
                return Err(DriverError::Unsupported("a trigger the card doesn't have".into()));
            }
            if !seen.insert(w.trigger) {
                return Err(DriverError::InvalidSetting("each trigger once".into()));
            }
            if !w.valid() {
                return Err(DriverError::InvalidSetting("a week is 168 hours of 0 or 1".into()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn summer_and_winter_recordings() {
        // A camera in New York in October (EDT, UTC-4), 37 s fast.
        let utc_now = at("2026-10-09 12:00:00").and_utc();
        let clock = CameraClock {
            local_now: at("2026-10-09 08:00:37"),
            dst_offset_secs: 3600,
            dst_now: true,
        };
        assert_eq!(offset_now(&clock, utc_now), -4 * 3600);
        assert_eq!(
            to_utc(at("2026-10-08 06:51:52"), true, &clock, utc_now),
            at("2026-10-08 10:51:52").and_utc()
        );
        // Recorded in March before the change (EST, UTC-5).
        assert_eq!(
            to_utc(at("2026-03-01 06:00:00"), false, &clock, utc_now),
            at("2026-03-01 11:00:00").and_utc()
        );
    }

    #[test]
    fn no_daylight_saving() {
        // Lisbon in winter, DST disabled on the camera: UTC+0.
        let utc_now = at("2026-12-01 09:00:00").and_utc();
        let clock = CameraClock {
            local_now: at("2026-12-01 08:59:50"),
            dst_offset_secs: 0,
            dst_now: false,
        };
        assert_eq!(
            to_utc(at("2026-11-30 23:00:00"), false, &clock, utc_now),
            at("2026-11-30 23:00:00").and_utc()
        );
    }
}
