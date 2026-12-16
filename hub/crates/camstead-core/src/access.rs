//! Who may see what (ADR 0009): guest end dates and set hours. Pure
//! functions of the time they're given, so DST and midnight are testable.

use chrono::{DateTime, Duration, Utc};

use crate::api::{GuestAccess, GuestHours};
use crate::modes::{instant, parse_hm, timestamp, weekday};

/// A guest's end date can be at most this far ahead.
pub const MAX_GUEST_DAYS: i64 = 366;

/// Where a guest stands at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestState {
    Active,
    /// Outside the set hours; `from` is when they next start (none before
    /// the end date).
    OutsideHours {
        from: Option<DateTime<Utc>>,
    },
    /// Past the end date: the hub removes the device.
    Ended,
}

/// Why a guest's access can't be saved (`Ok` when it can).
pub fn validate_guest(g: &GuestAccess, now: DateTime<Utc>) -> Result<(), String> {
    if g.until <= now {
        return Err("the end date has passed".into());
    }
    if g.until > now + Duration::days(MAX_GUEST_DAYS) {
        return Err(format!("the end date is at most {MAX_GUEST_DAYS} days ahead"));
    }
    if let Some(h) = &g.hours {
        validate_hours(h)?;
    }
    Ok(())
}

/// Why set hours (a guest's, quiet hours) can't be saved.
pub fn validate_hours(h: &GuestHours) -> Result<(), String> {
    crate::zones::get(&h.time_zone).map_err(|_| format!("unknown time zone {}", h.time_zone))?;
    if h.days.is_empty() {
        return Err("pick at least one day".into());
    }
    let mut days = h.days.clone();
    days.sort();
    days.dedup();
    if days.len() != h.days.len() {
        return Err("a day is listed twice".into());
    }
    let (Some(start), Some(end)) = (parse_hm(&h.start), parse_hm(&h.end)) else {
        return Err("times are HH:MM".into());
    };
    if start == end {
        return Err("start and end are the same".into());
    }
    Ok(())
}

/// Whether `at` falls inside set hours (false when they can't be read).
pub fn in_hours(h: &GuestHours, at: DateTime<Utc>) -> bool {
    windows(h, at).is_some_and(|(inside, _)| inside)
}

/// A guest's access at `now`.
pub fn guest_state(g: &GuestAccess, now: DateTime<Utc>) -> GuestState {
    if now >= g.until {
        return GuestState::Ended;
    }
    let Some(hours) = &g.hours else {
        return GuestState::Active;
    };
    match windows(hours, now) {
        Some((true, _)) => GuestState::Active,
        Some((false, next)) => GuestState::OutsideHours {
            from: next.filter(|t| *t < g.until),
        },
        // Unreadable hours (never saved that way): closed.
        None => GuestState::OutsideHours { from: None },
    }
}

/// (inside a window now, the next window's start after now).
fn windows(h: &GuestHours, at: DateTime<Utc>) -> Option<(bool, Option<DateTime<Utc>>)> {
    let tz = crate::zones::get(&h.time_zone).ok()?;
    let (start, end) = (parse_hm(&h.start)?, parse_hm(&h.end)?);
    let now = timestamp(at)?;
    let today = tz.to_datetime(now).date();
    let mut inside = false;
    let mut next: Option<jiff::Timestamp> = None;
    let mut day = today.yesterday().ok()?;
    // Yesterday (a window past midnight) through a week ahead.
    for _ in 0..9 {
        if h.days.contains(&weekday(day)) {
            let end_day = if end > start { Some(day) } else { day.tomorrow().ok() };
            if let (Some(from), Some(to)) = (instant(&tz, day, start), end_day.and_then(|d| instant(&tz, d, end))) {
                if from <= now && now < to {
                    inside = true;
                }
                if from > now && next.is_none_or(|n| from < n) {
                    next = Some(from);
                }
            }
        }
        day = day.tomorrow().ok()?;
    }
    let next = next.and_then(|t| DateTime::<Utc>::from_timestamp(t.as_second(), t.subsec_nanosecond() as u32));
    Some((inside, next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Weekday::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn walker(tz: &str) -> GuestAccess {
        GuestAccess {
            until: utc("2026-12-31T00:00:00Z"),
            hours: Some(GuestHours {
                days: vec![Mon, Tue, Wed, Thu, Fri],
                start: "09:00".into(),
                end: "17:00".into(),
                time_zone: tz.into(),
            }),
        }
    }

    #[test]
    fn no_hours_means_any_time_until_the_end_date() {
        let g = GuestAccess {
            until: utc("2026-10-10T00:00:00Z"),
            hours: None,
        };
        assert_eq!(guest_state(&g, utc("2026-10-09T03:00:00Z")), GuestState::Active);
        assert_eq!(guest_state(&g, utc("2026-10-10T00:00:00Z")), GuestState::Ended);
    }

    #[test]
    fn weekday_hours_in_the_guests_time_zone() {
        let g = walker("Europe/Lisbon"); // UTC+1 in October (WEST)
        // Friday 2026-10-09 10:00 Lisbon = 09:00 UTC.
        assert_eq!(guest_state(&g, utc("2026-10-09T09:00:00Z")), GuestState::Active);
        // 08:59 Lisbon: not yet; opens at 09:00 Lisbon.
        assert_eq!(
            guest_state(&g, utc("2026-10-09T07:59:00Z")),
            GuestState::OutsideHours {
                from: Some(utc("2026-10-09T08:00:00Z"))
            }
        );
        // Friday after 17:00: next is Monday 09:00.
        assert_eq!(
            guest_state(&g, utc("2026-10-09T16:00:00Z")),
            GuestState::OutsideHours {
                from: Some(utc("2026-10-12T08:00:00Z"))
            }
        );
    }

    #[test]
    fn hours_past_midnight_belong_to_the_day_they_start() {
        let g = GuestAccess {
            until: utc("2026-12-31T00:00:00Z"),
            hours: Some(GuestHours {
                days: vec![Sat],
                start: "22:00".into(),
                end: "06:00".into(),
                time_zone: "UTC".into(),
            }),
        };
        // Sunday 03:00 is inside Saturday's night.
        assert_eq!(guest_state(&g, utc("2026-10-11T03:00:00Z")), GuestState::Active);
        // Sunday 07:00: next Saturday 22:00.
        assert_eq!(
            guest_state(&g, utc("2026-10-11T07:00:00Z")),
            GuestState::OutsideHours {
                from: Some(utc("2026-10-17T22:00:00Z"))
            }
        );
    }

    #[test]
    fn dst_change_keeps_local_hours() {
        // New York leaves DST on Sunday 2026-11-01: 09:00 local is 13:00 UTC
        // before and 14:00 UTC after.
        let g = walker("America/New_York");
        assert_eq!(guest_state(&g, utc("2026-10-30T13:00:00Z")), GuestState::Active);
        assert!(matches!(
            guest_state(&g, utc("2026-11-02T13:30:00Z")),
            GuestState::OutsideHours { .. }
        ));
        assert_eq!(guest_state(&g, utc("2026-11-02T14:00:00Z")), GuestState::Active);
    }

    #[test]
    fn no_next_window_after_the_end_date() {
        let mut g = walker("UTC");
        g.until = utc("2026-10-09T18:00:00Z"); // Friday evening
        assert_eq!(
            guest_state(&g, utc("2026-10-09T17:30:00Z")),
            GuestState::OutsideHours { from: None }
        );
    }

    #[test]
    fn validation() {
        let now = utc("2026-10-09T12:00:00Z");
        assert!(validate_guest(&walker("Europe/Lisbon"), now).is_ok());
        let mut g = walker("Mars/Olympus");
        assert!(validate_guest(&g, now).is_err());
        g = walker("UTC");
        g.until = now;
        assert!(validate_guest(&g, now).is_err());
        g.until = now + Duration::days(MAX_GUEST_DAYS + 1);
        assert!(validate_guest(&g, now).is_err());
        g = walker("UTC");
        g.hours.as_mut().unwrap().days = vec![Mon, Mon];
        assert!(validate_guest(&g, now).is_err());
        g = walker("UTC");
        g.hours.as_mut().unwrap().end = "09:00".into();
        assert!(validate_guest(&g, now).is_err());
        g = walker("UTC");
        g.hours.as_mut().unwrap().start = "9:00".into();
        assert!(validate_guest(&g, now).is_err());
    }
}
