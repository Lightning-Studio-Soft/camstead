//! When the camera records to its card, hour by hour (2026-10-17):
//! `GetRecV20` / `SetRecV20`'s `schedule.table`, one 168-hour string per
//! trigger, Sunday 00:00 first, in the camera's clock (`MD`, `AI_PEOPLE`,
//! `AI_DOG_CAT`, `TIMING` on the E1 Pro, fw 3.1.0.4417; ADR 0033 had only
//! `TIMING` all on or off). A Reolink camera records both its streams to
//! the card each time; there's no setting to choose one.
//!
//! Like the other settings: a fresh read before a write, the revision
//! checked, the camera's whole `Rec` object written with only the changed
//! weeks, and read back.

use camstead_core::api::StreamId;
use camstead_core::driver::DriverError;
use camstead_core::recordings::{SdSchedule, SdSchedulePatch};
use serde_json::{Value, json};

use crate::http::HttpApi;
use crate::settings::safe_error;

fn parse(reply: &Value) -> SdSchedule {
    SdSchedule {
        revision: String::new(),
        schedule: crate::weeks::read(&reply["value"]["Rec"]["schedule"]["table"], true),
        streams: vec![StreamId::Main, StreamId::Sub],
    }
    .sealed()
}

async fn read(http: &HttpApi, channel: u8) -> Result<(SdSchedule, Value), DriverError> {
    let reply = http
        .cmd_full("GetRecV20", 1, json!({ "channel": channel }))
        .await
        .map_err(safe_error)?;
    let schedule = parse(&reply);
    if schedule.schedule.is_empty() {
        return Err(DriverError::Unsupported("card schedule".into()));
    }
    Ok((schedule, reply))
}

pub async fn get(http: &HttpApi, channel: u8) -> Result<SdSchedule, DriverError> {
    Ok(read(http, channel).await?.0)
}

/// `SetRecV20`'s parameter: the camera's `Rec` as read, with `patch`'s
/// weeks in its table; `None` when nothing changes.
fn edited(reply: &Value, current: &SdSchedule, channel: u8, patch: &SdSchedulePatch) -> Option<Value> {
    let changes: Vec<_> = patch
        .schedule
        .iter()
        .filter(|w| current.week(w.trigger).is_some_and(|c| c.hours != w.hours))
        .cloned()
        .collect();
    if changes.is_empty() {
        return None;
    }
    let mut rec = reply["value"]["Rec"].clone();
    rec["schedule"] = crate::weeks::edited(&rec["schedule"], channel, &changes);
    Some(json!({ "Rec": rec }))
}

/// Writes `patch`'s weeks (callers serialize writes per device).
pub async fn set(http: &HttpApi, channel: u8, patch: &SdSchedulePatch) -> Result<SdSchedule, DriverError> {
    let (current, reply) = read(http, channel).await?;
    current.check(patch)?;
    let Some(param) = edited(&reply, &current, channel, patch) else {
        return Ok(current);
    };
    http.cmd("SetRecV20", 0, param).await.map_err(safe_error)?;
    let shows = |s: &SdSchedule| patch.schedule.iter().all(|w| s.week(w.trigger) == Some(w));
    // A camera may answer before it shows the change: a few reads.
    let mut after = read(http, channel).await?.0;
    for _ in 0..3 {
        if shows(&after) {
            return Ok(after);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        after = read(http, channel).await?.0;
    }
    if !shows(&after) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_core::delivery::{AlarmWeek, Trigger};

    fn week(c: char) -> String {
        c.to_string().repeat(168)
    }

    /// The E1 Pro's GetRecV20 (fw 3.1.0.4417): events on, around the clock off.
    fn reply() -> Value {
        let table = json!({"table": {"maxLen": 168, "minLen": 168}});
        json!({
            "cmd": "GetRecV20", "code": 0,
            "range": {"Rec": {"enable": "boolean", "overwrite": "boolean", "postRec": ["15 Seconds", "30 Seconds", "1 Minute"],
                              "preRec": "boolean", "saveDay": {"max": 30, "min": 1},
                              "schedule": {"channel": 0, "table": {"AI_DOG_CAT": table, "AI_PEOPLE": table, "MD": table, "TIMING": table}}}},
            "value": {"Rec": {"enable": 1, "overwrite": 1, "packTime": "", "postRec": "15 Seconds", "preRec": 1, "saveDay": 30,
                              "schedule": {"channel": 0, "table": {"AI_DOG_CAT": week('1'), "AI_PEOPLE": week('1'), "MD": week('1'), "TIMING": week('0'), "AI_FACE": week('1')}}}}
        })
    }

    #[test]
    fn reads_the_e1_pros_week() {
        let s = parse(&reply());
        let triggers: Vec<_> = s.schedule.iter().map(|w| w.trigger).collect();
        assert_eq!(triggers, vec![Trigger::Motion, Trigger::Person, Trigger::Pet, Trigger::Timer]);
        assert_eq!(s.week(Trigger::Timer).unwrap().count(), 0);
        assert_eq!(s.streams, vec![StreamId::Main, StreamId::Sub]);
        assert_eq!(s.revision.len(), 16);
    }

    #[test]
    fn a_write_changes_only_the_weeks_asked_and_keeps_the_rest() {
        let r = reply();
        let s = parse(&r);
        let mut nights = week('0');
        nights.replace_range(0..6, "111111");
        let patch = SdSchedulePatch {
            revision: s.revision.clone(),
            schedule: vec![
                AlarmWeek {
                    trigger: Trigger::Timer,
                    hours: nights.clone(),
                },
                // The same as it is: not a change.
                AlarmWeek::always(Trigger::Motion),
            ],
        };
        assert_eq!(s.check(&patch), Ok(()));
        let p = edited(&r, &s, 0, &patch).unwrap();
        let rec = &p["Rec"];
        assert_eq!(rec["schedule"]["table"]["TIMING"], nights);
        assert_eq!(rec["schedule"]["table"]["MD"], week('1'));
        assert_eq!(
            rec["schedule"]["table"]["AI_FACE"],
            week('1'),
            "a trigger the hub doesn't name stays"
        );
        assert_eq!(rec["overwrite"], 1);
        assert_eq!(rec["postRec"], "15 Seconds");
        assert_eq!(rec["saveDay"], 30);
        assert_eq!(rec["schedule"]["channel"], 0);
        // Nothing to change: no write.
        let same = SdSchedulePatch {
            revision: s.revision.clone(),
            schedule: vec![AlarmWeek::never(Trigger::Timer)],
        };
        assert!(edited(&r, &s, 0, &same).is_none());
        // A trigger the card doesn't have, a broken week, a stale revision.
        let vehicle = SdSchedulePatch {
            revision: s.revision.clone(),
            schedule: vec![AlarmWeek::always(Trigger::Vehicle)],
        };
        assert!(matches!(s.check(&vehicle), Err(DriverError::Unsupported(_))));
        let broken = SdSchedulePatch {
            revision: s.revision.clone(),
            schedule: vec![AlarmWeek {
                trigger: Trigger::Timer,
                hours: "1".into(),
            }],
        };
        assert!(matches!(s.check(&broken), Err(DriverError::InvalidSetting(_))));
        let stale = SdSchedulePatch {
            revision: "0".into(),
            schedule: vec![],
        };
        assert_eq!(s.check(&stale), Err(DriverError::SettingChanged));
    }

    #[test]
    fn a_camera_without_a_week_has_none() {
        let s = parse(&json!({"value": {"Rec": {"enable": 1}}}));
        assert!(s.schedule.is_empty());
    }
}
