//! PTZ over `OPPTZControl` (python-dvr's `ptz` and `ptz_step`, MIT): a
//! direction command with `Preset` 65535 starts turning until the same
//! command comes with `Preset` -1. Presets are `SetPreset`, `GotoPreset`
//! and `ClearPreset` with the preset's number; their names live in the
//! `Uart.PTZPreset` configuration, one list per channel, which the driver
//! reads and writes back with only its change (never rebuilt).
//!
//! Whether a channel has PTZ at all isn't one flag on these boards: a
//! protocol set in `Uart.PTZ` (an analogue dome behind a DVR), or
//! `SystemFunction` saying it tours or turns (pan and tilt Wi-Fi cameras).
//! Neither was checked on a device here.

use camstead_core::api::PtzDirection;
use serde_json::{Value, json};

/// A direction command's `Preset` that starts the move, and the one that
/// stops it.
pub const START: i64 = 65535;
pub const STOP: i64 = -1;

/// Preset numbers the hub saves into: 1–32. Pelco-D domes behind a DVR use
/// some numbers above that for their own functions (menus, scans).
pub const MAX_PRESETS: u16 = 32;
/// The longest name written.
pub const MAX_NAME: u8 = 31;

/// The hub's speed (1–64) as a `Step` (1–8).
pub fn speed(speed: Option<u8>) -> u8 {
    let s = speed.unwrap_or(32).clamp(1, 64);
    (s - 1) / 8 + 1
}

pub fn direction(d: PtzDirection) -> &'static str {
    match d {
        PtzDirection::Up => "DirectionUp",
        PtzDirection::Down => "DirectionDown",
        PtzDirection::Left => "DirectionLeft",
        PtzDirection::Right => "DirectionRight",
        PtzDirection::LeftUp => "DirectionLeftUp",
        PtzDirection::LeftDown => "DirectionLeftDown",
        PtzDirection::RightUp => "DirectionRightUp",
        PtzDirection::RightDown => "DirectionRightDown",
    }
}

/// The `OPPTZControl` object for `command` on `channel`.
pub fn control(channel: u8, command: &str, preset: i64, step: u8) -> Value {
    json!({
        "Command": command,
        "Parameter": {
            "AUX": { "Number": 0, "Status": "On" },
            "Channel": channel,
            "MenuOpts": "Enter",
            "POINT": { "bottom": 0, "left": 0, "right": 0, "top": 0 },
            "Pattern": "SetBegin",
            "Preset": preset,
            "Step": step,
            "Tour": 0
        }
    })
}

/// Where a channel's list is in `Uart.PTZPreset`: one list per channel
/// (`[[…], […]]`), or one list for a device with one.
fn list_path(v: &Value, channel: u8) -> Option<String> {
    let rows = v.as_array()?;
    if rows.first().is_some_and(Value::is_array) {
        rows.get(usize::from(channel)).filter(|r| r.is_array())?;
        Some(format!("/{channel}"))
    } else if channel == 0 {
        Some(String::new())
    } else {
        None
    }
}

fn id_of(p: &Value) -> Option<u32> {
    ["Id", "ID", "PresetId", "Index"].iter().find_map(|k| {
        p[*k]
            .as_u64()
            .or_else(|| p[*k].as_str().and_then(|s| s.trim().parse().ok()))
            .and_then(|n| u32::try_from(n).ok())
    })
}

fn name_key(p: &Value) -> &'static str {
    if p.get("Name").is_some() && p.get("PresetName").is_none() {
        "Name"
    } else {
        "PresetName"
    }
}

/// A channel's presets (number, name); `None` when the configuration isn't
/// a list this driver reads.
pub fn presets(v: &Value, channel: u8) -> Option<Vec<(u32, String)>> {
    let path = list_path(v, channel)?;
    let list = v.pointer(&path)?.as_array()?;
    Some(
        list.iter()
            .filter_map(|p| {
                let id = id_of(p).filter(|id| *id > 0)?;
                let name = p[name_key(p)].as_str().unwrap_or("").trim().to_string();
                Some((id, if name.is_empty() { format!("Preset {id}") } else { name }))
            })
            .collect(),
    )
}

/// The configuration with preset `id` named `name` (added when it isn't
/// listed); everything else as it was.
pub fn renamed(v: &Value, channel: u8, id: u32, name: &str) -> Option<Value> {
    let mut out = v.clone();
    let path = list_path(v, channel)?;
    let list = out.pointer_mut(&path)?.as_array_mut()?;
    match list.iter_mut().find(|p| id_of(p) == Some(id)) {
        Some(p) => {
            let key = name_key(p);
            p.as_object_mut()?.insert(key.into(), Value::String(name.into()));
        }
        None => list.push(json!({ "Id": id, "PresetName": name })),
    }
    Some(out)
}

/// The configuration without preset `id`.
pub fn removed(v: &Value, channel: u8, id: u32) -> Option<Value> {
    let mut out = v.clone();
    let path = list_path(v, channel)?;
    out.pointer_mut(&path)?.as_array_mut()?.retain(|p| id_of(p) != Some(id));
    Some(out)
}

/// `SystemFunction` flags that mean the camera turns.
const PTZ_FLAGS: &[&str] = &["supportptz", "supportptztour", "supportptzcontrol", "supportptzdirectioncontrol"];

/// Whether `channel` turns: a PTZ protocol set for it, or the device says
/// it tours or turns.
pub fn has_ptz(system_function: Option<&Value>, uart_ptz: Option<&Value>, channel: u8) -> bool {
    let protocol = uart_ptz
        .and_then(|u| match u {
            Value::Array(rows) => rows.get(usize::from(channel)),
            Value::Object(_) if channel == 0 => Some(u),
            _ => None,
        })
        .and_then(|r| ["ProtocolName", "PTZProtocol", "Protocol"].iter().find_map(|k| r[*k].as_str()))
        .is_some_and(|p| !p.trim().is_empty() && !p.trim().eq_ignore_ascii_case("none"));
    let said = system_function.and_then(Value::as_object).is_some_and(|f| {
        f.values().filter_map(Value::as_object).any(|section| {
            section
                .iter()
                .any(|(k, v)| v.as_bool() == Some(true) && PTZ_FLAGS.contains(&k.to_ascii_lowercase().as_str()))
        })
    });
    protocol || said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_speeds_and_their_stop() {
        assert_eq!((speed(Some(1)), speed(Some(32)), speed(Some(64)), speed(None)), (1, 4, 8, 4));
        let start = control(0, direction(PtzDirection::LeftUp), START, 4);
        assert_eq!(start["Command"], "DirectionLeftUp");
        assert_eq!(start["Parameter"]["Preset"], 65535);
        assert_eq!(control(1, "DirectionLeftUp", STOP, 4)["Parameter"]["Preset"], -1);
        assert_eq!(control(1, "GotoPreset", 3, 4)["Parameter"]["Channel"], 1);
    }

    #[test]
    fn preset_lists_per_channel_kept_as_they_were() {
        let v = json!([[{ "Id": 1, "PresetName": "Gate", "Extra": true }], [{ "Id": 2, "PresetName": "" }]]);
        assert_eq!(presets(&v, 0).unwrap(), [(1, "Gate".to_string())]);
        assert_eq!(presets(&v, 1).unwrap(), [(2, "Preset 2".to_string())]);
        assert_eq!(presets(&v, 2), None);
        let r = renamed(&v, 0, 1, "Front gate").unwrap();
        assert_eq!(r[0][0], json!({ "Id": 1, "PresetName": "Front gate", "Extra": true }));
        assert_eq!(r[1], v[1], "the other channel as it was");
        let added = renamed(&v, 0, 4, "Yard").unwrap();
        assert_eq!(presets(&added, 0).unwrap(), [(1, "Gate".to_string()), (4, "Yard".to_string())]);
        assert_eq!(presets(&removed(&added, 0, 1).unwrap(), 0).unwrap(), [(4, "Yard".to_string())]);
        // One flat list (a camera), names under "Name".
        let flat = json!([{ "ID": "3", "Name": "Door" }]);
        assert_eq!(presets(&flat, 0).unwrap(), [(3, "Door".to_string())]);
        assert_eq!(renamed(&flat, 0, 3, "Back door").unwrap()[0]["Name"], "Back door");
        assert_eq!(presets(&json!([]), 0).unwrap(), []);
        assert_eq!(presets(&json!({ "x": 1 }), 0), None);
    }

    #[test]
    fn which_channels_turn() {
        let tours = json!({ "OtherFunction": { "SupportPTZTour": true, "SupportWIFI": true } });
        let fixed = json!({ "OtherFunction": { "SupportPTZTour": false } });
        assert!(has_ptz(Some(&tours), None, 0));
        assert!(!has_ptz(Some(&fixed), None, 0));
        let uart = json!([{ "ProtocolName": "NONE" }, { "ProtocolName": "PELCOD" }]);
        assert!(!has_ptz(None, Some(&uart), 0));
        assert!(has_ptz(None, Some(&uart), 1));
        assert!(!has_ptz(None, None, 0));
    }
}
