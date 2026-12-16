//! Floodlight (spotlight) settings: `GetWhiteLed` / `SetWhiteLed` over
//! HTTPS (brightness, mode, `LightingSchedule`, `wlAiDetectType`) and the
//! Baichuan floodlight task, cmds 289 / 290, for how long it stays on after
//! a detection (`duration`, which the HTTPS API doesn't carry).
//!
//! The modes, which abilities offer them (`supportFLSchedule`,
//! `supportFLKeepOn`) and the task's fields follow reolink_aio
//! (https://github.com/starkillerOG/reolink_aio, MIT License, Copyright (c)
//! 2021 starkillerOG). The E1 Pro has no floodlight, but answers both with
//! placeholders (fw 3.1.0.4417, 2026-10-17): their shapes are the tests'.

use camstead_core::api::Detection;
use camstead_core::detection::{Level, parse_hm};
use camstead_core::driver::DriverError;
use camstead_core::light::{LightMode, LightSettings, LightSettingsPatch, LightTrigger, LightWindow};
use serde_json::{Value, json};

use crate::baichuan::BaichuanClient;
use crate::baichuan::xml;
use crate::http::HttpApi;
use crate::settings::safe_error;

/// `wlAiDetectType`'s keys the hub names.
const TRIGGER_KEYS: [(&str, Detection); 3] = [
    ("people", Detection::Person),
    ("vehicle", Detection::Vehicle),
    ("dog_cat", Detection::Pet),
];

/// reolink_aio's on-time range when the task lists none (seconds).
const DURATION: (i64, i64) = (30, 900);

fn mode_of(raw: i64) -> LightMode {
    match raw {
        0 => LightMode::Off,
        1 => LightMode::Motion,
        2 => LightMode::Night,
        3 => LightMode::Schedule,
        _ => LightMode::Other,
    }
}

fn raw_mode(mode: LightMode) -> Option<i64> {
    Some(match mode {
        LightMode::Off => 0,
        LightMode::Motion => 1,
        LightMode::Night => 2,
        LightMode::Schedule => 3,
        LightMode::Other => return None,
    })
}

/// One read: the typed settings and what a write edits.
struct Read {
    settings: LightSettings,
    white_led: Value,
    task: Option<String>,
}

fn ver(ability: &Value, channel: u8, key: &str) -> u64 {
    let chn = &ability["Ability"]["abilityChn"][usize::from(channel)][key]["ver"];
    chn.as_u64().or_else(|| ability["Ability"][key]["ver"].as_u64()).unwrap_or(0)
}

/// The task's `duration` (a direct child of `FloodlightTask`) and the
/// durations its `configList` offers.
fn task_duration(task: &str) -> Option<Level> {
    let root = xml::parse(task).ok()?;
    let task = root.find("FloodlightTask")?;
    let value = task.child("duration")?.text.trim().parse::<i64>().ok()?;
    let mut listed = vec![];
    if let Some(list) = task.child("configList") {
        let mut found = vec![];
        list.find_all("duration", &mut found);
        listed = found.iter().filter_map(|d| d.text.trim().parse::<i64>().ok()).collect();
    }
    let (min, max) = match (listed.iter().min(), listed.iter().max()) {
        (Some(a), Some(b)) => (*a, *b),
        _ => DURATION,
    };
    Some(Level {
        value,
        min: min.min(value),
        max: max.max(value),
    })
}

fn parse(reply: &Value, ability: Option<&Value>, channel: u8, task: Option<&str>) -> Option<LightSettings> {
    let v = &reply["value"]["WhiteLed"];
    if !v.is_object() {
        return None;
    }
    let r = &reply["range"];
    let brightness = (|| {
        let b = &r["WhiteLed"]["bright"];
        let (min, max) = (b["min"].as_i64()?, b["max"].as_i64()?);
        Some(Level {
            value: v["bright"].as_i64()?,
            min,
            max,
        })
    })();
    let mode = v["mode"].as_i64().map_or(LightMode::Other, mode_of);
    let mut modes = vec![LightMode::Off, LightMode::Motion];
    let has = |key: &str| ability.is_some_and(|a| ver(a, channel, key) > 0);
    if has("supportFLKeepOn") {
        modes.push(LightMode::Night);
    }
    if has("supportFLSchedule") {
        modes.push(LightMode::Schedule);
    }
    // A mode it's in, it has.
    if mode != LightMode::Other && !modes.contains(&mode) {
        modes.push(mode);
    }
    modes.sort_by_key(|m| raw_mode(*m));
    let schedule = (|| {
        let s = &v["LightingSchedule"];
        let hm = |h: &str, m: &str| {
            let text = format!("{:02}:{:02}", s[h].as_u64()?, s[m].as_u64()?);
            parse_hm(&text).map(|_| text)
        };
        Some(LightWindow {
            start: hm("StartHour", "StartMin")?,
            end: hm("EndHour", "EndMin")?,
        })
    })();
    let ranged = &r["AiDetectType"];
    let triggers = TRIGGER_KEYS
        .iter()
        .filter(|(key, _)| !ranged.is_object() || ranged.get(*key).is_some())
        .filter_map(|(key, kind)| {
            let on = v["wlAiDetectType"][*key].as_i64().filter(|n| matches!(n, 0 | 1))?;
            Some(LightTrigger { kind: *kind, on: on == 1 })
        })
        .collect();
    Some(
        LightSettings {
            revision: String::new(),
            brightness,
            mode,
            modes,
            schedule,
            triggers,
            duration: task.and_then(task_duration),
        }
        .sealed(),
    )
}

async fn read(http: &HttpApi, bc: Option<&BaichuanClient>, channel: u8, username: &str) -> Result<Read, DriverError> {
    let cmds = [
        ("GetWhiteLed", 1, json!({ "channel": channel })),
        ("GetAbility", 0, json!({ "User": { "userName": username } })),
    ];
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let white_led = replies
        .next()
        .unwrap_or(Err(crate::Error::Unsupported("missing reply".into())))
        .map_err(safe_error)?;
    let ability = replies.next().and_then(Result::ok);
    let task = match bc {
        Some(bc) => bc.floodlight_task(channel).await.ok(),
        None => None,
    };
    let settings = parse(&white_led, ability.as_ref().map(|a| &a["value"]), channel, task.as_deref())
        .ok_or_else(|| DriverError::Unsupported("light settings".into()))?;
    Ok(Read { settings, white_led, task })
}

pub async fn get(http: &HttpApi, bc: Option<&BaichuanClient>, channel: u8, username: &str) -> Result<LightSettings, DriverError> {
    Ok(read(http, bc, channel, username).await?.settings)
}

/// `SetWhiteLed`'s `WhiteLed`: the camera's own with `patch`'s changes;
/// `None` when nothing there changes.
fn white_led_value(read: &Read, channel: u8, patch: &LightSettingsPatch) -> Option<Value> {
    let current = &read.settings;
    let mut v = read.white_led["value"]["WhiteLed"].clone();
    let mut changed = false;
    if let Some(b) = patch.brightness.filter(|b| current.brightness.is_some_and(|l| l.value != *b)) {
        v["bright"] = json!(b);
        changed = true;
    }
    if let Some(raw) = patch.mode.filter(|m| *m != current.mode).and_then(raw_mode) {
        v["mode"] = json!(raw);
        changed = true;
    }
    if let Some(w) = patch.schedule.as_ref().filter(|w| current.schedule.as_ref() != Some(*w)) {
        let ((sh, sm), (eh, em)) = (parse_hm(&w.start)?, parse_hm(&w.end)?);
        v["LightingSchedule"] = json!({ "StartHour": sh, "StartMin": sm, "EndHour": eh, "EndMin": em });
        changed = true;
    }
    for t in patch.triggers.iter().flatten() {
        if current.trigger(t.kind) == Some(t.on) {
            continue;
        }
        let key = TRIGGER_KEYS.iter().find(|(_, k)| *k == t.kind)?.0;
        v["wlAiDetectType"][key] = json!(u8::from(t.on));
        changed = true;
    }
    v["channel"] = json!(channel);
    changed.then_some(v)
}

/// Writes `patch`; callers serialize writes per device.
pub async fn set(
    http: &HttpApi,
    bc: Option<&BaichuanClient>,
    channel: u8,
    username: &str,
    patch: &LightSettingsPatch,
) -> Result<LightSettings, DriverError> {
    let current = read(http, bc, channel, username).await?;
    current.settings.check(patch)?;
    if let Some(v) = white_led_value(&current, channel, patch) {
        http.cmd("SetWhiteLed", 0, json!({ "WhiteLed": v })).await.map_err(safe_error)?;
    }
    if let Some(d) = patch.duration.filter(|d| current.settings.duration.is_some_and(|l| l.value != *d)) {
        let (bc, task) = bc
            .zip(current.task.as_deref())
            .ok_or_else(|| DriverError::Unsupported("light duration".into()))?;
        let body = xml::with_child_text(task, "FloodlightTask", "duration", &d.to_string())
            .ok_or_else(|| DriverError::Unsupported("light duration".into()))?;
        bc.set_floodlight_task(channel, &body).await.map_err(safe_error)?;
    }
    // reolink_aio waits 3 s before reading a floodlight back.
    let mut after = read(http, bc, channel, username).await?.settings;
    for _ in 0..4 {
        if after.shows(patch) {
            return Ok(after);
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        after = read(http, bc, channel, username).await?.settings;
    }
    if !after.shows(patch) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The E1 Pro's placeholder GetWhiteLed (fw 3.1.0.4417; no floodlight),
    /// as reolink_aio reads it.
    fn white_led() -> Value {
        json!({
            "cmd": "GetWhiteLed", "code": 0,
            "range": {"AiDetectType": {"dog_cat": "boolean", "people": "boolean"}, "WhiteLed": {"bright": {"max": 100, "min": 0}}},
            "value": {"WhiteLed": {"LightingSchedule": {"EndHour": 6, "EndMin": 0, "StartHour": 18, "StartMin": 0},
                                   "bright": 85, "channel": 0, "mode": 1, "state": 0, "wlAiDetectType": {"dog_cat": 1, "people": 1}}}
        })
    }

    /// Its cmd 289 reply.
    const TASK: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<body>\n<FloodlightTask version=\"1.1\">\n<channel>0</channel>\n<alarmMode>1</alarmMode>\n<enable>1</enable>\n<preview_auto>0</preview_auto>\n<duration>180</duration>\n<brightness_cur>85</brightness_cur>\n<brightness_max>100</brightness_max>\n<brightness_min>1</brightness_min>\n<schedule>\n<startHour>18</startHour>\n<startMin>0</startMin>\n<endHour>6</endHour>\n<endMin>0</endMin>\n</schedule>\n<lightAlarmSchedule>\n<startHour>18</startHour>\n<startMin>0</startMin>\n<endHour>7</endHour>\n<endMin>0</endMin>\n</lightAlarmSchedule>\n<detectType>people,dog_cat</detectType>\n</FloodlightTask>\n</body>\n";

    fn ability(schedule: u64, keep_on: u64) -> Value {
        json!({"Ability": {"abilityChn": [{"supportFLSchedule": {"permit": 6, "ver": schedule}, "supportFLKeepOn": {"permit": 6, "ver": keep_on}}]}})
    }

    #[test]
    fn reads_white_led_and_the_task() {
        let s = parse(&white_led(), Some(&ability(0, 0)), 0, Some(TASK)).unwrap();
        assert_eq!(
            s.brightness,
            Some(Level {
                value: 85,
                min: 0,
                max: 100
            })
        );
        assert_eq!(s.mode, LightMode::Motion);
        assert_eq!(s.modes, vec![LightMode::Off, LightMode::Motion]);
        assert_eq!(
            s.schedule,
            Some(LightWindow {
                start: "18:00".into(),
                end: "06:00".into()
            })
        );
        assert_eq!(
            s.triggers,
            vec![
                LightTrigger {
                    kind: Detection::Person,
                    on: true
                },
                LightTrigger {
                    kind: Detection::Pet,
                    on: true
                }
            ]
        );
        assert_eq!(
            s.duration,
            Some(Level {
                value: 180,
                min: 30,
                max: 900
            })
        );
        let all = parse(&white_led(), Some(&ability(1, 1)), 0, None).unwrap();
        assert_eq!(
            all.modes,
            vec![LightMode::Off, LightMode::Motion, LightMode::Night, LightMode::Schedule]
        );
        assert_eq!(all.duration, None);
        // A mode set elsewhere that the hub doesn't name.
        let mut adaptive = white_led();
        adaptive["value"]["WhiteLed"]["mode"] = json!(5);
        assert_eq!(parse(&adaptive, None, 0, None).unwrap().mode, LightMode::Other);
        assert!(parse(&json!({"value": {}}), None, 0, None).is_none());
    }

    #[test]
    fn a_listed_duration_range_wins() {
        let task = TASK.replace(
            "<duration>180</duration>",
            "<duration>60</duration>\n<configList><item><duration>10</duration></item><item><duration>300</duration></item></configList>",
        );
        assert_eq!(
            task_duration(&task),
            Some(Level {
                value: 60,
                min: 10,
                max: 300
            })
        );
    }

    #[test]
    fn writes_edit_the_cameras_object() {
        let mut reply = white_led();
        reply["value"]["WhiteLed"]["unknown"] = json!({ "kept": true });
        let r = Read {
            settings: parse(&reply, Some(&ability(1, 0)), 0, Some(TASK)).unwrap(),
            white_led: reply,
            task: Some(TASK.into()),
        };
        let patch = LightSettingsPatch {
            revision: r.settings.revision.clone(),
            brightness: Some(60),
            mode: Some(LightMode::Schedule),
            schedule: Some(LightWindow {
                start: "21:30".into(),
                end: "05:15".into(),
            }),
            triggers: Some(vec![LightTrigger {
                kind: Detection::Pet,
                on: false,
            }]),
            duration: Some(300),
        };
        let v = white_led_value(&r, 0, &patch).unwrap();
        assert_eq!(v["bright"], 60);
        assert_eq!(v["mode"], 3);
        assert_eq!(
            v["LightingSchedule"],
            json!({"StartHour": 21, "StartMin": 30, "EndHour": 5, "EndMin": 15})
        );
        assert_eq!(v["wlAiDetectType"], json!({"dog_cat": 0, "people": 1}));
        assert_eq!(v["unknown"], json!({ "kept": true }));
        assert_eq!(v["state"], 0);
        // The duration goes over Baichuan; alone, nothing for SetWhiteLed.
        let duration_only = LightSettingsPatch {
            brightness: None,
            mode: None,
            schedule: None,
            triggers: None,
            ..patch
        };
        assert_eq!(white_led_value(&r, 0, &duration_only), None);
        let body = xml::with_child_text(TASK, "FloodlightTask", "duration", "300").unwrap();
        assert!(body.contains("<duration>300</duration>") && body.contains("<brightness_cur>85</brightness_cur>"));
    }
}
