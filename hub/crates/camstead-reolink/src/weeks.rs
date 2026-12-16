//! The week schedules of Reolink's alarm actions (email, FTP, push…):
//! `schedule.table` holds one 168-hour string per alarm type, Sunday 00:00
//! first, in the camera's clock (`GetEmailV20`, `GetFtpV20`; the E1 Pro,
//! fw 3.1.0.4417, has `MD`, `AI_PEOPLE`, `AI_DOG_CAT` and `TIMING`). Types
//! the hub doesn't name (`AI_FACE`, `VL`…) are left as they are.

use camstead_core::delivery::{AlarmWeek, Trigger, valid_week};
use serde_json::{Map, Value, json};

/// Reolink's alarm types and the hub's triggers.
pub(crate) const TRIGGERS: [(&str, Trigger); 5] = [
    ("MD", Trigger::Motion),
    ("AI_PEOPLE", Trigger::Person),
    ("AI_VEHICLE", Trigger::Vehicle),
    ("AI_DOG_CAT", Trigger::Pet),
    ("TIMING", Trigger::Timer),
];

fn key(trigger: Trigger) -> &'static str {
    TRIGGERS.iter().find(|(_, t)| *t == trigger).map_or("", |(k, _)| k)
}

/// The weeks in `table` the hub names, in [`TRIGGERS`] order; `timer`
/// says whether around the clock is one of them (FTP's, not email's).
pub(crate) fn read(table: &Value, timer: bool) -> Vec<AlarmWeek> {
    TRIGGERS
        .iter()
        .filter(|(_, t)| timer || *t != Trigger::Timer)
        .filter_map(|(k, trigger)| {
            let hours = table[*k].as_str()?;
            valid_week(hours).then(|| AlarmWeek {
                trigger: *trigger,
                hours: hours.to_string(),
            })
        })
        .collect()
}

/// `schedule` (`{channel, table}`) with `weeks` in place; every other alarm
/// type, and everything else, as it was.
pub(crate) fn edited(schedule: &Value, channel: u8, weeks: &[AlarmWeek]) -> Value {
    let mut out = schedule.as_object().cloned().unwrap_or_else(Map::new);
    let mut table = schedule["table"].as_object().cloned().unwrap_or_else(Map::new);
    for w in weeks {
        table.insert(key(w.trigger).into(), json!(w.hours));
    }
    out.insert("channel".into(), json!(channel));
    out.insert("table".into(), Value::Object(table));
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_edits_the_e1_pros_table() {
        let (on, off) = ("1".repeat(168), "0".repeat(168));
        let schedule = json!({"channel": 0, "table": {"AI_DOG_CAT": off, "AI_PEOPLE": off, "MD": on, "TIMING": off, "AI_FACE": on}});
        let weeks = read(&schedule["table"], false);
        assert_eq!(
            weeks.iter().map(|w| w.trigger).collect::<Vec<_>>(),
            vec![Trigger::Motion, Trigger::Person, Trigger::Pet],
            "no vehicles on the E1 Pro, and no timer for email"
        );
        assert_eq!(read(&schedule["table"], true).len(), 4);
        let edited = edited(
            &schedule,
            0,
            &[AlarmWeek::always(Trigger::Person), AlarmWeek::never(Trigger::Motion)],
        );
        assert_eq!(edited["table"]["AI_PEOPLE"], on);
        assert_eq!(edited["table"]["MD"], off);
        assert_eq!(edited["table"]["AI_FACE"], on, "a type the hub doesn't name stays");
        assert_eq!(edited["table"]["TIMING"], off);
        assert_eq!(edited["channel"], 0);
    }

    #[test]
    fn a_broken_week_isnt_offered() {
        let table = json!({"MD": "1", "AI_PEOPLE": "1".repeat(168)});
        assert_eq!(read(&table, true).len(), 1);
    }
}
