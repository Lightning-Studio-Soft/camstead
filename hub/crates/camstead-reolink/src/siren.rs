//! Siren settings over the HTTPS API, never a sound: `GetAudioAlarmV20` /
//! `SetAudioAlarmV20` (the alarm switch and a 168-hour table per detection;
//! `GetAudioAlarm` / `SetAudioAlarm`, the switch only, on firmware without
//! them) and `GetAudioCfg` / `SetAudioCfg` (the speaker's volume, which the
//! siren plays at). `AudioAlarmPlay` is never sent here (it wedges the
//! E1 Pro, see [`crate::http`]); the siren itself is Baichuan's.
//!
//! The commands and the table keys follow reolink_aio
//! (https://github.com/starkillerOG/reolink_aio, MIT License, Copyright (c)
//! 2021 starkillerOG); the shapes were read from the E1 Pro (fw
//! 3.1.0.4417, 2026-10-17; docs/qa/2026-10-17-ptz-siren-light).

use camstead_core::api::Detection;
use camstead_core::detection::Level;
use camstead_core::driver::DriverError;
use camstead_core::siren::{PLAYS, SirenPatch, SirenSchedule, SirenSettings, valid_week};
use serde_json::{Value, json};

use crate::http::HttpApi;
use crate::settings::safe_error;

/// The alarm table's keys the hub names, in the order it lists them.
/// Others (faces, packages…) stay as the camera has them.
const TABLE_KEYS: [(&str, Detection); 4] = [
    ("MD", Detection::Motion),
    ("AI_PEOPLE", Detection::Person),
    ("AI_VEHICLE", Detection::Vehicle),
    ("AI_DOG_CAT", Detection::Pet),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlarmCmd {
    V20,
    V1,
}

/// One read: the typed settings and the raw replies a write edits.
struct Read {
    settings: SirenSettings,
    alarm: Option<(AlarmCmd, Value)>,
    audio: Option<Value>,
}

fn switch(value: &Value, range: &Value) -> Option<bool> {
    let ranged = range == "boolean" || (range["min"].as_i64() == Some(0) && range["max"].as_i64() == Some(1));
    let on = value.as_i64().filter(|v| matches!(v, 0 | 1))?;
    ranged.then_some(on == 1)
}

fn parse(alarm: Option<(AlarmCmd, &Value)>, audio: Option<&Value>) -> SirenSettings {
    let mut enabled = None;
    let mut schedule = vec![];
    match alarm {
        Some((AlarmCmd::V20, reply)) => {
            let (v, r) = (&reply["value"]["Audio"], &reply["range"]["Audio"]);
            enabled = switch(&v["enable"], &r["enable"]);
            for (key, kind) in TABLE_KEYS {
                let hours = v["schedule"]["table"][key].as_str();
                let ranged = r["schedule"]["table"][key]["table"]["maxLen"].as_u64() == Some(168);
                if let Some(hours) = hours.filter(|h| ranged && valid_week(h)) {
                    schedule.push(SirenSchedule {
                        kind,
                        hours: hours.to_string(),
                    });
                }
            }
        }
        Some((AlarmCmd::V1, reply)) => {
            let (v, r) = (&reply["value"]["Audio"]["schedule"], &reply["range"]["Audio"]["schedule"]);
            enabled = switch(&v["enable"], &r["enable"]);
        }
        None => {}
    }
    let volume = audio.and_then(|reply| {
        let (v, r) = (&reply["value"]["AudioCfg"]["volume"], &reply["range"]["AudioCfg"]["volume"]);
        let (min, max) = (r["min"].as_i64()?, r["max"].as_i64()?);
        Some(Level {
            value: v.as_i64()?,
            min,
            max,
        })
    });
    SirenSettings {
        revision: String::new(),
        enabled,
        volume,
        schedule,
        plays: PLAYS,
    }
    .sealed()
}

/// A reply's error that only means "this camera doesn't have it".
fn absent(error: crate::Error) -> Result<(), DriverError> {
    match safe_error(error) {
        DriverError::Unsupported(_) => Ok(()),
        other => Err(other),
    }
}

async fn read(http: &HttpApi, channel: u8) -> Result<Read, DriverError> {
    let ch = json!({ "channel": channel });
    let cmds = [("GetAudioAlarmV20", 1, ch.clone()), ("GetAudioCfg", 1, ch.clone())];
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let mut next = || replies.next().unwrap_or(Err(crate::Error::Unsupported("missing reply".into())));
    let alarm = match next() {
        Ok(reply) => Some((AlarmCmd::V20, reply)),
        Err(e) => {
            absent(e)?;
            match http.cmd_full("GetAudioAlarm", 1, ch).await {
                Ok(reply) => Some((AlarmCmd::V1, reply)),
                Err(e) => {
                    absent(e)?;
                    None
                }
            }
        }
    };
    let audio = match next() {
        Ok(reply) => Some(reply),
        Err(e) => {
            absent(e)?;
            None
        }
    };
    let settings = parse(alarm.as_ref().map(|(c, r)| (*c, r)), audio.as_ref());
    if settings.enabled.is_none() && settings.volume.is_none() && settings.schedule.is_empty() {
        return Err(DriverError::Unsupported("siren settings".into()));
    }
    Ok(Read { settings, alarm, audio })
}

pub async fn get(http: &HttpApi, channel: u8) -> Result<SirenSettings, DriverError> {
    Ok(read(http, channel).await?.settings)
}

/// The commands that make the camera's part of `patch` so, each with the
/// camera's whole object edited; none for a patch that changes nothing.
fn edits(read: &Read, channel: u8, patch: &SirenPatch) -> Result<Vec<(&'static str, Value)>, DriverError> {
    let current = &read.settings;
    let unsupported = || DriverError::Unsupported("siren settings".into());
    let mut writes = vec![];
    let switch_changes = patch.enabled.filter(|on| current.enabled != Some(*on));
    let schedule_changes: Vec<&SirenSchedule> = patch
        .schedule
        .iter()
        .flatten()
        .filter(|s| current.schedule_of(s.kind).is_some_and(|c| c.hours != s.hours))
        .collect();
    if switch_changes.is_some() || !schedule_changes.is_empty() {
        let (cmd, reply) = read.alarm.as_ref().ok_or_else(unsupported)?;
        match cmd {
            AlarmCmd::V20 => {
                let mut v = reply["value"]["Audio"].clone();
                if let Some(on) = switch_changes {
                    v["enable"] = json!(u8::from(on));
                }
                for s in schedule_changes {
                    let key = TABLE_KEYS
                        .iter()
                        .find(|(_, k)| *k == s.kind)
                        .map(|(key, _)| *key)
                        .ok_or_else(unsupported)?;
                    v["schedule"]["table"][key] = json!(s.hours);
                }
                v["schedule"]["channel"] = json!(channel);
                writes.push(("SetAudioAlarmV20", json!({ "Audio": v })));
            }
            AlarmCmd::V1 => {
                let mut v = reply["value"]["Audio"].clone();
                if let Some(on) = switch_changes {
                    v["schedule"]["enable"] = json!(u8::from(on));
                }
                v["schedule"]["channel"] = json!(channel);
                writes.push(("SetAudioAlarm", json!({ "Audio": v })));
            }
        }
    }
    if let Some(volume) = patch.volume.filter(|v| current.volume.is_some_and(|l| l.value != *v)) {
        let reply = read.audio.as_ref().ok_or_else(unsupported)?;
        let mut v = reply["value"]["AudioCfg"].clone();
        v["volume"] = json!(volume);
        // GetAudioCfg leaves out the channel SetAudioCfg needs.
        v["channel"] = json!(channel);
        writes.push(("SetAudioCfg", json!({ "AudioCfg": v })));
    }
    Ok(writes)
}

/// Writes the camera's part of `patch` (`plays` is the hub's, and its
/// revision is the camera's); callers serialize writes per device.
pub async fn set(http: &HttpApi, channel: u8, patch: &SirenPatch) -> Result<SirenSettings, DriverError> {
    let current = read(http, channel).await?;
    let camera_part = SirenPatch {
        plays: None,
        ..patch.clone()
    };
    current.settings.check(&camera_part)?;
    for (cmd, param) in edits(&current, channel, &camera_part)? {
        http.cmd(cmd, 0, param).await.map_err(safe_error)?;
    }
    // A camera may answer before it shows the change: a few reads.
    let mut after = read(http, channel).await?.settings;
    for _ in 0..3 {
        if after.shows(&camera_part) {
            return Ok(after);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        after = read(http, channel).await?.settings;
    }
    if !after.shows(&camera_part) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn week(c: char) -> String {
        c.to_string().repeat(168)
    }

    /// The E1 Pro's GetAudioAlarmV20 and GetAudioCfg (fw 3.1.0.4417).
    fn alarm_reply() -> Value {
        let table = json!({"table": {"maxLen": 168, "minLen": 168}});
        json!({
            "cmd": "GetAudioAlarmV20", "code": 0,
            "range": {"Audio": {"enable": "boolean", "schedule": {"channel": 0, "table": {"AI_DOG_CAT": table, "AI_PEOPLE": table, "MD": table}}}},
            "value": {"Audio": {"enable": 0, "schedule": {"channel": 0, "table": {"AI_DOG_CAT": week('1'), "AI_PEOPLE": week('1'), "MD": week('1')}}}}
        })
    }

    fn audio_reply() -> Value {
        json!({"cmd": "GetAudioCfg", "code": 0, "range": {"AudioCfg": {"volume": {"max": 100, "min": 0}}}, "value": {"AudioCfg": {"volume": 90}}})
    }

    fn read_of(alarm: Value, audio: Value) -> Read {
        Read {
            settings: parse(Some((AlarmCmd::V20, &alarm)), Some(&audio)),
            alarm: Some((AlarmCmd::V20, alarm)),
            audio: Some(audio),
        }
    }

    #[test]
    fn reads_the_e1_pros_settings() {
        let s = parse(Some((AlarmCmd::V20, &alarm_reply())), Some(&audio_reply()));
        assert_eq!(s.enabled, Some(false));
        assert_eq!(
            s.volume,
            Some(Level {
                value: 90,
                min: 0,
                max: 100
            })
        );
        let kinds: Vec<_> = s.schedule.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, vec![Detection::Motion, Detection::Person, Detection::Pet]);
        assert!(s.schedule.iter().all(|s| s.hours == week('1')));
        assert_eq!(s.plays, PLAYS);
    }

    #[test]
    fn writes_edit_the_cameras_objects() {
        let mut alarm = alarm_reply();
        alarm["value"]["Audio"]["schedule"]["table"]["AI_FACE"] = json!(week('0'));
        let r = read_of(alarm, audio_reply());
        let nights = format!("{}{}", week('0').get(..162).unwrap(), "111111");
        let patch = SirenPatch {
            revision: r.settings.revision.clone(),
            enabled: Some(true),
            volume: Some(40),
            schedule: Some(vec![
                SirenSchedule {
                    kind: Detection::Person,
                    hours: nights.clone(),
                },
                // Unchanged: not written.
                SirenSchedule {
                    kind: Detection::Motion,
                    hours: week('1'),
                },
            ]),
            plays: None,
        };
        let writes = edits(&r, 0, &patch).unwrap();
        assert_eq!(writes.len(), 2);
        let (cmd, v) = &writes[0];
        assert_eq!(*cmd, "SetAudioAlarmV20");
        assert_eq!(v["Audio"]["enable"], 1);
        assert_eq!(v["Audio"]["schedule"]["table"]["AI_PEOPLE"], json!(nights));
        assert_eq!(v["Audio"]["schedule"]["table"]["MD"], json!(week('1')));
        // A key the hub doesn't name is sent back as it was.
        assert_eq!(v["Audio"]["schedule"]["table"]["AI_FACE"], json!(week('0')));
        let (cmd, v) = &writes[1];
        assert_eq!(*cmd, "SetAudioCfg");
        assert_eq!(v, &json!({"AudioCfg": {"volume": 40, "channel": 0}}));
        // Nothing that changes, nothing sent.
        let same = SirenPatch {
            enabled: Some(false),
            volume: Some(90),
            schedule: None,
            ..patch
        };
        assert!(edits(&r, 0, &same).unwrap().is_empty());
    }

    #[test]
    fn older_firmware_has_the_switch_only() {
        let v1 = json!({"value": {"Audio": {"schedule": {"enable": 1, "table": week('1')}}}, "range": {"Audio": {"schedule": {"enable": "boolean"}}}});
        let s = parse(Some((AlarmCmd::V1, &v1)), None);
        assert_eq!(s.enabled, Some(true));
        assert!(s.schedule.is_empty() && s.volume.is_none());
        let r = Read {
            settings: s.clone(),
            alarm: Some((AlarmCmd::V1, v1)),
            audio: None,
        };
        let patch = SirenPatch {
            revision: s.revision,
            enabled: Some(false),
            volume: None,
            schedule: None,
            plays: None,
        };
        let writes = edits(&r, 1, &patch).unwrap();
        assert_eq!(writes[0].0, "SetAudioAlarm");
        assert_eq!(writes[0].1["Audio"]["schedule"]["enable"], 0);
        assert_eq!(writes[0].1["Audio"]["schedule"]["channel"], 1);
        assert_eq!(writes[0].1["Audio"]["schedule"]["table"], json!(week('1')));
    }
}
