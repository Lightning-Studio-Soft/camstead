//! Automatic Home/Away (research §8, phase 2): schedules in the hub's time
//! zone and household presence. Pure functions of the time they're given, so
//! DST and midnight are testable; the hub decides when to apply them.

use chrono::{DateTime, Utc};
use jiff::Timestamp;
use jiff::civil;
use jiff::tz::TimeZone;

use crate::api::{ModeAutomation, ModeKind, Weekday};

pub const MAX_RULES: usize = 20;

/// Why an automation can't be saved (`Ok` when it can).
pub fn validate(a: &ModeAutomation) -> Result<(), String> {
    crate::zones::get(&a.time_zone).map_err(|_| format!("unknown time zone {}", a.time_zone))?;
    if a.schedule.len() > MAX_RULES {
        return Err(format!("at most {MAX_RULES} schedule rules"));
    }
    for (i, rule) in a.schedule.iter().enumerate() {
        let n = i + 1;
        if rule.days.is_empty() {
            return Err(format!("rule {n}: pick at least one day"));
        }
        let mut days = rule.days.clone();
        days.sort();
        days.dedup();
        if days.len() != rule.days.len() {
            return Err(format!("rule {n}: a day is listed twice"));
        }
        let (Some(start), Some(end)) = (parse_hm(&rule.start), parse_hm(&rule.end)) else {
            return Err(format!("rule {n}: times are HH:MM"));
        };
        if start == end {
            return Err(format!("rule {n}: start and end are the same"));
        }
    }
    Ok(())
}

pub(crate) fn parse_hm(s: &str) -> Option<civil::Time> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    civil::Time::new(h.parse().ok()?, m.parse().ok()?, 0, 0).ok()
}

pub(crate) fn weekday(date: civil::Date) -> Weekday {
    match date.weekday() {
        civil::Weekday::Monday => Weekday::Mon,
        civil::Weekday::Tuesday => Weekday::Tue,
        civil::Weekday::Wednesday => Weekday::Wed,
        civil::Weekday::Thursday => Weekday::Thu,
        civil::Weekday::Friday => Weekday::Fri,
        civil::Weekday::Saturday => Weekday::Sat,
        civil::Weekday::Sunday => Weekday::Sun,
    }
}

/// A local wall time in `tz`. One skipped by DST moves forward by the gap;
/// one that happens twice is the earlier.
pub(crate) fn instant(tz: &TimeZone, date: civil::Date, time: civil::Time) -> Option<Timestamp> {
    tz.to_ambiguous_zoned(date.to_datetime(time))
        .compatible()
        .ok()
        .map(|z| z.timestamp())
}

pub(crate) fn timestamp(t: DateTime<Utc>) -> Option<Timestamp> {
    Timestamp::new(t.timestamp(), t.timestamp_subsec_nanos() as i32).ok()
}

/// The mode the schedule asks for at `at`: the last listed rule active then.
pub fn scheduled_mode(a: &ModeAutomation, at: DateTime<Utc>) -> Option<ModeKind> {
    let tz = crate::zones::get(&a.time_zone).ok()?;
    let now = timestamp(at)?;
    let today = tz.to_datetime(now).date();
    let mut active = None;
    for rule in &a.schedule {
        let (Some(start), Some(end)) = (parse_hm(&rule.start), parse_hm(&rule.end)) else {
            continue;
        };
        // A rule active now started today, or yesterday if it runs past midnight.
        for day in [today.yesterday().ok(), Some(today)].into_iter().flatten() {
            if !rule.days.contains(&weekday(day)) {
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
            if let (Some(from), Some(to)) = (instant(&tz, day, start), instant(&tz, end_day, end))
                && from <= now
                && now < to
            {
                active = Some(rule.mode);
            }
        }
    }
    active
}

/// Home when any participating phone is home, Away when all of them have
/// left; nothing to say without participants.
pub fn household_mode(presence: impl IntoIterator<Item = bool>) -> Option<ModeKind> {
    let mut anyone = false;
    for home in presence {
        if home {
            return Some(ModeKind::Home);
        }
        anyone = true;
    }
    anyone.then_some(ModeKind::Away)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;
    use crate::api::ScheduleRule;

    fn rule(days: &[Weekday], start: &str, end: &str, mode: ModeKind) -> ScheduleRule {
        ScheduleRule {
            days: days.to_vec(),
            start: start.into(),
            end: end.into(),
            mode,
        }
    }

    fn auto(tz: &str, schedule: Vec<ScheduleRule>) -> ModeAutomation {
        ModeAutomation {
            presence: false,
            schedule,
            time_zone: tz.into(),
        }
    }

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    #[test]
    fn weekday_hours() {
        // 2026-10-05 is a Monday.
        let a = auto("UTC", vec![rule(&[Weekday::Mon], "09:00", "17:00", ModeKind::Away)]);
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 8, 59)), None);
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 9, 0)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 16, 59)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 17, 0)), None, "the end is exclusive");
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 6, 10, 0)), None, "Tuesday");
    }

    #[test]
    fn past_midnight_belongs_to_the_day_it_starts() {
        // Friday night 22:00 to Saturday 06:00 (2026-10-09 is a Friday).
        let a = auto("UTC", vec![rule(&[Weekday::Fri], "22:00", "06:00", ModeKind::Away)]);
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 9, 21, 59)), None);
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 9, 23, 30)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 10, 5, 59)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 10, 6, 0)), None);
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 10, 23, 0)), None, "Saturday night isn't listed");
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 9, 3, 0)), None, "Thursday night isn't listed");
    }

    #[test]
    fn local_time_zone() {
        // 09:00-17:00 in New York (EDT, UTC-4, on 2026-10-05).
        let a = auto("America/New_York", vec![rule(&[Weekday::Mon], "09:00", "17:00", ModeKind::Away)]);
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 12, 59)), None);
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 13, 0)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 21, 0)), None);
    }

    #[test]
    fn spring_forward() {
        // New York skips 02:00-03:00 on Sunday 2026-03-08 (EST UTC-5 → EDT UTC-4).
        let skipped = auto("America/New_York", vec![rule(&[Weekday::Sun], "02:30", "04:00", ModeKind::Away)]);
        // 02:30 doesn't exist: it starts at 03:30 EDT (07:30Z).
        assert_eq!(scheduled_mode(&skipped, utc(2026, 3, 8, 7, 29)), None);
        assert_eq!(scheduled_mode(&skipped, utc(2026, 3, 8, 7, 30)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&skipped, utc(2026, 3, 8, 8, 0)), None, "04:00 EDT");

        // 01:00 EST (06:00Z) to 05:00 EDT (09:00Z) lasts three real hours.
        let across = auto("America/New_York", vec![rule(&[Weekday::Sun], "01:00", "05:00", ModeKind::Away)]);
        assert_eq!(scheduled_mode(&across, utc(2026, 3, 8, 6, 0)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&across, utc(2026, 3, 8, 8, 59)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&across, utc(2026, 3, 8, 9, 0)), None);
    }

    #[test]
    fn fall_back() {
        // New York repeats 01:00-02:00 on Sunday 2026-11-01 (EDT UTC-4 → EST UTC-5).
        let a = auto("America/New_York", vec![rule(&[Weekday::Sun], "01:30", "02:30", ModeKind::Home)]);
        // 01:30 happens twice: it starts at the first one (05:30Z) and ends at 02:30 EST (07:30Z).
        assert_eq!(scheduled_mode(&a, utc(2026, 11, 1, 5, 29)), None);
        assert_eq!(scheduled_mode(&a, utc(2026, 11, 1, 5, 30)), Some(ModeKind::Home));
        assert_eq!(
            scheduled_mode(&a, utc(2026, 11, 1, 6, 45)),
            Some(ModeKind::Home),
            "the second 01:45"
        );
        assert_eq!(scheduled_mode(&a, utc(2026, 11, 1, 7, 30)), None);
    }

    #[test]
    fn the_last_listed_rule_wins_an_overlap() {
        let a = auto(
            "UTC",
            vec![
                rule(&[Weekday::Mon], "08:00", "18:00", ModeKind::Away),
                rule(&[Weekday::Mon], "12:00", "13:00", ModeKind::Home),
            ],
        );
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 11, 0)), Some(ModeKind::Away));
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 12, 30)), Some(ModeKind::Home));
        assert_eq!(scheduled_mode(&a, utc(2026, 10, 5, 13, 30)), Some(ModeKind::Away));
    }

    #[test]
    fn household() {
        assert_eq!(household_mode([]), None);
        assert_eq!(household_mode([false, false]), Some(ModeKind::Away));
        assert_eq!(household_mode([false, true]), Some(ModeKind::Home));
    }

    #[test]
    fn validation() {
        assert!(validate(&auto("UTC", vec![rule(&[Weekday::Mon], "09:00", "17:00", ModeKind::Away)])).is_ok());
        let bad = [
            auto("Mars/Olympus", vec![]),
            auto("UTC", vec![rule(&[], "09:00", "17:00", ModeKind::Away)]),
            auto("UTC", vec![rule(&[Weekday::Mon, Weekday::Mon], "09:00", "17:00", ModeKind::Away)]),
            auto("UTC", vec![rule(&[Weekday::Mon], "9:00", "17:00", ModeKind::Away)]),
            auto("UTC", vec![rule(&[Weekday::Mon], "24:00", "17:00", ModeKind::Away)]),
            auto("UTC", vec![rule(&[Weekday::Mon], "09:00", "09:00", ModeKind::Away)]),
            auto("UTC", vec![rule(&[Weekday::Mon], "09:00", "17:00", ModeKind::Away); MAX_RULES + 1]),
        ];
        for a in bad {
            assert!(validate(&a).is_err(), "{a:?}");
        }
    }
}
