//! Allowlisted camera settings. Unknown vendor fields are preserved on a
//! fresh read/modify/write but are never returned through the hub API.
//!
//! The `display` section (2026-10-17): each stream's resolution, frame
//! rate, bit rate and keyframe interval from the camera's encoder ranges
//! (`GetEnc`: one range per main-stream resolution); the picture
//! (`GetImage`: brightness, contrast, saturation, sharpness, hue, each where
//! `GetAbility` says the camera has it); and `GetIsp`'s controls, levels
//! shown only for the mode that uses them (backlight and dynamic range
//! levels, manual exposure's gain and shutter, manual white balance's gains).
//! Left out of `GetIsp`: `bd_day` / `bd_night` (a mode and two levels per
//! day and night that neither the HTTP API's documentation nor reolink_aio
//! describes) and `encType` (no range).
use crate::camera::Abilities;
use crate::http::HttpApi;
use camstead_core::driver::DriverError;
use camstead_core::settings::{CameraSetting, CameraSettings, SettingKind, SettingPatch};
use serde_json::{Value, json};

/// One allowlisted value: its id (a localization key) and where it is in
/// the command's `value`.
#[derive(Debug, Clone, Copy)]
struct Field {
    id: &'static str,
    path: &'static str,
    /// Where its range is when not at `path` (a pair's `min` and `max`
    /// share their parent's).
    range: Option<&'static str>,
    /// Shown only when this `GetAbility` entry has a version.
    ability: Option<&'static str>,
    /// Shown only while the value at this path is this (a mode's level).
    when: Option<(&'static str, &'static str)>,
}

const fn f(id: &'static str, path: &'static str) -> Field {
    Field {
        id,
        path,
        range: None,
        ability: None,
        when: None,
    }
}

impl Field {
    const fn ranged(mut self, range: &'static str) -> Self {
        self.range = Some(range);
        self
    }
    const fn ability(mut self, key: &'static str) -> Self {
        self.ability = Some(key);
        self
    }
    const fn when(mut self, path: &'static str, value: &'static str) -> Self {
        self.when = Some((path, value));
        self
    }
}

struct Command {
    get: &'static str,
    set: Option<&'static str>,
    fields: Vec<Field>,
}
fn command(get: &'static str, set: &'static str, fields: Vec<Field>) -> Command {
    Command {
        get,
        set: (!set.is_empty()).then_some(set),
        fields,
    }
}

const MAIN_SIZE: &str = "/Enc/mainStream/size";
const SUB_SIZE: &str = "/Enc/subStream/size";

fn commands(section: &str) -> Result<Vec<Command>, DriverError> {
    Ok(match section {
        "sounds" => vec![
            command("GetAudioCfg", "SetAudioCfg", vec![f("speakerVolume", "/AudioCfg/volume")]),
            command("GetEnc", "SetEnc", vec![f("recordAudio", "/Enc/audio")]),
        ],
        "display" => vec![
            // Each stream's picture first: what most changes what the hub gets.
            command(
                "GetEnc",
                "SetEnc",
                vec![
                    f("hdResolution", MAIN_SIZE),
                    f("hdFps", "/Enc/mainStream/frameRate"),
                    f("hdBitrate", "/Enc/mainStream/bitRate"),
                    f("hdKeyframe", "/Enc/mainStream/gop").ability("supportGop"),
                    f("sdResolution", SUB_SIZE),
                    f("sdFps", "/Enc/subStream/frameRate"),
                    f("sdBitrate", "/Enc/subStream/bitRate"),
                    f("sdKeyframe", "/Enc/subStream/gop").ability("supportGop"),
                ],
            ),
            command(
                "GetImage",
                "SetImage",
                vec![
                    f("brightness", "/Image/bright").ability("ispBright"),
                    f("contrast", "/Image/contrast").ability("ispContrast"),
                    f("saturation", "/Image/saturation").ability("ispSatruation"),
                    f("sharpness", "/Image/sharpen").ability("ispSharpen"),
                    f("hue", "/Image/hue").ability("ispHue"),
                ],
            ),
            command(
                "GetIsp",
                "SetIsp",
                vec![
                    f("dayNight", "/Isp/dayNight"),
                    f("dayNightThreshold", "/Isp/dayNightThreshold"),
                    f("mirror", "/Isp/mirroring"),
                    f("flip", "/Isp/rotation"),
                    f("antiFlicker", "/Isp/antiFlicker"),
                    f("backlight", "/Isp/backLight"),
                    f("backlightLevel", "/Isp/blc").when("/Isp/backLight", "BackLightControl"),
                    f("dynamicRangeLevel", "/Isp/drc").when("/Isp/backLight", "DynamicRangeControl"),
                    f("exposure", "/Isp/exposure"),
                    f("gainMin", "/Isp/gain/min").ranged("/Isp/gain").when("/Isp/exposure", "Manual"),
                    f("gainMax", "/Isp/gain/max").ranged("/Isp/gain").when("/Isp/exposure", "Manual"),
                    f("shutterMin", "/Isp/shutter/min")
                        .ranged("/Isp/shutter")
                        .when("/Isp/exposure", "Manual"),
                    f("shutterMax", "/Isp/shutter/max")
                        .ranged("/Isp/shutter")
                        .when("/Isp/exposure", "Manual"),
                    f("whiteBalance", "/Isp/whiteBalance"),
                    f("redGain", "/Isp/redGain").when("/Isp/whiteBalance", "Manual"),
                    f("blueGain", "/Isp/blueGain").when("/Isp/whiteBalance", "Manual"),
                    f("noiseReduction", "/Isp/nr3d"),
                    f("hdr", "/Isp/hdr"),
                    f("constantFrameRate", "/Isp/constantFrameRate"),
                ],
            ),
            command(
                "GetOsd",
                "SetOsd",
                vec![
                    f("showName", "/Osd/osdChannel/enable"),
                    f("overlayName", "/Osd/osdChannel/name"),
                    f("namePosition", "/Osd/osdChannel/pos"),
                    f("showTime", "/Osd/osdTime/enable"),
                    f("timePosition", "/Osd/osdTime/pos"),
                    f("watermark", "/Osd/watermark"),
                ],
            ),
        ],
        "lights" => vec![
            command("GetIrLights", "SetIrLights", vec![f("infrared", "/IrLights/state")]),
            command("GetPowerLed", "SetPowerLed", vec![f("statusLight", "/PowerLed/state")]),
        ],
        "recording" => vec![command(
            "GetRecV20",
            "SetRecV20",
            vec![
                f("recordingEnabled", "/Rec/enable"),
                f("overwrite", "/Rec/overwrite"),
                f("preRecording", "/Rec/preRec"),
                f("postRecording", "/Rec/postRec"),
                f("recordAlways", "/Rec/schedule/table/TIMING"),
            ],
        )],
        "tracking" => vec![command(
            "GetAiCfg",
            "SetAiCfg",
            vec![
                f("autoTracking", "/bSmartTrack"),
                f("trackingStop", "/aiStopBackTime"),
                f("trackingLost", "/aiDisappearBackTime"),
            ],
        )],
        "maintenance" => vec![command(
            "GetAutoMaint",
            "SetAutoMaint",
            vec![
                f("autoReboot", "/AutoMaint/enable"),
                f("rebootDay", "/AutoMaint/weekDay"),
                f("rebootHour", "/AutoMaint/hour"),
                f("rebootMinute", "/AutoMaint/min"),
            ],
        )],
        "time" => vec![command(
            "GetNtp",
            "SetNtp",
            vec![
                f("ntpEnabled", "/Ntp/enable"),
                f("ntpServer", "/Ntp/server"),
                f("ntpPort", "/Ntp/port"),
                f("ntpInterval", "/Ntp/interval"),
            ],
        )],
        "device" => vec![command(
            "GetDevInfo",
            "",
            vec![
                f("deviceName", "/DevInfo/name"),
                f("model", "/DevInfo/model"),
                f("hardware", "/DevInfo/hardVer"),
                f("firmware", "/DevInfo/firmVer"),
                f("buildDate", "/DevInfo/buildDay"),
                f("serial", "/DevInfo/serial"),
            ],
        )],
        "network" => vec![
            command(
                "GetLocalLink",
                "",
                vec![
                    f("activeLink", "/LocalLink/activeLink"),
                    f("addressMode", "/LocalLink/type"),
                    f("ipAddress", "/LocalLink/static/ip"),
                    f("subnetMask", "/LocalLink/static/mask"),
                    f("gateway", "/LocalLink/static/gateway"),
                    f("dnsPrimary", "/LocalLink/dns/dns1"),
                    f("dnsSecondary", "/LocalLink/dns/dns2"),
                    f("macAddress", "/LocalLink/mac"),
                ],
            ),
            command("GetWifiSignal", "", vec![f("wifiSignal", "/wifiSignal")]),
        ],
        "storage" => vec![command(
            "GetHddInfo",
            "",
            vec![
                f("cardCapacity", "/HddInfo/0/capacity"),
                f("cardFree", "/HddInfo/0/size"),
                f("cardMounted", "/HddInfo/0/mount"),
                f("cardFormatted", "/HddInfo/0/format"),
            ],
        )],
        _ => return Err(DriverError::Unsupported("settings section".into())),
    })
}

/// A mode's sizes: one string, or a list of them.
fn sizes(v: &Value) -> Vec<Value> {
    match v {
        Value::String(_) => vec![v.clone()],
        Value::Array(list) => list.iter().filter(|s| s.is_string()).cloned().collect(),
        _ => vec![],
    }
}

fn has_size(mode_size: &Value, size: &Value) -> bool {
    sizes(mode_size).contains(size)
}

fn distinct(values: impl Iterator<Item = Value>) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for v in values {
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// The encoder's range for `enc` (the value's `Enc`): the mode of its
/// main-stream resolution, and of its sub-stream one where several share
/// a main one.
fn mode<'a>(modes: &'a [Value], enc: &Value) -> Option<&'a Value> {
    let (main, sub) = (&enc["mainStream"]["size"], &enc["subStream"]["size"]);
    let same_main = || modes.iter().filter(|m| has_size(&m["mainStream"]["size"], main));
    same_main()
        .find(|m| has_size(&m["subStream"]["size"], sub))
        .or_else(|| same_main().next())
}

fn range(reply: &Value, spec: &Field) -> Value {
    let path = spec.range.unwrap_or(spec.path);
    if let Some(modes) = reply["range"]["Enc"].as_array() {
        // Encoding ranges depend on the current resolution, not the first
        // advertised mode.
        let enc = &reply["value"]["Enc"];
        if path == MAIN_SIZE {
            return Value::Array(distinct(modes.iter().flat_map(|m| sizes(&m["mainStream"]["size"]))));
        }
        if path == SUB_SIZE {
            let main = &enc["mainStream"]["size"];
            return Value::Array(distinct(
                modes
                    .iter()
                    .filter(|m| has_size(&m["mainStream"]["size"], main))
                    .flat_map(|m| sizes(&m["subStream"]["size"])),
            ));
        }
        if let Some(m) = mode(modes, enc) {
            return m.pointer(path.strip_prefix("/Enc").unwrap_or(path)).cloned().unwrap_or(Value::Null);
        }
    }
    reply["range"].pointer(path).cloned().unwrap_or(Value::Null)
}

/// Whether the camera has this field: its ability (when `GetAbility` was
/// read) and the mode it belongs to.
fn shown(reply: &Value, spec: &Field, abilities: Option<Abilities<'_>>) -> bool {
    if let (Some(key), Some(ab)) = (spec.ability, abilities)
        && ab.ver(key) == 0
    {
        return false;
    }
    spec.when
        .is_none_or(|(path, value)| reply["value"].pointer(path).and_then(Value::as_str) == Some(value))
}

fn field(reply: &Value, spec: &Field, writable: bool) -> Option<CameraSetting> {
    let mut value = reply["value"].pointer(spec.path)?.clone();
    if !value.is_string() && !value.is_number() && !value.is_boolean() {
        return None;
    }
    let limits = range(reply, spec);
    let mut f = CameraSetting {
        id: spec.id.into(),
        kind: SettingKind::Info,
        value: Value::Null,
        writable: false,
        options: vec![],
        min: None,
        max: None,
        max_length: None,
    };
    if is_week(spec.path) {
        // A week of hours ("1" on), shown as one switch: every hour or none.
        // A mixed week (set in the vendor's app) shows, unchanged.
        let week = value.as_str()?;
        let every = |c: char| !week.is_empty() && week.chars().all(|h| h == c);
        let (on, off) = (every('1'), every('0'));
        if writable && (on || off) && !limits.is_null() {
            f.kind = SettingKind::Toggle;
            f.writable = true;
        }
        f.value = if on || off { json!(on) } else { json!("custom") };
        return Some(f);
    }
    if writable {
        let bit = |v: &Value| matches!(v.as_i64(), Some(0 | 1));
        let boolean = limits == "boolean"
            // `[0, 1]` (the E1 Pro's `constantFrameRate`) is a switch too.
            || limits.as_array().is_some_and(|o| o.len() == 2 && o.iter().all(bit) && o[0] != o[1]);
        if boolean && (value.is_boolean() || bit(&value)) {
            f.kind = SettingKind::Toggle;
            value = json!(value.as_bool().unwrap_or_else(|| value == 1));
        } else if let Some(options) = limits.as_array() {
            // One option is nothing to choose: shown as it is.
            if options.len() > 1 && options.iter().all(|v| v.is_string() || v.is_number()) && options.contains(&value) {
                f.kind = SettingKind::Choice;
                f.options = options.clone();
            }
        } else if limits["min"].is_i64() && limits["max"].is_i64() && value.is_i64() {
            f.kind = SettingKind::Number;
            f.min = limits["min"].as_i64();
            f.max = limits["max"].as_i64();
        } else if let Some(max) = limits["maxLen"].as_u64().filter(|v| *v <= 512)
            && value.is_string()
        {
            f.kind = SettingKind::Text;
            f.max_length = Some(max as usize);
        }
        f.writable = f.kind != SettingKind::Info;
    }
    f.value = value;
    Some(f)
}

/// A schedule's week: 168 hours, each "0" or "1". Only the around-the-clock
/// one is offered (recording on events stays the camera's own).
fn is_week(path: &str) -> bool {
    path.ends_with("/schedule/table/TIMING")
}

/// Never forward vendor error details: a rejected configuration can echo
/// credentials or other private settings in its response.
pub(crate) fn safe_error(error: crate::Error) -> DriverError {
    match error {
        crate::Error::AuthFailed => DriverError::AuthFailed,
        crate::Error::Api { code: -9 | -26 | -17, .. } | crate::Error::Unsupported(_) => DriverError::Unsupported("camera setting".into()),
        _ => DriverError::Offline("camera settings unavailable".into()),
    }
}
async fn read(http: &HttpApi, channel: u8, command: &Command) -> Result<Value, DriverError> {
    http.cmd_full(command.get, 1, json!({ "channel": channel }))
        .await
        .map_err(safe_error)
}

fn needs_abilities(cmds: &[Command]) -> bool {
    cmds.iter().any(|c| c.fields.iter().any(|f| f.ability.is_some()))
}

/// Every command of a section in one request (the E1 Pro's HTTPS is slow:
/// one handshake for all), and `GetAbility` when a field depends on it.
async fn read_all(http: &HttpApi, channel: u8, user: &str, cmds: &[Command]) -> Result<(Vec<Option<Value>>, Option<Value>), DriverError> {
    let ability = needs_abilities(cmds);
    let mut batch: Vec<(&str, u8, Value)> = cmds.iter().map(|c| (c.get, 1, json!({ "channel": channel }))).collect();
    if ability {
        batch.push(("GetAbility", 0, json!({ "User": { "userName": user } })));
    }
    let mut replies = http.batch(&batch).await.map_err(safe_error)?;
    let ability = if ability {
        replies.pop().and_then(Result::ok).map(|r| r["value"].clone())
    } else {
        None
    };
    let mut out = vec![];
    for reply in replies {
        match reply.map_err(safe_error) {
            Ok(r) => out.push(Some(r)),
            Err(DriverError::Unsupported(_)) => out.push(None),
            Err(e) => return Err(e),
        }
    }
    Ok((out, ability))
}

fn abilities(ability: Option<&Value>, channel: u8, own: bool) -> Option<Abilities<'_>> {
    ability.map(|a| {
        if own {
            Abilities::camera(a)
        } else {
            Abilities::channel(a, channel)
        }
    })
}

fn fields_of(cmd: &Command, reply: &Value, ab: Option<Abilities<'_>>) -> Vec<CameraSetting> {
    cmd.fields
        .iter()
        .filter(|spec| shown(reply, spec, ab))
        .filter_map(|spec| field(reply, spec, cmd.set.is_some()))
        .collect()
}

/// A section of a camera on its own (probes), with the abilities of the
/// user `http` logs in as.
pub async fn get(http: &HttpApi, channel: u8, section: &str) -> Result<CameraSettings, DriverError> {
    get_on(http, channel, true, http.username(), section).await
}

/// A section of `channel`'s settings (0 for a camera on its own; `own`
/// false for a channel of an NVR or Home Hub). `user` is the login, whose
/// abilities `GetAbility` reads.
pub async fn get_on(http: &HttpApi, channel: u8, own: bool, user: &str, section: &str) -> Result<CameraSettings, DriverError> {
    let cmds = commands(section)?;
    let (replies, ability) = read_all(http, channel, user, &cmds).await?;
    let ab = abilities(ability.as_ref(), channel, own);
    let mut fields = vec![];
    for (cmd, reply) in cmds.iter().zip(&replies) {
        if let Some(reply) = reply {
            fields.extend(fields_of(cmd, reply, ab));
        }
    }
    Ok(CameraSettings {
        section: section.into(),
        fields,
    })
}

/// [`set_on`] for a camera on its own (probes).
pub async fn set(http: &HttpApi, channel: u8, section: &str, patch: &SettingPatch) -> Result<CameraSettings, DriverError> {
    set_on(http, channel, true, http.username(), section, patch).await
}

pub async fn set_on(
    http: &HttpApi,
    channel: u8,
    own: bool,
    user: &str,
    section: &str,
    patch: &SettingPatch,
) -> Result<CameraSettings, DriverError> {
    let specs = commands(section)?;
    let (cmd, spec) = specs
        .iter()
        .find_map(|cmd| cmd.fields.iter().find(|f| f.id == patch.field).map(|spec| (cmd, *spec)))
        .ok_or_else(|| DriverError::InvalidSetting("unknown setting".into()))?;
    let set = cmd.set.ok_or_else(|| DriverError::InvalidSetting("read-only setting".into()))?;
    let reply = read(http, channel, cmd).await?;
    if spec.ability.is_some() || spec.when.is_some() {
        let ability = if spec.ability.is_some() {
            http.cmd("GetAbility", 0, json!({ "User": { "userName": user } })).await.ok()
        } else {
            None
        };
        if !shown(&reply, &spec, abilities(ability.as_ref(), channel, own)) {
            return Err(DriverError::Unsupported("camera setting".into()));
        }
    }
    let value = edited_value(&reply, channel, &spec, patch)?;
    http.cmd(set, 0, value).await.map_err(safe_error)?;
    let result = get_on(http, channel, own, user, section).await?;
    if !result.fields.iter().any(|f| f.id == patch.field && f.value == patch.value) {
        return Err(DriverError::SettingChanged);
    }
    Ok(result)
}

fn edited_value(reply: &Value, channel: u8, spec: &Field, patch: &SettingPatch) -> Result<Value, DriverError> {
    let current = field(reply, spec, true).ok_or_else(|| DriverError::Unsupported("camera setting".into()))?;
    if current.value != patch.expected {
        return Err(DriverError::SettingChanged);
    }
    if !current.accepts(&patch.value) {
        return Err(DriverError::InvalidSetting("value outside supported range".into()));
    }
    if spec.path == MAIN_SIZE || spec.path == SUB_SIZE {
        return resized(reply, spec.path, &patch.value);
    }
    pair_in_order(reply, spec, &patch.value)?;
    let mut value = reply["value"].clone();
    let slot = value
        .pointer_mut(spec.path)
        .ok_or_else(|| DriverError::Unsupported("camera setting".into()))?;
    *slot = if is_week(spec.path) {
        let hours = slot.as_str().map_or(168, |w| w.chars().count());
        json!(if patch.value == true { "1" } else { "0" }.repeat(hours))
    } else if current.kind == SettingKind::Toggle && slot.is_number() {
        json!(u8::from(patch.value == true))
    } else {
        patch.value.clone()
    };
    // Some getters omit channel while their setters require it.
    for root in ["AudioCfg", "IrLights"] {
        if let Some(object) = value.get_mut(root).and_then(Value::as_object_mut) {
            object.insert("channel".into(), json!(channel));
        }
    }
    Ok(value)
}

/// A pair's `min` stays at or under its `max` (manual exposure's gain and
/// shutter): the camera would refuse it, or worse, keep it.
fn pair_in_order(reply: &Value, spec: &Field, value: &Value) -> Result<(), DriverError> {
    if spec.range.is_none() {
        return Ok(());
    }
    let (Some(parent), Some(new)) = (spec.path.rsplit_once('/').map(|(p, _)| p), value.as_i64()) else {
        return Ok(());
    };
    let other = |key: &str| reply["value"].pointer(&format!("{parent}/{key}")).and_then(Value::as_i64);
    let ordered = match spec.path.rsplit('/').next() {
        Some("min") => other("max").is_none_or(|max| new <= max),
        Some("max") => other("min").is_none_or(|min| new >= min),
        _ => true,
    };
    if ordered {
        Ok(())
    } else {
        Err(DriverError::InvalidSetting("the lowest above the highest".into()))
    }
}

/// `value` from a list, or the mode's default, or its first.
fn pick(current: &Value, list: &Value, default: &Value) -> Value {
    match list.as_array() {
        Some(options) if !options.is_empty() => {
            if options.contains(current) {
                current.clone()
            } else if options.contains(default) {
                default.clone()
            } else {
                options[0].clone()
            }
        }
        // A `{min, max}` range (the keyframe interval).
        _ => match (current.as_i64(), list["min"].as_i64(), list["max"].as_i64()) {
            (Some(v), Some(min), Some(max)) if (min..=max).contains(&v) => current.clone(),
            (Some(_), Some(min), Some(max)) => default
                .as_i64()
                .filter(|d| (min..=max).contains(d))
                .map_or_else(|| json!(min), |d| json!(d)),
            _ => current.clone(),
        },
    }
}

/// The encoder at another resolution: the new mode's ranges apply to both
/// streams, so each stream's frame rate, bit rate and keyframe interval
/// are kept where the mode allows them, and set to the mode's defaults
/// where it doesn't (as Reolink's own apps do). Everything else stays.
fn resized(reply: &Value, path: &str, size: &Value) -> Result<Value, DriverError> {
    let modes = reply["range"]["Enc"]
        .as_array()
        .ok_or_else(|| DriverError::Unsupported("camera setting".into()))?;
    let mut value = reply["value"].clone();
    let enc = value["Enc"].clone();
    let (stream, main) = if path == MAIN_SIZE {
        ("mainStream", size.clone())
    } else {
        ("subStream", enc["mainStream"]["size"].clone())
    };
    let target = modes
        .iter()
        .filter(|m| has_size(&m["mainStream"]["size"], &main))
        .find(|m| stream == "mainStream" || has_size(&m["subStream"]["size"], size))
        .ok_or_else(|| DriverError::InvalidSetting("value outside supported range".into()))?;
    value["Enc"][stream]["size"] = size.clone();
    if let Some((w, h)) = size.as_str().and_then(|s| s.split_once('*'))
        && let (Ok(w), Ok(h)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>())
    {
        for (key, n) in [("width", w), ("height", h)] {
            if value["Enc"][stream].get(key).is_some() {
                value["Enc"][stream][key] = json!(n);
            }
        }
    }
    for s in ["mainStream", "subStream"] {
        if s == "subStream" && stream == "mainStream" {
            // The sub stream keeps its size where the new mode has it.
            let sub = &enc["subStream"]["size"];
            if !has_size(&target["subStream"]["size"], sub)
                && let Some(first) = sizes(&target["subStream"]["size"]).first()
            {
                value["Enc"]["subStream"]["size"] = first.clone();
            }
        }
        let (r, default) = (&target[s], &target[s]["default"]);
        for key in ["frameRate", "bitRate", "gop"] {
            if let Some(current) = enc[s].get(key)
                && !r[key].is_null()
            {
                value["Enc"][s][key] = pick(current, &r[key], &default[key]);
            }
        }
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_edit_preserves_unknown_camera_fields_and_rejects_stale_values() {
        let reply = json!({"value":{"AudioCfg":{"volume":90,"unknown":{"keep":true}}},"range":{"AudioCfg":{"volume":{"min":0,"max":100}}}});
        let spec = f("speakerVolume", "/AudioCfg/volume");
        let patch = SettingPatch {
            field: "speakerVolume".into(),
            value: json!(50),
            expected: json!(90),
        };
        let edited = edited_value(&reply, 0, &spec, &patch).unwrap();
        assert_eq!(edited["AudioCfg"]["volume"], 50);
        assert_eq!(edited["AudioCfg"]["unknown"], reply["value"]["AudioCfg"]["unknown"]);
        assert_eq!(edited["AudioCfg"]["channel"], 0);
        // An NVR channel's settings name that channel.
        assert_eq!(edited_value(&reply, 3, &spec, &patch).unwrap()["AudioCfg"]["channel"], 3);
        assert_eq!(
            edited_value(
                &reply,
                0,
                &spec,
                &SettingPatch {
                    expected: json!(80),
                    ..patch.clone()
                }
            ),
            Err(DriverError::SettingChanged)
        );
        assert!(
            edited_value(
                &reply,
                0,
                &spec,
                &SettingPatch {
                    value: json!(101),
                    ..patch
                }
            )
            .is_err()
        );
    }
    #[test]
    fn fields_require_camera_ranges_and_never_expose_unknown_values() {
        let reply = json!({"value":{"AudioCfg":{"volume":90,"password":"secret"}},"range":{"AudioCfg":{"volume":{"min":0,"max":100}}}});
        let f = field(&reply, &f("speakerVolume", "/AudioCfg/volume"), true).unwrap();
        assert!(f.accepts(&json!(50)));
        for value in [json!(101), json!(-1), json!(0.5), json!("50"), Value::Null] {
            assert!(!f.accepts(&value));
        }
        assert!(!serde_json::to_string(&f).unwrap().contains("secret"));
        let no_ranges = json!({"value":{"AudioCfg":{"volume":90}}});
        assert!(
            !field(&no_ranges, &super::f("speakerVolume", "/AudioCfg/volume"), true)
                .unwrap()
                .writable
        );
    }
    #[test]
    fn encoder_ranges_match_resolution_and_boolean_values_are_typed() {
        let reply = json!({"value":{"Enc":{"audio":1,"mainStream":{"size":"B","frameRate":20}}},"range":{"Enc":[{"audio":"boolean","mainStream":{"size":"A","frameRate":[30]}},{"audio":"boolean","mainStream":{"size":"B","frameRate":[10,20]}}]}});
        let fps = field(&reply, &f("hdFps", "/Enc/mainStream/frameRate"), true).unwrap();
        assert!(fps.accepts(&json!(10)));
        assert!(!fps.accepts(&json!(30)));
        let audio = field(&reply, &f("recordAudio", "/Enc/audio"), true).unwrap();
        assert_eq!(audio.value, true);
        assert!(audio.accepts(&json!(false)));
        assert!(!audio.accepts(&json!(0)));
    }

    /// The E1 Pro's `GetEnc` (fw 3.1.0.4417, read 2026-10-17): three main
    /// resolutions, one sub resolution, ranges per main resolution.
    fn e1_enc() -> Value {
        let sub = json!({"bitRate":[128,256,384,512,768,1024,1228],"default":{"bitRate":1024,"frameRate":10,"gop":4},"frameRate":[15,10,7,4],"gop":{"max":4,"min":1},"height":512,"profile":["Base","Main","High"],"size":"896*512","width":896});
        json!({
            "value":{"Enc":{"audio":1,"channel":0,
                "mainStream":{"bitRate":4096,"frameRate":20,"gop":2,"height":1616,"profile":"High","size":"2880*1616","width":2880},
                "subStream":{"bitRate":1024,"frameRate":10,"gop":4,"height":512,"profile":"High","size":"896*512","width":896}}},
            "range":{"Enc":[
                {"audio":"boolean","chnBit":1,"mainStream":{"bitRate":[2048,3072,4096,5120],"default":{"bitRate":3072,"frameRate":20,"gop":2},"frameRate":[20,18,16,15,12,10,8,6,4,2],"gop":{"max":2,"min":1},"height":1616,"profile":["Base","Main","High"],"size":"2880*1616","vType":"h264","width":2880},"subStream":sub},
                {"audio":"boolean","chnBit":1,"mainStream":{"bitRate":[2048,3072,4096],"default":{"bitRate":3072,"frameRate":20,"gop":2},"frameRate":[25,22,20,18,16,15,12,10,8,6,4,2],"gop":{"max":2,"min":1},"height":1440,"profile":["Base","Main","High"],"size":"2560*1440","vType":"h264","width":2560},"subStream":sub},
                {"audio":"boolean","chnBit":1,"mainStream":{"bitRate":[1024,1536,2048,2560,3072,4096],"default":{"bitRate":2560,"frameRate":15,"gop":2},"frameRate":[20,18,16,15,12,10,8,6,4,2],"gop":{"max":2,"min":1},"height":1296,"profile":["Base","Main","High"],"size":"2304*1296","vType":"h264","width":2304},"subStream":sub}
            ]}
        })
    }

    #[test]
    fn resolutions_come_from_the_encoder_s_modes() {
        let reply = e1_enc();
        let hd = field(&reply, &f("hdResolution", MAIN_SIZE), true).unwrap();
        assert_eq!(hd.kind, SettingKind::Choice);
        assert_eq!(hd.options, vec![json!("2880*1616"), json!("2560*1440"), json!("2304*1296")]);
        // One sub resolution: nothing to choose.
        let sd = field(&reply, &f("sdResolution", SUB_SIZE), true).unwrap();
        assert_eq!((sd.kind, sd.value, sd.writable), (SettingKind::Info, json!("896*512"), false));
        let key = field(&reply, &f("hdKeyframe", "/Enc/mainStream/gop"), true).unwrap();
        assert_eq!((key.kind, key.min, key.max), (SettingKind::Number, Some(1), Some(2)));
        let sub_key = field(&reply, &f("sdKeyframe", "/Enc/subStream/gop"), true).unwrap();
        assert_eq!((sub_key.value, sub_key.max), (json!(4), Some(4)));
    }

    #[test]
    fn a_new_resolution_takes_its_mode_s_ranges() {
        let reply = e1_enc();
        let spec = f("hdResolution", MAIN_SIZE);
        let to = |size: &str| SettingPatch {
            field: "hdResolution".into(),
            value: json!(size),
            expected: json!("2880*1616"),
        };
        // 2560*1440 has 20 fps and 4096 kbps: both kept.
        let v = edited_value(&reply, 0, &spec, &to("2560*1440")).unwrap();
        let main = &v["Enc"]["mainStream"];
        assert_eq!(
            (main["size"].clone(), main["width"].clone(), main["height"].clone()),
            (json!("2560*1440"), json!(2560), json!(1440))
        );
        assert_eq!(
            (main["frameRate"].clone(), main["bitRate"].clone(), main["gop"].clone()),
            (json!(20), json!(4096), json!(2))
        );
        assert_eq!(main["profile"], "High");
        assert_eq!(v["Enc"]["subStream"], reply["value"]["Enc"]["subStream"]);
        // 5120 kbps is 1616's but not 1440's: 1440's default.
        let mut fast = reply.clone();
        fast["value"]["Enc"]["mainStream"]["bitRate"] = json!(5120);
        let fast_edit = edited_value(&fast, 0, &spec, &to("2560*1440")).unwrap();
        assert_eq!(fast_edit["Enc"]["mainStream"]["bitRate"], 3072);
        // 25 fps isn't 1616's: back at its default.
        let mut quick = reply.clone();
        quick["value"]["Enc"]["mainStream"]["size"] = json!("2560*1440");
        quick["value"]["Enc"]["mainStream"]["frameRate"] = json!(25);
        let back = edited_value(
            &quick,
            0,
            &spec,
            &SettingPatch {
                expected: json!("2560*1440"),
                ..to("2880*1616")
            },
        )
        .unwrap();
        assert_eq!(back["Enc"]["mainStream"]["frameRate"], 20);
        // A size the camera doesn't list is refused before anything is sent.
        assert!(edited_value(&reply, 0, &spec, &to("1920*1080")).is_err());
    }

    #[test]
    fn levels_show_only_for_the_mode_that_uses_them() {
        let isp = |backlight: &str, exposure: &str| {
            json!({"value":{"Isp":{"backLight":backlight,"blc":128,"drc":100,"exposure":exposure,"gain":{"min":1,"max":62},"constantFrameRate":0}},
                   "range":{"Isp":{"backLight":["Off","BackLightControl","DynamicRangeControl"],"blc":{"min":0,"max":255},"drc":{"min":0,"max":255},
                            "exposure":["Auto","Manual"],"gain":{"min":1,"max":100},"constantFrameRate":[0,1]}}})
        };
        let cmds = commands("display").unwrap();
        let isp_cmd = cmds.iter().find(|c| c.get == "GetIsp").unwrap();
        let ids = |reply: &Value| fields_of(isp_cmd, reply, None).into_iter().map(|f| f.id).collect::<Vec<_>>();
        let off = ids(&isp("Off", "Auto"));
        assert!(
            !off.iter()
                .any(|id| id == "backlightLevel" || id == "dynamicRangeLevel" || id == "gainMin")
        );
        let blc = ids(&isp("BackLightControl", "Manual"));
        assert!(blc.contains(&"backlightLevel".to_string()) && !blc.contains(&"dynamicRangeLevel".to_string()));
        assert!(blc.contains(&"gainMin".to_string()) && blc.contains(&"gainMax".to_string()));
        // `[0, 1]` is a switch.
        let reply = isp("Off", "Auto");
        let cfr = field(&reply, &f("constantFrameRate", "/Isp/constantFrameRate"), true).unwrap();
        assert_eq!((cfr.kind, cfr.value.clone()), (SettingKind::Toggle, json!(false)));
        let on = edited_value(
            &reply,
            0,
            &f("constantFrameRate", "/Isp/constantFrameRate"),
            &SettingPatch {
                field: "constantFrameRate".into(),
                value: json!(true),
                expected: json!(false),
            },
        )
        .unwrap();
        assert_eq!(on["Isp"]["constantFrameRate"], 1);
        // Gain's lowest can't pass its highest.
        let manual = isp("Off", "Manual");
        let gain_min = f("gainMin", "/Isp/gain/min").ranged("/Isp/gain");
        let g = field(&manual, &gain_min, true).unwrap();
        assert_eq!((g.min, g.max, g.value.clone()), (Some(1), Some(100), json!(1)));
        let raise = |v: i64| SettingPatch {
            field: "gainMin".into(),
            value: json!(v),
            expected: json!(1),
        };
        assert_eq!(
            edited_value(&manual, 0, &gain_min, &raise(50)).unwrap()["Isp"]["gain"],
            json!({"min":50,"max":62})
        );
        assert!(edited_value(&manual, 0, &gain_min, &raise(70)).is_err());
    }

    #[test]
    fn picture_controls_follow_the_camera_s_abilities() {
        // The E1 Pro: ispHue 0, the others 1; GetImage reports all five.
        let ability = json!({"Ability":{"abilityChn":[{"ispBright":{"permit":6,"ver":1},"ispContrast":{"permit":6,"ver":1},
            "ispSatruation":{"permit":6,"ver":1},"ispSharpen":{"permit":6,"ver":1},"ispHue":{"permit":0,"ver":0}}]}});
        let reply = json!({"value":{"Image":{"bright":128,"channel":0,"contrast":128,"hue":128,"saturation":128,"sharpen":128}},
            "range":{"Image":{"bright":{"max":255,"min":0},"channel":0,"contrast":{"max":255,"min":0},"hue":{"max":255,"min":0},"saturation":{"max":255,"min":0},"sharpen":{"max":255,"min":0}}}});
        let cmds = commands("display").unwrap();
        let image = cmds.iter().find(|c| c.get == "GetImage").unwrap();
        let ids: Vec<String> = fields_of(image, &reply, Some(Abilities::camera(&ability)))
            .into_iter()
            .map(|f| f.id)
            .collect();
        assert_eq!(ids, ["brightness", "contrast", "saturation", "sharpness"]);
        // Without GetAbility, everything the camera reports.
        assert_eq!(fields_of(image, &reply, None).len(), 5);
    }

    #[test]
    fn around_the_clock_is_every_hour_of_the_week_or_none() {
        // The E1 Pro's GetRecV20 (fw 3.1.0.4417): events on, continuous off.
        let (on, off) = ("1".repeat(168), "0".repeat(168));
        let reply = |timing: &str| {
            json!({"value":{"Rec":{"enable":1,"packTime":"","schedule":{"channel":0,"table":{"MD":on,"AI_PEOPLE":on,"TIMING":timing}}}},
                   "range":{"Rec":{"enable":"boolean","schedule":{"channel":0,"table":{"MD":"boolean","AI_PEOPLE":"boolean","TIMING":"boolean"}}}}})
        };
        let spec = f("recordAlways", "/Rec/schedule/table/TIMING");
        let fl = field(&reply(&off), &spec, true).unwrap();
        assert_eq!((fl.kind, fl.value.clone(), fl.writable), (SettingKind::Toggle, json!(false), true));
        let patch = SettingPatch {
            field: "recordAlways".into(),
            value: json!(true),
            expected: json!(false),
        };
        let edited = edited_value(&reply(&off), 0, &spec, &patch).unwrap();
        assert_eq!(edited["Rec"]["schedule"]["table"]["TIMING"], on);
        // Event recording and the camera's other fields stay as they were.
        assert_eq!(edited["Rec"]["schedule"]["table"]["MD"], on);
        assert_eq!(edited["Rec"]["packTime"], "");
        assert_eq!(field(&reply(&on), &spec, true).unwrap().value, json!(true));
        let off_again = edited_value(
            &reply(&on),
            0,
            &spec,
            &SettingPatch {
                value: json!(false),
                expected: json!(true),
                ..patch.clone()
            },
        )
        .unwrap();
        assert_eq!(off_again["Rec"]["schedule"]["table"]["TIMING"], off);
        // A week set by hour elsewhere shows, and can't be flattened from here.
        let mixed = format!("{}{}", "1".repeat(84), "0".repeat(84));
        let fl = field(&reply(&mixed), &spec, true).unwrap();
        assert_eq!((fl.kind, fl.value, fl.writable), (SettingKind::Info, json!("custom"), false));
        assert!(edited_value(&reply(&mixed), 0, &spec, &patch).is_err());
        // No advertised range: shown, not writable.
        let mut bare = reply(&off);
        bare["range"] = json!({});
        assert!(!field(&bare, &spec, true).unwrap().writable);
    }
    #[test]
    fn readonly_and_unknown_sections_cannot_be_written() {
        assert!(commands("SetUser").is_err());
        let reply = json!({"value":{"DevInfo":{"model":"Demo"}},"range":{"DevInfo":{"model":{"maxLen":128}}}});
        assert!(!field(&reply, &f("model", "/DevInfo/model"), false).unwrap().accepts(&json!("New")));
    }
}
