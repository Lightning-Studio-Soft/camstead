//! PTZ presets, the guard position, patrols and calibration over the HTTPS
//! API: `GetPtzPreset`/`SetPtzPreset`, `GetPtzGuard`/`SetPtzGuard`,
//! `GetPtzPatrol`/`SetPtzPatrol`, `PtzCtrl` (`StartPatrol`, `StopPatrol`)
//! and `PtzCheck`. Going to a preset or to the guard position is
//! [`crate::camera::ReolinkCamera::ptz`].
//!
//! The commands, their fields and which abilities say a camera has them
//! follow reolink_aio (https://github.com/starkillerOG/reolink_aio, MIT
//! License, Copyright (c) 2021 starkillerOG). The preset list's ids, the
//! guard's ranges and the firmware's placeholder patrols were read from the
//! E1 Pro (fw 3.1.0.4417, 2026-10-17; docs/qa/2026-10-17-ptz-siren-light).
//!
//! Reads ask for the camera's ranges (`action: 1`). Writes read fresh,
//! check the change against what the camera has now, edit the camera's own
//! object (unknown fields are kept) and read back.

use camstead_core::detection::Level;
use camstead_core::driver::DriverError;
use camstead_core::ptz::{Bounds, GuardPatch, PatrolPatch, PatrolStop, PtzGuard, PtzPatrol, PtzPreset, PtzPresets};
use serde_json::{Value, json};

use crate::baichuan::BaichuanClient;
use crate::http::HttpApi;
use crate::settings::safe_error;

/// Reolink's preset names are at most this long when the camera gives no
/// range (`name.maxLen` 31 on the E1 Pro).
const NAME_MAX: u8 = 31;

fn unsupported(what: &str) -> DriverError {
    DriverError::Unsupported(what.into())
}

fn bounds(range: &Value) -> Option<Bounds> {
    let (min, max) = (range["min"].as_i64()?, range["max"].as_i64()?);
    (min <= max).then_some(Bounds { min, max })
}

// ---------------------------------------------------------------- presets

/// Every slot the camera has (enabled or not), as it sent them.
fn slots(reply: &Value) -> &[Value] {
    reply["value"]["PtzPreset"].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn parse_presets(reply: &Value) -> Option<PtzPresets> {
    let slots = slots(reply);
    if slots.is_empty() {
        return None;
    }
    let presets = slots
        .iter()
        .filter(|p| p["enable"].as_i64() == Some(1))
        .filter_map(|p| {
            Some(PtzPreset {
                id: u32::try_from(p["id"].as_u64()?).ok()?,
                name: p["name"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect();
    let max_name_length = reply["range"]["PtzPreset"]["name"]["maxLen"]
        .as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .filter(|n| *n > 0)
        .unwrap_or(NAME_MAX);
    Some(PtzPresets {
        presets,
        max_presets: u16::try_from(slots.len()).unwrap_or(u16::MAX),
        max_name_length,
    })
}

async fn read_presets(http: &HttpApi, channel: u8) -> Result<(PtzPresets, Value), DriverError> {
    let reply = http
        .cmd_full("GetPtzPreset", 1, json!({ "channel": channel }))
        .await
        .map_err(safe_error)?;
    let presets = parse_presets(&reply).ok_or_else(|| unsupported("PTZ presets"))?;
    Ok((presets, reply))
}

pub async fn presets(http: &HttpApi, channel: u8) -> Result<PtzPresets, DriverError> {
    Ok(read_presets(http, channel).await?.0)
}

/// The slot `id` as the camera sent it, edited: `enable`, and `name` when
/// given. `SetPtzPreset` with `enable: 1` saves the current position.
fn slot_value(reply: &Value, channel: u8, id: u32, enable: bool, name: Option<&str>) -> Option<Value> {
    let mut slot = slots(reply).iter().find(|p| p["id"].as_u64() == Some(u64::from(id)))?.clone();
    slot["enable"] = json!(u8::from(enable));
    if let Some(name) = name {
        slot["name"] = json!(name);
    }
    slot["channel"] = json!(channel);
    Some(slot)
}

/// The first slot that holds nothing.
fn free_slot(reply: &Value) -> Option<u32> {
    slots(reply)
        .iter()
        .filter(|p| p["enable"].as_i64() != Some(1))
        .filter_map(|p| p["id"].as_u64().and_then(|id| u32::try_from(id).ok()))
        .min()
}

/// Saves the current position as a new preset named `name`.
pub async fn save_preset(http: &HttpApi, channel: u8, name: &str) -> Result<PtzPreset, DriverError> {
    let (presets, reply) = read_presets(http, channel).await?;
    let name = presets.name(name)?;
    if presets.full() {
        return Err(DriverError::InvalidSetting("the camera keeps no more presets".into()));
    }
    let id = free_slot(&reply).ok_or_else(|| DriverError::InvalidSetting("the camera keeps no more presets".into()))?;
    let slot = slot_value(&reply, channel, id, true, Some(&name)).ok_or_else(|| unsupported("PTZ presets"))?;
    http.cmd("SetPtzPreset", 0, json!({ "PtzPreset": slot }))
        .await
        .map_err(safe_error)?;
    let after = presets_after(http, channel, |p| p.get(id).is_some_and(|p| p.name == name)).await?;
    match after.get(id) {
        Some(p) if p.name == name => Ok(p.clone()),
        _ => Err(DriverError::SettingChanged),
    }
}

/// The E1 Pro answers `SetPtzPreset` before it lists the change: read back
/// until `done` (2026-10-17: the first read after saving still showed the
/// slot empty, a later one the preset).
const READ_BACK: (u32, std::time::Duration) = (8, std::time::Duration::from_millis(500));

/// The presets once `done` holds for them, or as last read.
async fn presets_after(http: &HttpApi, channel: u8, done: impl Fn(&PtzPresets) -> bool) -> Result<PtzPresets, DriverError> {
    let mut last = read_presets(http, channel).await?.0;
    for _ in 1..READ_BACK.0 {
        if done(&last) {
            break;
        }
        tokio::time::sleep(READ_BACK.1).await;
        last = read_presets(http, channel).await?.0;
    }
    Ok(last)
}

/// How long a turn to a preset may take before renaming it anyway.
const SETTLE_MAX: std::time::Duration = std::time::Duration::from_secs(25);

/// Turns to preset `id` and waits until the motors stop: two equal
/// positions 400 ms apart (Baichuan 433), or [`SETTLE_MAX`] without one.
async fn go_and_settle(bc: &BaichuanClient, channel: u8, id: u32) -> Result<(), DriverError> {
    bc.ptz_preset(channel, id).await.map_err(DriverError::from)?;
    let started = std::time::Instant::now();
    let mut last = None;
    while started.elapsed() < SETTLE_MAX {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let now = bc.ptz_position(channel).await.ok();
        if now.is_some() && now == last {
            return Ok(());
        }
        last = now;
    }
    Ok(())
}

/// A new name for preset `id`, at its position. `SetPtzPreset` saves the
/// name *with the position the camera is at* (the E1 Pro, 2026-10-17:
/// renamed after a turn, the preset went to where it was renamed), so the
/// camera first turns to the preset and stops there; it stays there.
pub async fn rename_preset(
    http: &HttpApi,
    bc: Option<&BaichuanClient>,
    channel: u8,
    id: u32,
    name: &str,
) -> Result<PtzPreset, DriverError> {
    let (presets, _) = read_presets(http, channel).await?;
    if presets.get(id).is_none() {
        return Err(DriverError::InvalidSetting("no such preset".into()));
    }
    let name = presets.name(name)?;
    // Without Baichuan the position can't be watched: the camera can't
    // be renamed without moving the preset.
    let bc = bc.ok_or_else(|| DriverError::Offline("the camera's session is down".into()))?;
    go_and_settle(bc, channel, id).await?;
    let (_, reply) = read_presets(http, channel).await?;
    let slot = slot_value(&reply, channel, id, true, Some(&name)).ok_or_else(|| unsupported("PTZ presets"))?;
    http.cmd("SetPtzPreset", 0, json!({ "PtzPreset": slot }))
        .await
        .map_err(safe_error)?;
    match presets_after(http, channel, |p| p.get(id).is_some_and(|p| p.name == name))
        .await?
        .get(id)
    {
        Some(p) if p.name == name => Ok(p.clone()),
        _ => Err(DriverError::SettingChanged),
    }
}

pub async fn delete_preset(http: &HttpApi, channel: u8, id: u32) -> Result<(), DriverError> {
    let (presets, reply) = read_presets(http, channel).await?;
    if presets.get(id).is_none() {
        return Err(DriverError::InvalidSetting("no such preset".into()));
    }
    let slot = slot_value(&reply, channel, id, false, None).ok_or_else(|| unsupported("PTZ presets"))?;
    http.cmd("SetPtzPreset", 0, json!({ "PtzPreset": slot }))
        .await
        .map_err(safe_error)?;
    if presets_after(http, channel, |p| p.get(id).is_none()).await?.get(id).is_some() {
        return Err(DriverError::SettingChanged);
    }
    Ok(())
}

// ---------------------------------------------------------------- guard

/// `GetPtzGuard` with ranges; `None` without a ranged `timeout` (a camera
/// that answers without having a guard position).
pub(crate) fn parse_guard(reply: &Value) -> Option<PtzGuard> {
    let v = &reply["value"]["PtzGuard"];
    let range = bounds(&reply["range"]["PtzGuard"]["timeout"])?;
    Some(
        PtzGuard {
            revision: String::new(),
            enabled: v["benable"].as_i64() == Some(1),
            set: v["bexistPos"].as_i64() == Some(1),
            return_after: Level {
                value: v["timeout"].as_i64()?,
                min: range.min,
                max: range.max,
            },
        }
        .sealed(),
    )
}

async fn read_guard(http: &HttpApi, channel: u8) -> Result<(PtzGuard, Value), DriverError> {
    let reply = http
        .cmd_full("GetPtzGuard", 1, json!({ "channel": channel }))
        .await
        .map_err(safe_error)?;
    let guard = parse_guard(&reply).ok_or_else(|| unsupported("PTZ guard"))?;
    Ok((guard, reply))
}

pub async fn guard(http: &HttpApi, channel: u8) -> Result<PtzGuard, DriverError> {
    Ok(read_guard(http, channel).await?.0)
}

/// `SetPtzGuard`'s parameters for `patch` (reolink_aio's `set_ptz_guard`:
/// `cmdStr` `setPos`, with `bSaveCurrentPos` only to save the position);
/// `None` when nothing changes.
fn guard_value(current: &PtzGuard, channel: u8, patch: &GuardPatch) -> Option<Value> {
    let enable = patch.enabled.unwrap_or(current.enabled);
    let timeout = patch.return_after.unwrap_or(current.return_after.value);
    if !patch.set_here && enable == current.enabled && timeout == current.return_after.value {
        return None;
    }
    let mut v = json!({ "channel": channel, "cmdStr": "setPos", "benable": u8::from(enable), "timeout": timeout });
    if patch.set_here {
        v["bSaveCurrentPos"] = json!(1);
    }
    Some(v)
}

pub async fn set_guard(http: &HttpApi, channel: u8, patch: &GuardPatch) -> Result<PtzGuard, DriverError> {
    let (current, _) = read_guard(http, channel).await?;
    current.check(patch)?;
    if let Some(value) = guard_value(&current, channel, patch) {
        http.cmd("SetPtzGuard", 0, json!({ "PtzGuard": value })).await.map_err(safe_error)?;
    }
    let mut after = read_guard(http, channel).await?.0;
    for _ in 1..READ_BACK.0 {
        if after.shows(patch) {
            return Ok(after);
        }
        tokio::time::sleep(READ_BACK.1).await;
        after = read_guard(http, channel).await?.0;
    }
    if !after.shows(patch) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

// ---------------------------------------------------------------- patrol

/// The first patrol the camera lists (the one reolink_aio drives), as sent.
fn first_patrol(reply: &Value) -> Option<&Value> {
    reply["value"]["PtzPatrol"]
        .as_array()?
        .iter()
        .min_by_key(|p| p["id"].as_u64().unwrap_or(u64::MAX))
}

pub(crate) fn parse_patrol(reply: &Value) -> Option<PtzPatrol> {
    let p = first_patrol(reply)?;
    let r = &reply["range"]["PtzPatrol"]["preset"];
    let dwell = bounds(&r["dwellTime"])?;
    let speed = bounds(&r["speed"])?;
    let stops = p["preset"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|s| {
            Some(PatrolStop {
                preset: u32::try_from(s["id"].as_u64()?).ok()?,
                dwell_seconds: s["dwellTime"].as_i64()?,
                speed: s["speed"].as_i64()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(
        PtzPatrol {
            revision: String::new(),
            running: p["running"].as_i64() == Some(1),
            stops,
            dwell,
            speed,
        }
        .sealed(),
    )
}

async fn read_patrol(http: &HttpApi, channel: u8) -> Result<(PtzPatrol, Value), DriverError> {
    let reply = http
        .cmd_full("GetPtzPatrol", 1, json!({ "channel": channel }))
        .await
        .map_err(safe_error)?;
    let patrol = parse_patrol(&reply).ok_or_else(|| unsupported("PTZ patrol"))?;
    Ok((patrol, reply))
}

pub async fn patrol(http: &HttpApi, channel: u8) -> Result<PtzPatrol, DriverError> {
    Ok(read_patrol(http, channel).await?.0)
}

/// The patrol as the camera sent it with `stops` (on when there are any).
fn patrol_value(reply: &Value, channel: u8, stops: &[PatrolStop]) -> Option<Value> {
    let mut v = first_patrol(reply)?.clone();
    v["preset"] = Value::Array(
        stops
            .iter()
            .map(|s| json!({ "id": s.preset, "dwellTime": s.dwell_seconds, "speed": s.speed }))
            .collect(),
    );
    v["enable"] = json!(u8::from(!stops.is_empty()));
    v["channel"] = json!(channel);
    Some(v)
}

pub async fn set_patrol(http: &HttpApi, channel: u8, patch: &PatrolPatch) -> Result<PtzPatrol, DriverError> {
    let (current, reply) = read_patrol(http, channel).await?;
    let (presets, _) = read_presets(http, channel).await?;
    current.check(patch, &presets)?;
    let id = first_patrol(&reply).and_then(|p| p["id"].as_u64()).unwrap_or(0);
    // A tour that changes stops first, so it starts on the new ones.
    if current.running && patch.stops.as_ref().is_some_and(|s| s != &current.stops) {
        ctrl_patrol(http, channel, id, false).await?;
    }
    if let Some(stops) = patch.stops.as_ref().filter(|s| *s != &current.stops) {
        let value = patrol_value(&reply, channel, stops).ok_or_else(|| unsupported("PTZ patrol"))?;
        http.cmd("SetPtzPatrol", 0, json!({ "PtzPatrol": value }))
            .await
            .map_err(safe_error)?;
    }
    if let Some(run) = patch.running {
        ctrl_patrol(http, channel, id, run).await?;
        // The camera reports the tour a moment later (reolink_aio waits 1 s).
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    let (after, _) = read_patrol(http, channel).await?;
    if patch.stops.as_ref().is_some_and(|s| s != &after.stops) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

async fn ctrl_patrol(http: &HttpApi, channel: u8, id: u64, start: bool) -> Result<(), DriverError> {
    let op = if start { "StartPatrol" } else { "StopPatrol" };
    http.cmd("PtzCtrl", 0, json!({ "channel": channel, "op": op, "id": id }))
        .await
        .map(|_| ())
        .map_err(safe_error)
}

// ---------------------------------------------------------------- calibration

/// `PtzCheck`: the camera turns to its limits and back.
pub async fn calibrate(http: &HttpApi, channel: u8) -> Result<(), DriverError> {
    http.cmd("PtzCheck", 0, json!({ "channel": channel }))
        .await
        .map(|_| ())
        .map_err(safe_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The E1 Pro's GetPtzPreset (fw 3.1.0.4417, factory reset; 3 of its
    /// 64 slots), with one preset saved.
    fn preset_reply() -> Value {
        json!({
            "cmd": "GetPtzPreset", "code": 0,
            "range": {"PtzPreset": {"channel": 0, "enable": "boolean", "id": {"max": 64, "min": 1}, "imgName": {"maxLen": 31}, "name": {"maxLen": 31}}},
            "value": {"PtzPreset": [
                {"channel": 0, "enable": 0, "id": 0, "imgName": "", "name": "pos1"},
                {"channel": 0, "enable": 1, "id": 1, "imgName": "", "name": "Door"},
                {"channel": 0, "enable": 0, "id": 2, "imgName": "", "name": "pos3"}
            ]}
        })
    }

    #[test]
    fn presets_are_the_enabled_slots() {
        let p = parse_presets(&preset_reply()).unwrap();
        assert_eq!(
            p,
            PtzPresets {
                presets: vec![PtzPreset {
                    id: 1,
                    name: "Door".into()
                }],
                max_presets: 3,
                max_name_length: 31,
            }
        );
        // The value's ids (0-based), not the range's (1-64), are what
        // goes back to the camera.
        assert_eq!(free_slot(&preset_reply()), Some(0));
        assert!(parse_presets(&json!({ "value": { "PtzPreset": [] } })).is_none());
    }

    #[test]
    fn a_saved_slot_keeps_the_cameras_fields() {
        let mut reply = preset_reply();
        reply["value"]["PtzPreset"][0]["unknown"] = json!("kept");
        let slot = slot_value(&reply, 0, 0, true, Some("Sofa")).unwrap();
        assert_eq!(
            slot,
            json!({"channel": 0, "enable": 1, "id": 0, "imgName": "", "name": "Sofa", "unknown": "kept"})
        );
        let off = slot_value(&reply, 0, 1, false, None).unwrap();
        assert_eq!(off["enable"], 0);
        assert_eq!(off["name"], "Door");
        assert!(slot_value(&reply, 0, 9, true, None).is_none());
    }

    /// The E1 Pro's GetPtzGuard (factory reset).
    fn guard_reply() -> Value {
        json!({
            "cmd": "GetPtzGuard", "code": 0,
            "range": {"PtzGuard": {"benable": 0, "bexistPos": 0, "bneedSetPos": 0, "channel": 0, "cmdStr": ["setPos", "toPos"], "imgName": {"maxLen": 31}, "timeout": {"max": 300, "min": 10}}},
            "value": {"PtzGuard": {"benable": 0, "bexistPos": 0, "channel": 0, "imgName": "", "timeout": 60}}
        })
    }

    #[test]
    fn guard_from_the_camera_and_back() {
        let g = parse_guard(&guard_reply()).unwrap();
        assert!(!g.enabled && !g.set);
        assert_eq!(
            g.return_after,
            Level {
                value: 60,
                min: 10,
                max: 300
            }
        );
        let patch = |enabled, return_after, set_here| GuardPatch {
            revision: g.revision.clone(),
            enabled,
            return_after,
            set_here,
        };
        assert_eq!(guard_value(&g, 0, &patch(None, None, false)), None);
        assert_eq!(guard_value(&g, 0, &patch(Some(false), Some(60), false)), None);
        assert_eq!(
            guard_value(&g, 0, &patch(Some(true), Some(120), true)),
            Some(json!({"channel": 0, "cmdStr": "setPos", "benable": 1, "timeout": 120, "bSaveCurrentPos": 1}))
        );
        assert_eq!(
            guard_value(&g, 2, &patch(None, Some(30), false)),
            Some(json!({"channel": 2, "cmdStr": "setPos", "benable": 0, "timeout": 30}))
        );
        // No ranged timeout: not a guard the hub can set.
        assert!(parse_guard(&json!({ "value": { "PtzGuard": { "timeout": 60 } } })).is_none());
    }

    /// reolink_aio's PtzPatrol shape, with the E1 Pro's ranges and one
    /// patrol set.
    fn patrol_reply() -> Value {
        json!({
            "cmd": "GetPtzPatrol", "code": 0,
            "range": {"PtzPatrol": {"enable": "boolean", "id": {"max": 1, "min": 1}, "name": {"maxLen": 31},
                       "preset": {"dwellTime": {"max": 300, "min": 1}, "id": {"max": 64, "min": 1}, "speed": {"max": 64, "min": 1}}, "running": "boolean"}},
            "value": {"PtzPatrol": [
                {"channel": 0, "enable": 0, "id": 1, "name": "cruise2", "preset": null, "running": 0},
                {"channel": 0, "enable": 1, "id": 0, "name": "cruise1", "running": 1,
                 "preset": [{"id": 1, "dwellTime": 10, "speed": 32}, {"id": 4, "dwellTime": 5, "speed": 20}]}
            ]}
        })
    }

    #[test]
    fn the_first_patrol_and_its_stops() {
        let p = parse_patrol(&patrol_reply()).unwrap();
        assert!(p.running);
        assert_eq!(
            p.stops,
            vec![
                PatrolStop {
                    preset: 1,
                    dwell_seconds: 10,
                    speed: 32
                },
                PatrolStop {
                    preset: 4,
                    dwell_seconds: 5,
                    speed: 20
                }
            ]
        );
        assert_eq!((p.dwell, p.speed), (Bounds { min: 1, max: 300 }, Bounds { min: 1, max: 64 }));
        let stops = [PatrolStop {
            preset: 2,
            dwell_seconds: 3,
            speed: 8,
        }];
        let v = patrol_value(&patrol_reply(), 0, &stops).unwrap();
        assert_eq!(v["id"], 0);
        assert_eq!(v["name"], "cruise1");
        assert_eq!(v["enable"], 1);
        assert_eq!(v["preset"], json!([{"id": 2, "dwellTime": 3, "speed": 8}]));
        assert_eq!(patrol_value(&patrol_reply(), 0, &[]).unwrap()["enable"], 0);
        // The E1 Pro's placeholders: patrols with no stops parse (the
        // ability flag, not the reply, says it has none).
        let empty = json!({"range": patrol_reply()["range"], "value": {"PtzPatrol": [{"channel": 0, "enable": 0, "id": 0, "name": "cruise1", "preset": null, "running": 0}]}});
        assert_eq!(parse_patrol(&empty).unwrap().stops, vec![]);
    }
}
