//! Camera time from the hub (`contracts/hub-api.md` → "Camera time from the
//! hub", ADR 0043): the hub keeps every camera's time zone, summer time and
//! clock in step with its own zone (an IANA name: Home & Away's
//! `timeZone`; in Phone only the phone's).
//!
//! A camera takes a zone as a standard offset and one summer time rule, the
//! way POSIX zones put it: the `week`th `weekday` of a month at a local time,
//! for the start and the end ([`crate::admin::DstMoment`]). [`zone_target`]
//! turns the zone's transitions this year (jiff's database) into that rule
//! and checks it against the zone itself, from now to the year's end, with
//! the camera's own reading of the rule ([`CameraTime::offset_at`]). When it
//! doesn't fit what the camera takes, the camera gets the zone's offset now
//! with its summer time off ([`SyncState::Nearest`]), and the hub writes the
//! next offset when the zone next changes ([`ZoneTarget::next_change`]).

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::admin::{CameraTime, CameraTimePatch, Dst, zone_rules};
use crate::driver::DriverError;

/// How far a camera's clock may be off before the hub sets it (seconds).
pub const CLOCK_TOLERANCE_SECONDS: i64 = 30;

/// A hub whose own clock says earlier than this hasn't set it yet (a board
/// without a battery-backed clock, before NTP): it leaves cameras' clocks
/// alone.
pub fn hub_clock_believable(now: DateTime<Utc>) -> bool {
    now.year() >= 2026
}

/// Where a camera's time stands with the hub's zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncState {
    /// Not checked yet (offline since the hub started, or just added).
    Pending,
    /// Its zone, summer time and clock are right.
    InStep,
    /// The zone doesn't fit what the camera takes: its offset now, summer
    /// time off, written again when the zone changes.
    Nearest,
    /// The hub doesn't know its own zone yet: only the clock is kept right.
    NoZone,
    /// The last check didn't finish.
    Failed,
    /// No time settings the hub can write.
    Unsupported,
}

/// Why a zone doesn't fit a camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NearestReason {
    /// The camera has no summer time settings.
    NoDst,
    /// Its summer time moves clocks by a step the camera doesn't take (Lord
    /// Howe's 30 minutes).
    DstStep,
    /// The offset is past what the camera takes.
    OffsetRange,
    /// This year's changes aren't one month-week-weekday rule.
    Irregular,
}

impl NearestReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoDst => "noDst",
            Self::DstStep => "dstStep",
            Self::OffsetRange => "offsetRange",
            Self::Irregular => "irregular",
        }
    }
}

/// One camera in `GET /v1/hub/time`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraTimeSync {
    pub camera_id: String,
    pub state: SyncState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<NearestReason>,
    /// An API error code, for `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::time::option")]
    pub checked_at: Option<DateTime<Utc>>,
    /// The last time the hub wrote the camera's zone or clock.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::time::option")]
    pub changed_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::time::option")]
    pub next_check_at: Option<DateTime<Utc>>,
}

impl CameraTimeSync {
    pub fn new(camera_id: &str, state: SyncState) -> Self {
        Self {
            camera_id: camera_id.to_string(),
            state,
            reason: None,
            error: None,
            checked_at: None,
            changed_at: None,
            next_check_at: None,
        }
    }
}

/// `GET /v1/hub/time`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubTime {
    /// The hub's zone; absent while it doesn't know it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    pub sync_cameras: bool,
    /// Empty while `sync_cameras` is off.
    #[serde(default)]
    pub cameras: Vec<CameraTimeSync>,
}

/// `PUT /v1/hub/time`: what's left out stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HubTimePatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_cameras: Option<bool>,
}

impl HubTimePatch {
    pub fn check(&self) -> Result<(), DriverError> {
        if let Some(z) = &self.time_zone
            && crate::zones::get(z.trim()).is_err()
        {
            return Err(DriverError::InvalidSetting(format!("unknown time zone {z}")));
        }
        Ok(())
    }
}

/// `follows` in `GET /v1/cameras/{id}/time`: the hub keeps this camera in
/// step with its zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneFollow {
    pub time_zone: String,
    pub state: SyncState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<NearestReason>,
}

/// What the hub writes so a camera follows a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoneTarget {
    /// The camera's standard offset, minutes east of UTC.
    pub utc_offset_minutes: i32,
    /// Its summer time; `None`: none (switched off where the camera has the
    /// settings).
    pub dst: Option<Dst>,
    /// Set when the zone doesn't fit: the offset is the zone's now.
    pub nearest: Option<NearestReason>,
    /// The zone's next change of offset (a `nearest` camera is written again
    /// then).
    pub next_change: Option<DateTime<Utc>>,
}

fn stamp(t: DateTime<Utc>) -> Option<Timestamp> {
    Timestamp::from_second(t.timestamp()).ok()
}

fn utc(t: Timestamp) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(t.as_second(), 0)
}

/// The zone's offset at `t`, minutes east.
fn zone_offset(tz: &TimeZone, t: DateTime<Utc>) -> i32 {
    stamp(t).map_or(0, |ts| tz.to_offset(ts).seconds() / 60)
}

/// The start of the year after `now`'s (UTC).
fn year_end(now: DateTime<Utc>) -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(now.year() + 1, 1, 1)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map_or(now + Duration::days(366), |d| d.and_utc())
}

/// The camera, set to `offset` and `dst`, gives the zone's offset at every
/// change of either between `now` and the year's end (and at `now`): both
/// are constant between their changes, so checking each side of each change
/// covers the whole span.
fn agrees(tz: &TimeZone, probe: &CameraTime, now: DateTime<Utc>) -> bool {
    let end = year_end(now);
    let mut points = vec![now];
    if let Some(from) = stamp(now) {
        for t in tz.following(from) {
            let Some(at) = utc(t.timestamp()) else { break };
            if at >= end {
                break;
            }
            points.extend([at - Duration::seconds(1), at]);
        }
    }
    if let Some(d) = probe.dst.filter(|d| d.enabled) {
        let std = Duration::minutes(i64::from(probe.utc_offset_minutes));
        let summer = std + Duration::minutes(i64::from(d.offset_minutes));
        for year in [now.year() - 1, now.year(), now.year() + 1] {
            let starts = d.start.local_in(year).map(|l| (l - std).and_utc());
            let ends = d.end.local_in(year).map(|l| (l - summer).and_utc());
            for at in [starts, ends].into_iter().flatten() {
                if now <= at && at < end {
                    points.extend([at - Duration::seconds(1), at]);
                }
            }
        }
    }
    points.iter().all(|t| probe.offset_at(*t) == zone_offset(tz, *t))
}

/// What `camera` should be set to so it follows `zone` (an IANA name) from
/// `now`: the zone's standard offset and this year's summer time rule when
/// they fit what the camera takes, else the zone's offset now with summer
/// time off ([`ZoneTarget::nearest`]).
pub fn zone_target(zone: &str, now: DateTime<Utc>, camera: &CameraTime) -> Result<ZoneTarget, DriverError> {
    let tz = crate::zones::get(zone).map_err(|_| DriverError::InvalidSetting("unknown time zone".into()))?;
    let next_change = stamp(now).and_then(|ts| tz.following(ts).next()).and_then(|t| utc(t.timestamp()));
    let (std, dst) = zone_rules(zone, now)?;
    let fits = || -> Result<Option<Dst>, NearestReason> {
        if std % 15 != 0 || !camera.offsets.accepts(i64::from(std)) {
            return Err(NearestReason::OffsetRange);
        }
        let dst = match (dst, camera.dst) {
            (None, _) => None,
            (Some(_), None) => return Err(NearestReason::NoDst),
            (Some(d), Some(_)) => {
                if !camera.dst_offsets.is_empty() && !camera.dst_offsets.contains(&d.offset_minutes) {
                    return Err(NearestReason::DstStep);
                }
                let same_day = (d.start.month, d.start.week, d.start.weekday) == (d.end.month, d.end.week, d.end.weekday);
                if !d.start.valid() || !d.end.valid() || same_day {
                    return Err(NearestReason::Irregular);
                }
                Some(d)
            }
        };
        let probe = CameraTime {
            utc_offset_minutes: std,
            dst: dst.or(camera.dst.map(|c| Dst { enabled: false, ..c })),
            ..camera.clone()
        };
        if !agrees(&tz, &probe, now) {
            return Err(NearestReason::Irregular);
        }
        Ok(dst)
    };
    Ok(match fits() {
        Ok(dst) => ZoneTarget {
            utc_offset_minutes: std,
            dst,
            nearest: None,
            next_change,
        },
        Err(reason) => {
            let now_offset = zone_offset(&tz, now);
            // Whole quarter hours, within what the camera takes.
            let quarters = (f64::from(now_offset) / 15.0).round() as i32 * 15;
            let offset = i64::from(quarters).clamp(camera.offsets.min, camera.offsets.max) as i32;
            let nearest = if offset != now_offset {
                Some(NearestReason::OffsetRange)
            } else if next_change.is_none() {
                // The zone never changes again (it gave up summer time this
                // year, as Morocco's did in September 2026): its offset now
                // is exact, whatever earlier this year looked like.
                None
            } else {
                Some(reason)
            };
            ZoneTarget {
                utc_offset_minutes: offset,
                dst: None,
                nearest,
                next_change,
            }
        }
    })
}

impl ZoneTarget {
    /// The camera already has it (a zone without summer time: the camera's
    /// own summer time switched off).
    pub fn in_step(&self, camera: &CameraTime) -> bool {
        camera.utc_offset_minutes == self.utc_offset_minutes
            && match self.dst {
                Some(d) => camera.dst == Some(d),
                None => camera.dst.is_none_or(|c| !c.enabled),
            }
    }

    /// The write that gives the camera this target (the clock goes with it).
    pub fn patch(&self, camera: &CameraTime) -> CameraTimePatch {
        let dst = match (self.dst, camera.dst) {
            (Some(d), _) => Some(d),
            (None, Some(c)) if c.enabled => Some(Dst { enabled: false, ..c }),
            _ => None,
        };
        CameraTimePatch {
            revision: camera.revision.clone(),
            zone: None,
            utc_offset_minutes: Some(self.utc_offset_minutes),
            dst,
            hour_format: None,
            date_format: None,
        }
    }

    /// When the hub checks this camera next: tomorrow, or when a `nearest`
    /// zone changes its offset, if that's sooner.
    pub fn next_check(&self, now: DateTime<Utc>, daily: Duration) -> DateTime<Utc> {
        let tomorrow = now + daily;
        match (self.nearest, self.next_change) {
            (Some(_), Some(at)) if at > now => tomorrow.min(at + Duration::seconds(1)),
            _ => tomorrow,
        }
    }
}

/// How far the camera's clock is off, as read between `from` and `to`
/// (the camera read it somewhere in between: the middle), seconds.
pub fn clock_drift(camera: &CameraTime, from: DateTime<Utc>, to: DateTime<Utc>) -> i64 {
    camera.drift_at(from + (to - from) / 2)
}

/// A drift worth setting the clock for.
pub fn clock_off(drift: i64) -> bool {
    drift.abs() > CLOCK_TOLERANCE_SECONDS
}

/// The write that sets only the camera's clock.
pub fn clock_patch(camera: &CameraTime) -> CameraTimePatch {
    CameraTimePatch {
        revision: camera.revision.clone(),
        zone: None,
        utc_offset_minutes: None,
        dst: None,
        hour_format: None,
        date_format: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admin::{DateFormat, DstMoment, HourFormat};
    use crate::ptz::Bounds;
    use chrono::NaiveDateTime;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn moment(month: u8, week: u8, hour: u8) -> DstMoment {
        DstMoment {
            month,
            week,
            weekday: 0,
            hour,
            minute: 0,
        }
    }

    /// What an E1 Pro has after a reset (2026-10-17): UTC-8, summer time
    /// off with a March-to-October rule, Reolink's ranges.
    fn e1_pro() -> CameraTime {
        CameraTime {
            revision: String::new(),
            utc_offset_minutes: -480,
            offsets: Bounds { min: -720, max: 780 },
            dst: Some(Dst {
                enabled: false,
                offset_minutes: 60,
                start: moment(3, 2, 2),
                end: moment(10, 5, 2),
            }),
            dst_offsets: vec![60, 120],
            hour_format: Some(HourFormat::H24),
            date_format: Some(DateFormat::Dmy),
            date_formats: vec![DateFormat::Mdy, DateFormat::Ymd, DateFormat::Dmy],
            local_time: NaiveDateTime::default(),
            dst_now: Some(false),
            drift_seconds: None,
            ntp: Some(true),
            follows: None,
        }
        .sealed()
    }

    /// `camera` once `target` is written.
    fn set(camera: &CameraTime, target: &ZoneTarget) -> CameraTime {
        camera.applied(&target.patch(camera))
    }

    /// The camera set to `zone` at `when` shows the zone's offset at each of
    /// `checks`.
    fn follows(zone: &str, when: &str, checks: &[(&str, i32)]) -> CameraTime {
        let camera = e1_pro();
        let target = zone_target(zone, at(when), &camera).unwrap();
        assert_eq!(target.nearest, None, "{zone}");
        let after = set(&camera, &target);
        assert!(target.in_step(&after) && !target.in_step(&camera) || zone == "America/Los_Angeles");
        for (t, offset) in checks {
            assert_eq!(after.offset_at(at(t)), *offset, "{zone} at {t}");
        }
        after
    }

    #[test]
    fn new_york_gets_its_us_rule() {
        let ny = follows(
            "America/New_York",
            "2026-10-17T21:34:10Z",
            &[
                ("2026-10-17T21:34:10Z", -240),
                ("2026-11-01T05:59:59Z", -240),
                ("2026-11-01T06:00:00Z", -300),
                ("2026-12-31T23:00:00Z", -300),
                ("2027-03-14T06:59:59Z", -300),
                ("2027-03-14T07:00:00Z", -240),
            ],
        );
        assert_eq!(ny.utc_offset_minutes, -300);
        let dst = ny.dst.unwrap();
        assert!(dst.enabled);
        assert_eq!((dst.start.month, dst.start.week, dst.start.hour), (3, 2, 2));
        assert_eq!((dst.end.month, dst.end.week, dst.end.hour), (11, 1, 2));
    }

    #[test]
    fn sydneys_summer_spans_the_new_year() {
        let syd = follows(
            "Australia/Sydney",
            "2026-10-17T21:34:10Z",
            &[
                ("2026-10-17T21:34:10Z", 660),
                ("2026-12-31T13:00:00Z", 660),
                ("2027-01-15T00:00:00Z", 660),
                // First Sunday of April 2027: 03:00 summer time = 16:00 UTC
                // the day before.
                ("2027-04-03T15:59:59Z", 660),
                ("2027-04-03T16:00:00Z", 600),
                ("2027-07-01T00:00:00Z", 600),
            ],
        );
        let dst = syd.dst.unwrap();
        assert_eq!((dst.start.month, dst.end.month), (10, 4));
        assert_eq!(syd.utc_offset_minutes, 600);
        // Checked in June too, in the southern winter.
        let winter = zone_target("Australia/Sydney", at("2026-06-01T00:00:00Z"), &e1_pro()).unwrap();
        assert_eq!(winter.nearest, None);
        assert_eq!(winter.dst, syd.dst);
    }

    #[test]
    fn kolkata_has_half_an_hour_and_no_summer_time() {
        let camera = e1_pro();
        let target = zone_target("Asia/Kolkata", at("2026-10-17T21:34:10Z"), &camera).unwrap();
        assert_eq!((target.utc_offset_minutes, target.dst, target.nearest), (330, None, None));
        assert_eq!(target.next_change, None);
        let after = set(&camera, &target);
        assert_eq!(after.utc_offset_minutes, 330);
        // The camera's own rule stays, switched off.
        assert_eq!(after.dst.unwrap().start, camera.dst.unwrap().start);
        assert!(!after.dst.unwrap().enabled);
        assert!(target.in_step(&after));
        assert_eq!(after.offset_at(at("2026-07-01T00:00:00Z")), 330);
        // A camera without summer time settings takes it as it is.
        let plain = CameraTime { dst: None, ..camera }.sealed();
        let t = zone_target("Asia/Kolkata", at("2026-10-17T21:34:10Z"), &plain).unwrap();
        assert_eq!(t.nearest, None);
        assert_eq!(t.patch(&plain).dst, None);
    }

    #[test]
    fn a_transition_day_needs_no_write() {
        // Set the day before New York's summer time ends, checked again
        // across the change and the day after: nothing to write.
        let camera = e1_pro();
        let set_on = zone_target("America/New_York", at("2026-10-31T12:00:00Z"), &camera).unwrap();
        let after = set(&camera, &set_on);
        for t in ["2026-11-01T05:30:00Z", "2026-11-01T06:30:00Z", "2026-11-02T12:00:00Z"] {
            let target = zone_target("America/New_York", at(t), &after).unwrap();
            assert!(target.in_step(&after), "{t}");
        }
        // And Europe's spring change, on its own day.
        let paris = zone_target("Europe/Paris", at("2026-03-29T00:59:59Z"), &camera).unwrap();
        let paris_cam = set(&camera, &paris);
        assert_eq!(paris_cam.offset_at(at("2026-03-29T00:59:59Z")), 60);
        assert_eq!(paris_cam.offset_at(at("2026-03-29T01:00:00Z")), 120);
        assert!(
            zone_target("Europe/Paris", at("2026-03-29T01:00:01Z"), &paris_cam)
                .unwrap()
                .in_step(&paris_cam)
        );
    }

    #[test]
    fn a_new_hub_zone_is_a_new_target() {
        let camera = e1_pro();
        let ny = set(
            &camera,
            &zone_target("America/New_York", at("2026-10-17T21:34:10Z"), &camera).unwrap(),
        );
        let lisbon = zone_target("Europe/Lisbon", at("2026-10-17T21:34:10Z"), &ny).unwrap();
        assert!(!lisbon.in_step(&ny));
        let after = set(&ny, &lisbon);
        assert_eq!(after.utc_offset_minutes, 0);
        assert_eq!(after.offset_at(at("2026-10-17T21:34:10Z")), 60);
        assert_eq!(after.offset_at(at("2026-10-25T01:00:00Z")), 0);
    }

    #[test]
    fn zones_that_dont_fit_get_their_offset_now() {
        let camera = e1_pro();
        // Lord Howe: summer time is 30 minutes, the camera takes whole hours.
        let howe = zone_target("Australia/Lord_Howe", at("2026-10-17T21:34:10Z"), &camera).unwrap();
        assert_eq!(howe.nearest, Some(NearestReason::DstStep));
        assert_eq!(howe.utc_offset_minutes, 660);
        assert_eq!(howe.dst, None);
        // It ends on the first Sunday of April 2027 at 02:00 summer time
        // (15:00 UTC the day before): the hub writes again just after.
        assert_eq!(howe.next_change, Some(at("2027-04-03T15:00:00Z")));
        assert_eq!(
            howe.next_check(at("2026-10-17T21:34:10Z"), Duration::days(1)),
            at("2026-10-18T21:34:10Z")
        );
        assert_eq!(
            howe.next_check(at("2027-04-03T14:00:00Z"), Duration::days(1)),
            at("2027-04-03T15:00:01Z")
        );
        let after = set(&camera, &howe);
        assert!(howe.in_step(&after));
        assert_eq!(after.offset_at(at("2026-10-17T21:34:10Z")), 660);
        // A camera without summer time settings, in a zone with it.
        let plain = CameraTime {
            dst: None,
            ..camera.clone()
        }
        .sealed();
        let ny = zone_target("America/New_York", at("2026-10-17T21:34:10Z"), &plain).unwrap();
        assert_eq!((ny.nearest, ny.utc_offset_minutes), (Some(NearestReason::NoDst), -240));
        assert_eq!(ny.next_change, Some(at("2026-11-01T06:00:00Z")));
        // Kiritimati is UTC+14; the camera stops at +13.
        let kiri = zone_target("Pacific/Kiritimati", at("2026-10-17T21:34:10Z"), &camera).unwrap();
        assert_eq!((kiri.nearest, kiri.utc_offset_minutes), (Some(NearestReason::OffsetRange), 780));
        // Chatham: +12:45, +13:45 in summer, which the camera's DST reaches.
        let chatham = zone_target("Pacific/Chatham", at("2026-10-17T21:34:10Z"), &camera).unwrap();
        assert_eq!((chatham.nearest, chatham.utc_offset_minutes), (None, 765));
    }

    #[test]
    fn an_irregular_year_is_caught() {
        // A rule that misses the zone's own change: the derived rule moved a
        // week, as Israel's "Friday before the last Sunday" does some years.
        let camera = e1_pro();
        let ny = zone_target("America/New_York", at("2026-10-17T21:34:10Z"), &camera).unwrap();
        let mut wrong = ny.dst.unwrap();
        wrong.end.week = 2;
        let probe = CameraTime {
            utc_offset_minutes: -300,
            dst: Some(wrong),
            ..camera.clone()
        };
        let tz = crate::zones::get("America/New_York").unwrap();
        assert!(!agrees(&tz, &probe, at("2026-10-17T21:34:10Z")));
        assert!(agrees(
            &tz,
            &CameraTime {
                utc_offset_minutes: -300,
                dst: ny.dst,
                ..camera.clone()
            },
            at("2026-10-17T21:34:10Z")
        ));
        // Israel this year still fits a rule of its own.
        let israel = zone_target("Asia/Jerusalem", at("2026-10-17T21:34:10Z"), &camera).unwrap();
        assert_eq!(israel.nearest, None);
        let after = set(&camera, &israel);
        assert_eq!(after.offset_at(at("2026-10-17T21:34:10Z")), 180);
        assert_eq!(after.offset_at(at("2026-11-01T00:00:00Z")), 120);
        // Morocco stopped summer time for Ramadan (February to March 2026),
        // then went back to +00 for good on 2026-09-20 (jiff's database):
        // this year's changes give a rule that's wrong from now on, and the
        // zone's offset now is exact, since it never changes again.
        let casablanca = zone_target("Africa/Casablanca", at("2026-10-17T21:34:10Z"), &camera).unwrap();
        assert_eq!(
            (
                casablanca.utc_offset_minutes,
                casablanca.dst,
                casablanca.nearest,
                casablanca.next_change
            ),
            (0, None, None, None)
        );
        // In the summer, before that, the Ramadan-shaped rule was the year's.
        let summer = zone_target("Africa/Casablanca", at("2026-06-01T00:00:00Z"), &camera).unwrap();
        assert_eq!(summer.utc_offset_minutes, 60);
        assert_eq!(summer.nearest, Some(NearestReason::Irregular));
        assert_eq!(summer.next_change, Some(at("2026-09-20T01:00:00Z")));
    }

    #[test]
    fn the_utc_zone_and_unknown_zones() {
        let camera = e1_pro();
        let utc_t = zone_target("UTC", at("2026-10-17T21:34:10Z"), &camera).unwrap();
        assert_eq!((utc_t.utc_offset_minutes, utc_t.dst, utc_t.nearest), (0, None, None));
        assert!(zone_target("Mars/Olympus", at("2026-10-17T21:34:10Z"), &camera).is_err());
        assert!(
            HubTimePatch {
                time_zone: Some("Mars/Olympus".into()),
                sync_cameras: None
            }
            .check()
            .is_err()
        );
        assert!(
            HubTimePatch {
                time_zone: Some("America/New_York".into()),
                sync_cameras: Some(true)
            }
            .check()
            .is_ok()
        );
    }

    #[test]
    fn clocks_are_set_only_past_the_tolerance() {
        let base = NaiveDate::from_ymd_opt(2026, 10, 17).unwrap().and_hms_opt(13, 34, 10).unwrap();
        let camera = CameraTime {
            local_time: base,
            ..e1_pro()
        };
        // Read between 21:34:00 and 21:34:20 UTC: the middle, 21:34:10, is
        // exactly what UTC-8 should say.
        assert_eq!(clock_drift(&camera, at("2026-10-17T21:34:00Z"), at("2026-10-17T21:34:20Z")), 0);
        assert!(!clock_off(30) && !clock_off(-30));
        assert!(clock_off(31) && clock_off(-31));
        let slow = clock_drift(&camera, at("2026-10-17T21:35:00Z"), at("2026-10-17T21:35:00Z"));
        assert_eq!(slow, -50);
        assert!(clock_off(slow));
        assert_eq!(clock_patch(&camera).utc_offset_minutes, None);
        assert!(hub_clock_believable(at("2026-01-01T00:00:00Z")));
        assert!(!hub_clock_believable(at("1970-01-01T00:00:10Z")));
    }

    #[test]
    fn hub_time_leaves_out_what_it_hasnt() {
        let unknown = HubTime {
            time_zone: None,
            sync_cameras: true,
            cameras: vec![CameraTimeSync::new("c1", SyncState::Pending)],
        };
        assert_eq!(
            serde_json::to_value(&unknown).unwrap(),
            serde_json::json!({ "syncCameras": true, "cameras": [{ "cameraId": "c1", "state": "pending" }] })
        );
        assert!(serde_json::from_value::<HubTimePatch>(serde_json::json!({ "zone": "UTC" })).is_err());
    }
}
