//! The camera's SD card over the HTTPS API: `GetHddInfo`, `Search` (days
//! with recordings, a day's files) and `Download` (a file, with `Range`), as
//! seen on the E1 Pro (fw 3.1.0.4417). Recordings are short motion files
//! (about 30 s each) under `Mp4Record/<yyyy-mm-dd>/`, in camera-local time.

use camstead_core::api::StreamId;
use camstead_core::driver::SdFile;
use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{Value, json};

/// An SD card is in and mounted.
pub fn card_mounted(hdd: &Value) -> bool {
    hdd["HddInfo"]
        .as_array()
        .is_some_and(|disks| disks.iter().any(|d| d["mount"].as_u64() == Some(1)))
}

/// `Search` for a month's day table (`onlyStatus` 1) or a day's files.
pub fn search_param(from: NaiveDateTime, to: NaiveDateTime, only_status: bool, stream: StreamId) -> Value {
    use chrono::{Datelike, Timelike};
    let t = |d: NaiveDateTime| {
        json!({
            "year": d.year(), "mon": d.month(), "day": d.day(),
            "hour": d.hour(), "min": d.minute(), "sec": d.second(),
        })
    };
    json!({ "Search": {
        "channel": 0,
        "onlyStatus": u8::from(only_status),
        "streamType": stream.as_str(),
        "StartTime": t(from),
        "EndTime": t(to),
    }})
}

/// Days of `year`-`month` with recordings, from `SearchResult.Status`
/// (`table`: one character per day, `1` = recordings).
pub fn parse_days(value: &Value, year: i32, month: u32) -> Vec<u32> {
    let mut days = Vec::new();
    for s in value["SearchResult"]["Status"].as_array().into_iter().flatten() {
        if s["year"].as_i64() != Some(i64::from(year)) || s["mon"].as_u64() != Some(u64::from(month)) {
            continue;
        }
        for (i, c) in s["table"].as_str().unwrap_or("").chars().enumerate() {
            if c == '1' {
                days.push(i as u32 + 1);
            }
        }
    }
    days.sort_unstable();
    days.dedup();
    days
}

fn time(v: &Value) -> Option<NaiveDateTime> {
    let n = |k: &str| v[k].as_u64().and_then(|x| u32::try_from(x).ok());
    NaiveDate::from_ymd_opt(i32::try_from(v["year"].as_i64()?).ok()?, n("mon")?, n("day")?)?.and_hms_opt(n("hour")?, n("min")?, n("sec")?)
}

/// A day's files from `SearchResult.File`, oldest first. The size is a
/// string on this firmware; `_DST` in the name marks summer time.
pub fn parse_files(value: &Value) -> Vec<SdFile> {
    let mut files: Vec<SdFile> = value["SearchResult"]["File"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let name = f["name"].as_str()?.to_string();
            if !valid_name(&name) {
                return None;
            }
            let size = f["size"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .or_else(|| f["size"].as_u64())
                .unwrap_or(0);
            let stream = if f["type"].as_str() == Some("main") {
                StreamId::Main
            } else {
                StreamId::Sub
            };
            let base = name.rsplit('/').next().unwrap_or(&name);
            Some(SdFile {
                dst: base.contains("_DST"),
                start: time(&f["StartTime"])?,
                end: time(&f["EndTime"])?,
                size_bytes: size,
                stream,
                name,
            })
        })
        .collect();
    files.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.name.cmp(&b.name)));
    files
}

/// A path the camera could have given: `Mp4Record/<yyyy-mm-dd>/<letters,
/// digits, _>.mp4`. Anything else is refused before it reaches a URL.
pub fn valid_name(name: &str) -> bool {
    let mut parts = name.split('/');
    let (Some("Mp4Record"), Some(day), Some(file), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok()
        && file.len() <= 128
        && file
            .strip_suffix(".mp4")
            .is_some_and(|stem| !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// How long a reading of the camera's clock places its card files
/// (2026-10-17 polish). Only its offset from UTC matters (to the quarter
/// hour), which changes with its zone (a hub's write forgets the reading)
/// or summer time: so a card listing is one HTTPS request, the search,
/// not two (reolink_aio keeps the zone it read too).
pub const CLOCK_KEPT: std::time::Duration = std::time::Duration::from_secs(300);

/// The camera's clock as read at [Self::at]: its local time then, and its
/// summer time shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockReading {
    pub at: std::time::Instant,
    pub local: NaiveDateTime,
    pub dst_offset_secs: i64,
}

impl ClockReading {
    /// The camera's local time at `now` and its DST shift, while the
    /// reading is younger than [CLOCK_KEPT].
    pub fn at_instant(&self, now: std::time::Instant) -> Option<(NaiveDateTime, i64)> {
        let age = now.checked_duration_since(self.at)?;
        if age >= CLOCK_KEPT {
            return None;
        }
        Some((self.local + chrono::Duration::from_std(age).ok()?, self.dst_offset_secs))
    }
}

/// `GetTime`: the camera's local time now and its DST shift in seconds.
pub fn parse_clock(value: &Value) -> Option<(NaiveDateTime, i64)> {
    let now = time(&value["Time"])?;
    let dst = &value["Dst"];
    let shift = if dst["enable"].as_u64() == Some(1) {
        dst["offset"].as_i64().unwrap_or(1) * 3600
    } else {
        0
    };
    Some((now, shift))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Shapes as the E1 Pro returns them; names are synthetic.
    fn search_reply() -> Value {
        json!({ "SearchResult": {
            "channel": 0,
            "Status": [{ "mon": 10, "table": "0001111100000000000000000000000", "year": 2026 }],
            "File": [
                {
                    "StartTime": { "year": 2026, "mon": 10, "day": 8, "hour": 23, "min": 35, "sec": 13 },
                    "EndTime": { "year": 2026, "mon": 10, "day": 8, "hour": 23, "min": 35, "sec": 39 },
                    "frameRate": 0, "height": 0, "width": 0, "type": "sub", "size": "856386",
                    "name": "Mp4Record/2026-10-08/RecS0A_DST20261008_233513_233539_0_1_D1142.mp4"
                },
                {
                    "StartTime": { "year": 2026, "mon": 10, "day": 8, "hour": 6, "min": 51, "sec": 52 },
                    "EndTime": { "year": 2026, "mon": 10, "day": 8, "hour": 6, "min": 52, "sec": 21 },
                    "frameRate": 0, "height": 0, "width": 0, "type": "sub", "size": "897029",
                    "name": "Mp4Record/2026-10-08/RecS0A_DST20261008_065152_065221_0_1_DB005.mp4"
                },
                {
                    "StartTime": { "year": 2026, "mon": 10, "day": 8, "hour": 7, "min": 0, "sec": 0 },
                    "EndTime": { "year": 2026, "mon": 10, "day": 8, "hour": 7, "min": 0, "sec": 30 },
                    "type": "sub", "size": "1",
                    "name": "../../etc/passwd"
                }
            ]
        }})
    }

    #[test]
    fn days_with_recordings() {
        assert_eq!(parse_days(&search_reply(), 2026, 10), [4, 5, 6, 7, 8]);
        assert!(parse_days(&search_reply(), 2026, 9).is_empty());
    }

    #[test]
    fn a_days_files_oldest_first() {
        let files = parse_files(&search_reply());
        assert_eq!(files.len(), 2, "a name the camera can't give is dropped");
        let first = &files[0];
        assert_eq!(first.start.to_string(), "2026-10-08 06:51:52");
        assert_eq!(first.end.to_string(), "2026-10-08 06:52:21");
        assert_eq!((first.size_bytes, first.stream, first.dst), (897_029, StreamId::Sub, true));
    }

    #[test]
    fn only_camera_paths_pass() {
        assert!(valid_name("Mp4Record/2026-10-08/RecS0A_DST20261008_065152_065221_0_1_DB005.mp4"));
        for bad in [
            "Mp4Record/2026-10-08/../x.mp4",
            "Mp4Record/2026-13-08/a.mp4",
            "Mp4Record/2026-10-08/a.mp4&cmd=Reboot",
            "Other/2026-10-08/a.mp4",
            "Mp4Record/2026-10-08/.mp4",
            "Mp4Record/2026-10-08/a.mp4/b",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn card_and_clock() {
        assert!(card_mounted(&json!({ "HddInfo": [{ "mount": 1, "capacity": 488095 }] })));
        assert!(!card_mounted(&json!({ "HddInfo": [{ "mount": 0 }] })));
        assert!(!card_mounted(&json!({ "HddInfo": [] })));
        let clock = json!({
            "Time": { "year": 2026, "mon": 10, "day": 9, "hour": 8, "min": 15, "sec": 0, "timeZone": 18000 },
            "Dst": { "enable": 1, "offset": 1 }
        });
        let (now, shift) = parse_clock(&clock).unwrap();
        assert_eq!((now.to_string().as_str(), shift), ("2026-10-09 08:15:00", 3600));
    }

    #[test]
    fn a_clock_reading_moves_on_and_then_is_read_again() {
        let at = std::time::Instant::now();
        let local = NaiveDate::from_ymd_opt(2026, 10, 17).unwrap().and_hms_opt(21, 42, 0).unwrap();
        let r = ClockReading {
            at,
            local,
            dst_offset_secs: 3600,
        };
        let later = at + std::time::Duration::from_secs(90);
        let (now, shift) = r.at_instant(later).unwrap();
        assert_eq!((now.to_string().as_str(), shift), ("2026-10-17 21:43:30", 3600));
        assert!(r.at_instant(at + CLOCK_KEPT).is_none(), "too old: GetTime again");
        // A reading from after `now` (another thread's) isn't used backwards.
        assert!(r.at_instant(at - std::time::Duration::from_secs(1)).is_none());
    }
}
