//! Detection settings and privacy masks over the HTTPS API.
//!
//! - Motion: `GetMdAlarm` (`GetAlarm` with `type: md` on firmware without it).
//! - People, vehicles, pets: `GetAiAlarm` for each AI type the camera
//!   supports (`GetAiState`'s `support`), switched on and off in
//!   `GetAiCfg`'s `AiDetectType`.
//! - Masks: `GetMask`.
//!
//! Which commands to use, which AI types there are, and motion's
//! sensitivity counting down (`sensDef` 1 is the most sensitive, shown as
//! 51 − value) follow reolink_aio (https://github.com/starkillerOG/reolink_aio,
//! MIT License, Copyright (c) 2021 starkillerOG). The zones, target sizes,
//! time-of-day periods and mask coordinates were read from the E1 Pro
//! (fw 3.1.0.4417, 2026-10-17; docs/qa/2026-10-17-detection).
//!
//! Reads ask for the camera's ranges (`action: 1`); a setting it gives no
//! range for isn't offered. Writes read fresh, change only the allowlisted
//! fields of the camera's own object (unknown fields are kept), send only
//! the commands with a change, and read back.

use camstead_core::api::Detection;
use camstead_core::detection::{
    DetectionPatch, DetectionSettings, DetectionType, Level, MaskArea, PrivacyMasks, PrivacyMasksPatch, SensitivityPeriod, TargetSize,
    Zone, parse_hm,
};
use camstead_core::driver::DriverError;
use serde_json::{Value, json};

use crate::http::HttpApi;
use crate::settings::safe_error;

/// Reolink's AI types and what the hub calls them. `face` (and `cry`, a
/// sound) aren't detection kinds the hub knows yet.
const AI_TYPES: [(&str, Detection); 3] = [
    ("people", Detection::Person),
    ("vehicle", Detection::Vehicle),
    ("dog_cat", Detection::Pet),
];

/// Where motion's settings came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MotionCmd {
    MdAlarm,
    Alarm,
}

impl MotionCmd {
    fn root(self) -> &'static str {
        match self {
            MotionCmd::MdAlarm => "MdAlarm",
            MotionCmd::Alarm => "Alarm",
        }
    }

    fn set(self) -> &'static str {
        match self {
            MotionCmd::MdAlarm => "SetMdAlarm",
            MotionCmd::Alarm => "SetAlarm",
        }
    }
}

/// One read: the typed settings, and the raw replies (value and range) a
/// write edits.
struct Read {
    settings: DetectionSettings,
    motion: Option<(MotionCmd, Value)>,
    ai: Vec<(&'static str, Detection, Value)>,
    ai_cfg: Option<Value>,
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
    let mut cmds = vec![
        ("GetMdAlarm", 1, ch.clone()),
        ("GetAiState", 0, ch.clone()),
        ("GetAiCfg", 1, ch.clone()),
    ];
    for (key, _) in AI_TYPES {
        cmds.push(("GetAiAlarm", 1, json!({ "channel": channel, "ai_type": key })));
    }
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let mut next = || replies.next().unwrap_or(Err(crate::Error::Unsupported("missing reply".into())));
    let motion = match next() {
        Ok(reply) => Some((MotionCmd::MdAlarm, reply)),
        Err(e) => {
            absent(e)?;
            // Older firmware: the alarm settings with the motion type.
            match http
                .cmd_full("GetAlarm", 1, json!({ "Alarm": { "channel": channel, "type": "md" } }))
                .await
            {
                Ok(reply) => Some((MotionCmd::Alarm, reply)),
                Err(e) => {
                    absent(e)?;
                    None
                }
            }
        }
    };
    let ai_state = next().ok();
    let ai_cfg = next().ok();
    let mut ai = vec![];
    for (key, kind) in AI_TYPES {
        let reply = next();
        if !ai_supported(ai_state.as_ref(), key) {
            continue;
        }
        match reply {
            Ok(reply) => ai.push((key, kind, reply)),
            Err(e) => absent(e)?,
        }
    }
    let settings = parse(motion.as_ref().map(|(cmd, r)| (*cmd, r)), ai_cfg.as_ref(), &ai);
    if settings.types.is_empty() {
        return Err(DriverError::Unsupported("detection settings".into()));
    }
    Ok(Read {
        settings,
        motion,
        ai,
        ai_cfg,
    })
}

/// `GetAiState` says the camera detects `key`: `{"support": 1}`, or a
/// plain number on firmware before 3.0.0-494 (reolink_aio).
fn ai_supported(state: Option<&Value>, key: &str) -> bool {
    let v = state.map_or(&Value::Null, |s| &s["value"][key]);
    v["support"].as_i64() == Some(1) || v.is_i64()
}

fn parse(motion: Option<(MotionCmd, &Value)>, ai_cfg: Option<&Value>, ai: &[(&'static str, Detection, Value)]) -> DetectionSettings {
    let mut types = vec![];
    if let Some(t) = motion.and_then(|(cmd, reply)| motion_type(cmd, reply)) {
        types.push(t);
    }
    for (key, kind, reply) in ai {
        if let Some(t) = ai_type(key, *kind, reply, ai_cfg) {
            types.push(t);
        }
    }
    DetectionSettings { types }
}

/// `{"min","max"}` from a range.
fn bounds(range: &Value) -> Option<(i64, i64)> {
    let (min, max) = (range["min"].as_i64()?, range["max"].as_i64()?);
    (min <= max).then_some((min, max))
}

fn level(value: &Value, range: &Value) -> Option<Level> {
    let (min, max) = bounds(range)?;
    let value = value.as_i64()?;
    Some(Level { value, min, max })
}

/// Motion's sensitivity counts down on the camera (1 is the most
/// sensitive): mirrored inside its range, so higher is more sensitive.
fn mirrored(raw: i64, (min, max): (i64, i64)) -> i64 {
    min + max - raw
}

/// A boolean the camera ranges as `"boolean"` or `{min 0, max 1}`.
fn switch(value: &Value, range: &Value) -> Option<bool> {
    let ranged = range == "boolean" || bounds(range) == Some((0, 1));
    let on = value.as_i64().filter(|v| matches!(v, 0 | 1))?;
    ranged.then_some(on == 1)
}

/// A grid zone: `scope.{cols, rows, <key>}`, where the camera takes a
/// string that long (its range's `maxLen`).
fn zone(scope: &Value, range: &Value, key: &str) -> Option<Zone> {
    let dim = |name: &str| {
        scope[name]
            .as_u64()
            .filter(|n| *n > 0)
            .or_else(|| range[name].as_u64().or_else(|| range[name]["max"].as_u64()))
            .and_then(|n| u16::try_from(n).ok())
    };
    let zone = Zone {
        cols: dim("cols")?,
        rows: dim("rows")?,
        cells: scope[key].as_str()?.to_string(),
    };
    let fits = range[key]["maxLen"]
        .as_u64()
        .is_some_and(|max| max >= u64::from(zone.cols) * u64::from(zone.rows));
    (fits && zone.accepts(&zone.cells)).then_some(zone)
}

fn motion_type(cmd: MotionCmd, reply: &Value) -> Option<DetectionType> {
    let v = &reply["value"][cmd.root()];
    let r = &reply["range"][cmd.root()];
    if !v.is_object() {
        return None;
    }
    let new_sens = v["useNewSens"].as_i64() == Some(1) && v["newSens"]["sensDef"].is_i64();
    let (sensitivity, periods) = if new_sens {
        let range = bounds(&r["newSens"]["sensDef"]);
        let sensitivity = range.map(|range| Level {
            value: mirrored(v["newSens"]["sensDef"].as_i64().unwrap_or_default(), range),
            min: range.0,
            max: range.1,
        });
        let periods = range.map_or_else(Vec::new, |range| periods(&v["newSens"]["sens"], &r["newSens"]["sens"], range));
        (sensitivity, periods)
    } else {
        // Every period at once (reolink_aio's mean of them).
        let sens = v["sens"].as_array().map(Vec::as_slice).unwrap_or_default();
        let range = bounds(&r["sens"][0]["sensitivity"]);
        let raw: Vec<i64> = sens.iter().filter_map(|s| s["sensitivity"].as_i64()).collect();
        let sensitivity = range.filter(|_| !raw.is_empty() && raw.len() == sens.len()).map(|range| {
            let mean = (raw.iter().sum::<i64>() as f64 / raw.len() as f64).round() as i64;
            Level {
                value: mirrored(mean, range),
                min: range.0,
                max: range.1,
            }
        });
        (sensitivity, vec![])
    };
    Some(
        DetectionType {
            kind: Detection::Motion,
            revision: String::new(),
            enabled: (cmd == MotionCmd::Alarm).then(|| switch(&v["enable"], &r["enable"])).flatten(),
            sensitivity,
            delay: None,
            zone: zone(&v["scope"], &r["scope"], "table"),
            target_size: None,
            periods,
        }
        .sealed(),
    )
}

/// `newSens.sens`: times of day with their own sensitivity. All or none:
/// a period without ranges, or with a time that doesn't read, hides them.
fn periods(values: &Value, ranges: &Value, range: (i64, i64)) -> Vec<SensitivityPeriod> {
    let (Some(values), Some(ranges)) = (values.as_array(), ranges.as_array()) else {
        return vec![];
    };
    if values.len() != ranges.len() {
        return vec![];
    }
    let read = |v: &Value, r: &Value| -> Option<SensitivityPeriod> {
        let hm = |h: &str, m: &str| {
            let (h, m) = (v[h].as_u64()?, v[m].as_u64()?);
            let text = format!("{h:02}:{m:02}");
            parse_hm(&text).map(|_| text)
        };
        bounds(&r["sensitivity"])?;
        bounds(&r["beginHour"])?;
        Some(SensitivityPeriod {
            enabled: switch(&v["enable"], &r["enable"])?,
            start: hm("beginHour", "beginMin")?,
            end: hm("endHour", "endMin")?,
            sensitivity: mirrored(v["sensitivity"].as_i64()?, range),
        })
    };
    values
        .iter()
        .zip(ranges)
        .map(|(v, r)| read(v, r))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// Percent of the picture from the camera's fraction.
fn percent(raw: f64) -> u8 {
    (raw.clamp(0.0, 1.0) * 100.0).round() as u8
}

/// A largest size of 0 is the camera's "no limit" (its factory value).
fn percent_max(raw: f64) -> u8 {
    if raw <= 0.0 { 100 } else { percent(raw) }
}

const TARGET_KEYS: [&str; 4] = ["min_target_width", "min_target_height", "max_target_width", "max_target_height"];

fn target_size(v: &Value, r: &Value) -> Option<TargetSize> {
    let mut raw = [0.0; 4];
    for (slot, key) in raw.iter_mut().zip(TARGET_KEYS) {
        *slot = v[key].as_f64()?;
        r[key].as_f64()?;
    }
    Some(TargetSize {
        min_width: percent(raw[0]),
        min_height: percent(raw[1]),
        max_width: percent_max(raw[2]),
        max_height: percent_max(raw[3]),
    })
}

fn ai_type(key: &str, kind: Detection, reply: &Value, cfg: Option<&Value>) -> Option<DetectionType> {
    let v = &reply["value"]["AiAlarm"];
    let r = &reply["range"]["AiAlarm"];
    if !v.is_object() {
        return None;
    }
    let enabled = cfg.and_then(|c| switch(&c["value"]["AiDetectType"][key], &c["range"]["AiDetectType"][key]));
    Some(
        DetectionType {
            kind,
            revision: String::new(),
            enabled,
            sensitivity: level(&v["sensitivity"], &r["sensitivity"]),
            delay: level(&v["stay_time"], &r["stay_time"]),
            zone: zone(&v["scope"], &r["scope"], "area"),
            target_size: target_size(v, r),
            periods: vec![],
        }
        .sealed(),
    )
}

/// `channel`'s detection settings (0 for a camera on its own).
pub async fn get(http: &HttpApi, channel: u8) -> Result<DetectionSettings, DriverError> {
    Ok(read(http, channel).await?.settings)
}

/// Writes one kind's changes; callers serialize writes per device.
pub async fn set(http: &HttpApi, channel: u8, patch: &DetectionPatch) -> Result<DetectionSettings, DriverError> {
    let current = read(http, channel).await?;
    let writes = edits(&current, channel, patch)?;
    for (cmd, param) in writes {
        http.cmd(cmd, 0, param).await.map_err(safe_error)?;
    }
    let after = read(http, channel).await?.settings;
    if !after.get(patch.kind).is_some_and(|t| t.shows(patch)) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

/// The commands that make `patch` so, each with the camera's whole object
/// edited; none for a patch that changes nothing.
fn edits(read: &Read, channel: u8, patch: &DetectionPatch) -> Result<Vec<(&'static str, Value)>, DriverError> {
    let unsupported = || DriverError::Unsupported("detection settings".into());
    let current = read.settings.get(patch.kind).ok_or_else(unsupported)?;
    current.check(patch)?;
    let mut writes = vec![];
    if patch.kind == Detection::Motion {
        let (cmd, reply) = read.motion.as_ref().ok_or_else(unsupported)?;
        if let Some(value) = edit_motion(*cmd, reply, current, channel, patch) {
            writes.push((cmd.set(), json!({ cmd.root(): value })));
        }
        return Ok(writes);
    }
    let (key, _, reply) = read.ai.iter().find(|(_, kind, _)| *kind == patch.kind).ok_or_else(unsupported)?;
    if let Some(value) = edit_ai(reply, current, channel, patch) {
        writes.push(("SetAiAlarm", json!({ "AiAlarm": value })));
    }
    if let Some(on) = patch.enabled.filter(|on| current.enabled != Some(*on)) {
        let cfg = read.ai_cfg.as_ref().ok_or_else(unsupported)?;
        let mut value = cfg["value"].clone();
        value["AiDetectType"][*key] = json!(u8::from(on));
        value["channel"] = json!(channel);
        writes.push(("SetAiCfg", value));
    }
    Ok(writes)
}

fn edit_motion(cmd: MotionCmd, reply: &Value, current: &DetectionType, channel: u8, patch: &DetectionPatch) -> Option<Value> {
    let mut v = reply["value"][cmd.root()].clone();
    let mut changed = false;
    let new_sens = v["useNewSens"].as_i64() == Some(1);
    if let (Some(value), Some(level)) = (patch.sensitivity, current.sensitivity)
        && value != level.value
    {
        let raw = mirrored(value, (level.min, level.max));
        if new_sens {
            v["newSens"]["sensDef"] = json!(raw);
        } else if let Some(sens) = v["sens"].as_array_mut() {
            for s in sens {
                s["sensitivity"] = json!(raw);
            }
        }
        changed = true;
    }
    if let Some(cells) = patch
        .zone
        .as_ref()
        .filter(|c| current.zone.as_ref().is_some_and(|z| &&z.cells != c))
    {
        v["scope"]["table"] = json!(cells);
        changed = true;
    }
    if let (Some(on), Some(was)) = (patch.enabled, current.enabled)
        && on != was
    {
        v["enable"] = json!(u8::from(on));
        changed = true;
    }
    if let (Some(periods), Some(level)) = (&patch.periods, current.sensitivity) {
        for (i, (p, was)) in periods.iter().zip(&current.periods).enumerate() {
            if p == was {
                continue;
            }
            let slot = &mut v["newSens"]["sens"][i];
            let ((bh, bm), (eh, em)) = (parse_hm(&p.start)?, parse_hm(&p.end)?);
            slot["enable"] = json!(u8::from(p.enabled));
            slot["beginHour"] = json!(bh);
            slot["beginMin"] = json!(bm);
            slot["endHour"] = json!(eh);
            slot["endMin"] = json!(em);
            slot["sensitivity"] = json!(mirrored(p.sensitivity, (level.min, level.max)));
            changed = true;
        }
    }
    v["channel"] = json!(channel);
    changed.then_some(v)
}

fn edit_ai(reply: &Value, current: &DetectionType, channel: u8, patch: &DetectionPatch) -> Option<Value> {
    let mut v = reply["value"]["AiAlarm"].clone();
    let mut changed = false;
    if let Some(value) = patch.sensitivity.filter(|s| current.sensitivity.is_some_and(|l| l.value != *s)) {
        v["sensitivity"] = json!(value);
        changed = true;
    }
    if let Some(value) = patch.delay.filter(|s| current.delay.is_some_and(|l| l.value != *s)) {
        v["stay_time"] = json!(value);
        changed = true;
    }
    if let Some(cells) = patch
        .zone
        .as_ref()
        .filter(|c| current.zone.as_ref().is_some_and(|z| &&z.cells != c))
    {
        v["scope"]["area"] = json!(cells);
        changed = true;
    }
    if let (Some(size), Some(was)) = (patch.target_size, current.target_size) {
        let new = [size.min_width, size.min_height, size.max_width, size.max_height];
        let old = [was.min_width, was.min_height, was.max_width, was.max_height];
        for (i, key) in TARGET_KEYS.iter().enumerate() {
            if new[i] == old[i] {
                continue;
            }
            // 100 % as the largest: the camera's own "no limit".
            let fraction = if i >= 2 && new[i] == 100 { 0.0 } else { f64::from(new[i]) / 100.0 };
            v[*key] = json!(fraction);
            changed = true;
        }
    }
    v["channel"] = json!(channel);
    changed.then_some(v)
}

// ---------------------------------------------------------------- masks

/// The coordinate space for areas when the camera has none yet: any works,
/// the camera keeps the one it's given (E1 Pro, 2026-10-17).
const DEFAULT_SCREEN: (u64, u64) = (1000, 1000);

/// An area's block in its screen, as fractions; `None` for the camera's
/// empty placeholders.
fn area_of(a: &Value) -> Option<(MaskArea, (u64, u64))> {
    let (sw, sh) = (a["screen"]["width"].as_u64()?, a["screen"]["height"].as_u64()?);
    if sw == 0 || sh == 0 {
        return None;
    }
    let b = &a["block"];
    let f = |key: &str, of: u64| Some(b[key].as_u64()? as f64 / of as f64);
    let area = MaskArea {
        x: f("x", sw)?,
        y: f("y", sh)?,
        width: f("width", sw)?,
        height: f("height", sh)?,
    };
    area.valid().then_some((area, (sw, sh)))
}

fn parse_masks(reply: &Value) -> Option<PrivacyMasks> {
    let v = &reply["value"]["Mask"];
    let max_areas = reply["range"]["Mask"]["maxAreas"]
        .as_u64()
        .filter(|n| *n > 0)
        .map(|n| n.min(16) as u8)?;
    let areas = v["area"].as_array().map(Vec::as_slice).unwrap_or_default();
    Some(
        PrivacyMasks {
            revision: String::new(),
            enabled: v["enable"].as_i64() == Some(1),
            max_areas,
            areas: areas.iter().filter_map(area_of).map(|(a, _)| a).collect(),
        }
        .sealed(),
    )
}

async fn read_masks(http: &HttpApi, channel: u8) -> Result<(PrivacyMasks, Value), DriverError> {
    let reply = http
        .cmd_full("GetMask", 1, json!({ "channel": channel }))
        .await
        .map_err(safe_error)?;
    let masks = parse_masks(&reply).ok_or_else(|| DriverError::Unsupported("privacy masks".into()))?;
    Ok((masks, reply))
}

pub async fn masks(http: &HttpApi, channel: u8) -> Result<PrivacyMasks, DriverError> {
    Ok(read_masks(http, channel).await?.0)
}

/// Replaces the masks; callers serialize writes per device.
pub async fn set_masks(http: &HttpApi, channel: u8, patch: &PrivacyMasksPatch) -> Result<PrivacyMasks, DriverError> {
    let (current, reply) = read_masks(http, channel).await?;
    current.check(patch)?;
    let (value, slack) = mask_value(&reply, channel, patch);
    http.cmd("SetMask", 0, json!({ "Mask": value })).await.map_err(safe_error)?;
    let (after, _) = read_masks(http, channel).await?;
    if !after.shows(patch, slack) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

/// The camera's `Mask` with `patch`'s areas: one already there is written
/// as the camera had it; a new one goes in the first area's screen (or
/// [`DEFAULT_SCREEN`]). Also how far the camera's grid may move an area.
fn mask_value(reply: &Value, channel: u8, patch: &PrivacyMasksPatch) -> (Value, f64) {
    let mut v = reply["value"]["Mask"].clone();
    let existing: Vec<(MaskArea, (u64, u64), &Value)> = v["area"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|a| area_of(a).map(|(area, screen)| (area, screen, a)))
        .collect();
    let screen = existing.first().map_or(DEFAULT_SCREEN, |(_, s, _)| *s);
    let mut slack: f64 = 1e-9;
    let areas: Vec<Value> = patch
        .areas
        .iter()
        .map(|area| {
            if let Some((_, (sw, sh), raw)) = existing.iter().find(|(a, _, _)| a == area) {
                slack = slack.max(1.0 / *sw.min(sh) as f64);
                return (*raw).clone();
            }
            let (sw, sh) = screen;
            slack = slack.max(1.0 / sw.min(sh) as f64);
            let scale = |f: f64, of: u64| ((f * of as f64).round() as u64).min(of);
            let (x, y) = (scale(area.x, sw).min(sw - 1), scale(area.y, sh).min(sh - 1));
            let width = scale(area.width, sw).clamp(1, sw - x);
            let height = scale(area.height, sh).clamp(1, sh - y);
            json!({ "screen": { "width": sw, "height": sh }, "block": { "x": x, "y": y, "width": width, "height": height } })
        })
        .collect();
    v["enable"] = json!(u8::from(patch.enabled));
    v["area"] = Value::Array(areas);
    v["channel"] = json!(channel);
    (v, slack)
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLS: usize = 9;
    const ROWS: usize = 5;

    fn grid(c: char) -> String {
        c.to_string().repeat(COLS * ROWS)
    }

    /// The E1 Pro's GetMdAlarm (fw 3.1.0.4417), with a smaller grid.
    fn md_alarm() -> Value {
        let period = |id: u64, bh: u64, eh: u64, em: u64| json!({"beginHour":bh,"beginMin":0,"enable":0,"endHour":eh,"endMin":em,"id":id,"priority":0,"sensitivity":10});
        let period_range = |id: u64| {
            json!({"beginHour":{"max":23,"min":0},"beginMin":{"max":59,"min":0},"enable":{"max":1,"min":0},"endHour":{"max":23,"min":0},
                   "endMin":{"max":59,"min":0},"id":id,"priority":{"max":0,"min":0},"sensitivity":{"max":50,"min":1}})
        };
        json!({
            "cmd": "GetMdAlarm", "code": 0,
            "value": {"MdAlarm": {
                "channel": 0,
                "newSens": {"sens": [period(0, 0, 6, 0), period(1, 6, 12, 0), period(2, 12, 18, 0), period(3, 18, 23, 59)], "sensDef": 10},
                "scope": {"cols": COLS, "rows": ROWS, "table": grid('1')},
                "sens": [{"beginHour":0,"beginMin":0,"endHour":6,"endMin":0,"id":0,"sensitivity":10}],
                "useNewSens": 1
            }},
            "range": {"MdAlarm": {
                "channel": 0,
                "newSens": {"sens": [period_range(0), period_range(1), period_range(2), period_range(3)], "sensDef": {"max":50,"min":1}},
                "scope": {"cols": {"max":COLS,"min":COLS}, "rows": {"max":ROWS,"min":ROWS}, "table": {"maxLen": 12999}},
                "useNewSens": {"max":1,"min":0}
            }}
        })
    }

    /// The E1 Pro's GetAiAlarm for `ai_type`.
    fn ai_alarm(ai_type: &str) -> Value {
        json!({
            "cmd": "GetAiAlarm", "code": 0,
            "value": {"AiAlarm": {"ai_type": ai_type, "channel": 0, "max_target_height": 0.0, "max_target_width": 0.0,
                "min_target_height": 0.0, "min_target_width": 0.0, "scope": {"area": grid('1'), "cols": COLS, "rows": ROWS},
                "sensitivity": 60, "stay_time": 0}},
            "range": {"AiAlarm": {"ai_type": {"type1":"people","type2":"face","type3":"vehicle","type4":"dog_cat"}, "channel": 0,
                "max_target_height": 1.0, "max_target_width": 1.0, "min_target_height": 0.0, "min_target_width": 0.0,
                "scope": {"area": {"maxLen": 12999}, "cols": COLS, "rows": ROWS},
                "sensitivity": {"max":100,"min":0}, "stay_time": {"max":8,"min":0}}}
        })
    }

    fn ai_cfg() -> Value {
        json!({
            "cmd": "GetAiCfg", "code": 0,
            "value": {"AiDetectType": {"dog_cat":0,"face":0,"people":1,"vehicle":1}, "aiDisappearBackTime":10, "aiStopBackTime":20,
                      "aiTrack":1, "bSmartTrack":0, "channel":0, "trackTask": "1".repeat(168), "trackType": {"dog_cat":0,"face":0,"people":1,"vehicle":0}},
            "range": {"AiDetectType": {"dog_cat":"boolean","face":"boolean","people":"boolean","vehicle":"boolean"}, "bSmartTrack":"boolean", "channel":0}
        })
    }

    fn e1_pro() -> Read {
        let ai_state = json!({"value": {"channel":0,"dog_cat":{"alarm_state":0,"support":1},"face":{"alarm_state":0,"support":0},
                                        "people":{"alarm_state":0,"support":1},"vehicle":{"alarm_state":0,"support":0}}});
        let ai: Vec<_> = AI_TYPES
            .iter()
            .filter(|(key, _)| ai_supported(Some(&ai_state), key))
            .map(|(key, kind)| (*key, *kind, ai_alarm(key)))
            .collect();
        let motion = Some((MotionCmd::MdAlarm, md_alarm()));
        let cfg = Some(ai_cfg());
        Read {
            settings: parse(motion.as_ref().map(|(c, r)| (*c, r)), cfg.as_ref(), &ai),
            motion,
            ai,
            ai_cfg: cfg,
        }
    }

    fn patch(t: &DetectionType) -> DetectionPatch {
        DetectionPatch {
            kind: t.kind,
            revision: t.revision.clone(),
            enabled: None,
            sensitivity: None,
            delay: None,
            zone: None,
            target_size: None,
            periods: None,
        }
    }

    #[test]
    fn the_e1_pro_has_motion_people_and_pets() {
        let read = e1_pro();
        let s = &read.settings;
        let kinds: Vec<_> = s.types.iter().map(|t| t.kind).collect();
        // GetAiCfg lists vehicles as on, but GetAiState says it has none.
        assert_eq!(kinds, vec![Detection::Motion, Detection::Person, Detection::Pet]);
        let motion = s.get(Detection::Motion).unwrap();
        assert_eq!(motion.enabled, None, "motion is always on");
        // sensDef 10 of 1-50, counting down: 41.
        assert_eq!(
            motion.sensitivity,
            Some(Level {
                value: 41,
                min: 1,
                max: 50
            })
        );
        assert_eq!(motion.delay, None);
        assert_eq!(motion.target_size, None);
        let zone = motion.zone.as_ref().unwrap();
        assert_eq!((zone.cols, zone.rows, zone.cells.as_str()), (9, 5, grid('1').as_str()));
        assert_eq!(motion.periods.len(), 4);
        assert_eq!(
            motion.periods[3],
            SensitivityPeriod {
                enabled: false,
                start: "18:00".into(),
                end: "23:59".into(),
                sensitivity: 41
            }
        );
        let person = s.get(Detection::Person).unwrap();
        assert_eq!(person.enabled, Some(true));
        assert_eq!(
            person.sensitivity,
            Some(Level {
                value: 60,
                min: 0,
                max: 100
            })
        );
        assert_eq!(person.delay, Some(Level { value: 0, min: 0, max: 8 }));
        assert_eq!(
            person.target_size,
            Some(TargetSize {
                min_width: 0,
                min_height: 0,
                max_width: 100,
                max_height: 100
            })
        );
        assert!(person.periods.is_empty());
        assert_eq!(s.get(Detection::Pet).unwrap().enabled, Some(false));
    }

    #[test]
    fn a_motion_edit_keeps_everything_else() {
        let read = e1_pro();
        let motion = read.settings.get(Detection::Motion).unwrap().clone();
        let mut cells = grid('1');
        cells.replace_range(0..COLS, &"0".repeat(COLS));
        let mut periods = motion.periods.clone();
        periods[1] = SensitivityPeriod {
            enabled: true,
            start: "06:30".into(),
            end: "12:00".into(),
            sensitivity: 50,
        };
        let p = DetectionPatch {
            sensitivity: Some(45),
            zone: Some(cells.clone()),
            periods: Some(periods),
            ..patch(&motion)
        };
        let writes = edits(&read, 0, &p).unwrap();
        assert_eq!(writes.len(), 1);
        let (cmd, body) = &writes[0];
        assert_eq!(*cmd, "SetMdAlarm");
        let v = &body["MdAlarm"];
        assert_eq!(v["newSens"]["sensDef"], 6, "45 of 1-50 counting down");
        assert_eq!(v["scope"]["table"], cells);
        assert_eq!(v["scope"]["cols"], COLS);
        let changed = &v["newSens"]["sens"][1];
        assert_eq!(
            (
                changed["enable"].clone(),
                changed["beginMin"].clone(),
                changed["sensitivity"].clone()
            ),
            (json!(1), json!(30), json!(1))
        );
        // The other periods, and the fields nobody edits, are the camera's.
        let before = &read.motion.as_ref().unwrap().1["value"]["MdAlarm"];
        assert_eq!(v["newSens"]["sens"][0], before["newSens"]["sens"][0]);
        assert_eq!(v["newSens"]["sens"][1]["priority"], 0);
        assert_eq!(v["sens"], before["sens"]);
        assert_eq!(v["useNewSens"], 1);
        assert_eq!(v["channel"], 0);
        // Nothing changed: nothing sent.
        assert!(edits(&read, 0, &patch(&motion)).unwrap().is_empty());
        let same = DetectionPatch {
            sensitivity: Some(41),
            ..patch(&motion)
        };
        assert!(edits(&read, 0, &same).unwrap().is_empty());
    }

    #[test]
    fn an_ai_edit_writes_the_alarm_and_the_switch() {
        let read = e1_pro();
        let pet = read.settings.get(Detection::Pet).unwrap().clone();
        let p = DetectionPatch {
            enabled: Some(true),
            sensitivity: Some(75),
            delay: Some(2),
            target_size: Some(TargetSize {
                min_width: 10,
                min_height: 0,
                max_width: 100,
                max_height: 90,
            }),
            ..patch(&pet)
        };
        let writes = edits(&read, 0, &p).unwrap();
        let cmds: Vec<_> = writes.iter().map(|(c, _)| *c).collect();
        assert_eq!(cmds, vec!["SetAiAlarm", "SetAiCfg"]);
        let alarm = &writes[0].1["AiAlarm"];
        assert_eq!(alarm["ai_type"], "dog_cat");
        assert_eq!((alarm["sensitivity"].clone(), alarm["stay_time"].clone()), (json!(75), json!(2)));
        assert_eq!(alarm["min_target_width"], 0.1);
        assert_eq!(alarm["max_target_height"], 0.9);
        // Unchanged sizes stay as the camera had them ("no limit" is 0).
        assert_eq!(alarm["max_target_width"], 0.0);
        assert_eq!(alarm["scope"]["area"], grid('1'));
        let cfg = &writes[1].1;
        assert_eq!(cfg["AiDetectType"]["dog_cat"], 1);
        assert_eq!(cfg["AiDetectType"]["people"], 1);
        assert_eq!(cfg["trackTask"], "1".repeat(168));
        // Only the switch: only GetAiCfg's command.
        let switch_only = DetectionPatch {
            enabled: Some(true),
            ..patch(&pet)
        };
        let writes = edits(&read, 0, &switch_only).unwrap();
        assert_eq!(writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(), vec!["SetAiCfg"]);
    }

    #[test]
    fn edits_are_checked_first() {
        let read = e1_pro();
        let person = read.settings.get(Detection::Person).unwrap().clone();
        let stale = DetectionPatch {
            revision: "stale".into(),
            sensitivity: Some(10),
            ..patch(&person)
        };
        assert_eq!(edits(&read, 0, &stale), Err(DriverError::SettingChanged));
        let wide = DetectionPatch {
            delay: Some(9),
            ..patch(&person)
        };
        assert!(matches!(edits(&read, 0, &wide), Err(DriverError::InvalidSetting(_))));
        let vehicle = DetectionPatch {
            kind: Detection::Vehicle,
            ..patch(&person)
        };
        assert!(matches!(edits(&read, 0, &vehicle), Err(DriverError::Unsupported(_))));
    }

    #[test]
    fn older_firmware_keeps_motion_in_get_alarm() {
        // GetAlarm's md shape (reolink_aio's set_motion_detection and
        // set_md_sensitivity): enable, scope, sens per period.
        let reply = json!({
            "value": {"Alarm": {"channel": 0, "type": "md", "enable": 1, "scope": {"cols": COLS, "rows": ROWS, "table": grid('1')},
                "sens": [{"id":0,"sensitivity":20,"beginHour":0,"beginMin":0,"endHour":12,"endMin":0},
                         {"id":1,"sensitivity":21,"beginHour":12,"beginMin":0,"endHour":23,"endMin":59}]}},
            "range": {"Alarm": {"enable": "boolean", "scope": {"cols": {"max":COLS,"min":COLS}, "rows": {"max":ROWS,"min":ROWS}, "table": {"maxLen": 8159}},
                "sens": [{"sensitivity": {"max":50,"min":1}}, {"sensitivity": {"max":50,"min":1}}]}}
        });
        let motion = Some((MotionCmd::Alarm, reply));
        let read = Read {
            settings: parse(motion.as_ref().map(|(c, r)| (*c, r)), None, &[]),
            motion,
            ai: vec![],
            ai_cfg: None,
        };
        let t = read.settings.get(Detection::Motion).unwrap().clone();
        assert_eq!(t.enabled, Some(true));
        // The mean of 20 and 21, rounded, counting down: 51 - 21 = 30.
        assert_eq!(t.sensitivity.unwrap().value, 30);
        assert!(t.periods.is_empty());
        let p = DetectionPatch {
            enabled: Some(false),
            sensitivity: Some(40),
            ..patch(&t)
        };
        let writes = edits(&read, 0, &p).unwrap();
        assert_eq!(writes[0].0, "SetAlarm");
        let v = &writes[0].1["Alarm"];
        assert_eq!(v["enable"], 0);
        assert_eq!(v["type"], "md");
        assert_eq!(v["sens"][0]["sensitivity"], 11);
        assert_eq!(v["sens"][1]["sensitivity"], 11);
    }

    #[test]
    fn settings_without_ranges_are_not_offered() {
        let mut reply = ai_alarm("people");
        reply["range"]["AiAlarm"]["stay_time"] = Value::Null;
        reply["range"]["AiAlarm"]["scope"]["area"]["maxLen"] = json!(10);
        reply["range"]["AiAlarm"]["max_target_width"] = Value::Null;
        let t = ai_type("people", Detection::Person, &reply, None).unwrap();
        assert!(t.delay.is_none() && t.zone.is_none() && t.target_size.is_none() && t.enabled.is_none());
        assert!(t.sensitivity.is_some());
        // A zone whose length doesn't match its grid isn't offered either.
        let mut short = ai_alarm("people");
        short["value"]["AiAlarm"]["scope"]["area"] = json!("111");
        assert!(ai_type("people", Detection::Person, &short, None).unwrap().zone.is_none());
    }

    #[test]
    fn legacy_ai_state_is_a_number() {
        let state = json!({"value": {"channel": 0, "people": 0, "vehicle": 1}});
        assert!(ai_supported(Some(&state), "people"));
        assert!(!ai_supported(Some(&state), "dog_cat"));
        assert!(!ai_supported(None, "people"));
    }

    /// The E1 Pro's GetMask with `areas` (fw 3.1.0.4417).
    fn mask_reply(areas: Value, enable: u8) -> Value {
        json!({
            "value": {"Mask": {"area": areas, "channel": 0, "enable": enable}},
            "range": {"Mask": {"channel": 0, "enable": "boolean", "maxAreas": 4}}
        })
    }

    #[test]
    fn masks_are_fractions_of_the_screen_they_were_drawn_on() {
        let none = parse_masks(&mask_reply(Value::Null, 0)).unwrap();
        assert_eq!((none.enabled, none.max_areas, none.areas.len()), (false, 4, 0));
        let one = mask_reply(
            json!([{"block":{"color":0,"height":36,"layer":0,"width":128,"x":64,"y":36},"screen":{"height":360,"width":640}},
                   {"block":{"color":0,"height":0,"layer":0,"width":0,"x":0,"y":0},"screen":{"height":0,"width":0}}]),
            1,
        );
        let masks = parse_masks(&one).unwrap();
        assert!(masks.enabled);
        assert_eq!(
            masks.areas,
            vec![MaskArea {
                x: 0.1,
                y: 0.1,
                width: 0.2,
                height: 0.1
            }]
        );
        assert!(parse_masks(&json!({"value": {"Mask": {"enable": 0}}, "range": {}})).is_none());
    }

    #[test]
    fn a_mask_write_keeps_old_areas_and_places_new_ones() {
        let old = json!({"block":{"color":0,"height":36,"layer":0,"width":128,"x":64,"y":36},"screen":{"height":360,"width":640}});
        let reply = mask_reply(json!([old.clone()]), 0);
        let masks = parse_masks(&reply).unwrap();
        let patch = PrivacyMasksPatch {
            revision: masks.revision.clone(),
            enabled: true,
            areas: vec![
                masks.areas[0],
                MaskArea {
                    x: 0.5,
                    y: 0.5,
                    width: 0.5,
                    height: 0.5,
                },
            ],
        };
        let (v, slack) = mask_value(&reply, 0, &patch);
        assert_eq!(v["enable"], 1);
        assert_eq!(v["area"][0], old, "written as the camera had it");
        assert_eq!(
            v["area"][1],
            json!({"screen":{"width":640,"height":360},"block":{"x":320,"y":180,"width":320,"height":180}})
        );
        assert!((slack - 1.0 / 360.0).abs() < 1e-12);
        // With no area yet: the default screen.
        let empty = mask_reply(Value::Null, 0);
        let (v, _) = mask_value(
            &empty,
            2,
            &PrivacyMasksPatch {
                revision: String::new(),
                enabled: true,
                areas: vec![MaskArea {
                    x: 0.0,
                    y: 0.0,
                    width: 0.25,
                    height: 0.5,
                }],
            },
        );
        assert_eq!(
            v["area"][0]["block"],
            json!({"x":0,"y":0,"width":250,"height":500}),
            "the E1 Pro masked the left quarter, top half with this"
        );
        assert_eq!(v["channel"], 2);
        // Clearing every area.
        let (v, _) = mask_value(
            &reply,
            0,
            &PrivacyMasksPatch {
                revision: String::new(),
                enabled: false,
                areas: vec![],
            },
        );
        assert_eq!((v["enable"].clone(), v["area"].clone()), (json!(0), json!([])));
    }
}
