//! Camera administration over the HTTPS API (`camstead_core::admin`):
//! users (`GetUser`, `AddUser`, `ModifyUser`, `DelUser`), time (`GetTime`,
//! `SetTime`, with `GetNtp`'s switch), firmware (`GetDevInfo`,
//! `CheckFirmware`, `UpgradePrepare` and `Upgrade`), restart (`Reboot`, else
//! Baichuan's) and factory reset (`Restore`).
//!
//! The commands follow reolink_aio (https://github.com/starkillerOG/reolink_aio,
//! MIT License, Copyright (c) 2021 starkillerOG): `set_time`, `check_new_firmware`
//! (`CheckFirmware` makes the camera ask Reolink's servers; it never installs),
//! `upload_firmware` (40 960-byte chunks named `name&uuid&chunk&length`) and
//! `reboot`. The shapes were read from the E1 Pro (fw 3.1.0.4417,
//! 2026-10-17; docs/qa/2026-10-17-admin-network). Passwords go to the camera
//! and nowhere else: no reply that carries one is kept or logged.

use std::time::Duration;

use bytes::Bytes;
use camstead_core::admin::{
    CameraTime, CameraTimePatch, CameraUser, CameraUsers, DateFormat, Dst, DstMoment, Firmware, HourFormat, NewCameraUser, UserLevel,
};
use camstead_core::driver::DriverError;
use camstead_core::ptz::Bounds;
use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use serde_json::{Value, json};
use tracing::info;

use crate::camera::Abilities;
use crate::http::HttpApi;
use crate::settings::safe_error;

/// A write the camera refused (a taken name, a password it won't take):
/// its reason stays on the hub, as for every setting.
fn refused(error: crate::Error) -> DriverError {
    match error {
        crate::Error::Api { code: -9 | -26 | -17, .. } => DriverError::Unsupported("camera setting".into()),
        crate::Error::Api { .. } => DriverError::InvalidSetting("the camera refused it".into()),
        other => safe_error(other),
    }
}

fn bounds(range: &Value, fallback: Bounds) -> Bounds {
    match (range["minLen"].as_i64(), range["maxLen"].as_i64()) {
        (Some(min), Some(max)) if min <= max => Bounds { min, max },
        (None, Some(max)) => Bounds { min: fallback.min, max },
        _ => fallback,
    }
}

// ------------------------------------------------------------------ users

/// `GetUser` with ranges, the hub's login (`login`) marked.
pub(crate) fn parse_users(reply: &Value, login: &str) -> CameraUsers {
    let users = reply["value"]["User"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|u| {
                    let name = u["userName"].as_str()?.to_string();
                    Some(CameraUser {
                        hub: name == login,
                        level: UserLevel::parse(u["level"].as_str().unwrap_or("")).unwrap_or(UserLevel::Guest),
                        name,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let range = &reply["range"]["User"];
    let mut levels: Vec<UserLevel> = range["level"]
        .as_array()
        .map(|l| l.iter().filter_map(|v| v.as_str().and_then(UserLevel::parse)).collect())
        .unwrap_or_else(|| vec![UserLevel::Guest, UserLevel::Admin]);
    levels.sort();
    levels.dedup();
    CameraUsers {
        users,
        levels,
        name_length: bounds(&range["userName"], Bounds { min: 1, max: 31 }),
        password_length: bounds(&range["password"], Bounds { min: 6, max: 31 }),
        factory_password: false,
    }
}

pub async fn users(http: &HttpApi, login: &str) -> Result<CameraUsers, DriverError> {
    let reply = http.cmd_full("GetUser", 1, json!({})).await.map_err(safe_error)?;
    Ok(parse_users(&reply, login))
}

pub async fn add_user(http: &HttpApi, login: &str, user: &NewCameraUser) -> Result<CameraUsers, DriverError> {
    users(http, login).await?.check_new(user)?;
    let param = json!({ "User": { "userName": user.name, "password": user.password, "level": user.level.as_str() } });
    http.cmd("AddUser", 0, param).await.map_err(refused)?;
    info!(user = %user.name, level = user.level.as_str(), "camera user added");
    let after = users(http, login).await?;
    after.user(&user.name).ok_or(DriverError::SettingChanged)?;
    Ok(after)
}

/// `ModifyUser`'s parameters, in the order tried: the E1 Pro (fw
/// 3.1.0.4417, 2026-10-17) takes `newPassword` (with or without
/// `oldPassword`) and answers `-4 param error` to `password`, which older
/// API guides name; `old` is the login's own password when it changes
/// itself.
pub(crate) fn modify_user_params(name: &str, password: &str, old: Option<&str>) -> Vec<Value> {
    let mut out = vec![];
    if let Some(old) = old {
        out.push(json!({ "User": { "userName": name, "oldPassword": old, "newPassword": password } }));
    }
    out.push(json!({ "User": { "userName": name, "newPassword": password } }));
    out.push(json!({ "User": { "userName": name, "password": password } }));
    out
}

/// `ModifyUser` with the new password (`old`: the user's own, when it's the
/// login changing itself). The camera keeps the user's level.
pub async fn set_password(http: &HttpApi, name: &str, password: &str, old: Option<&str>) -> Result<(), DriverError> {
    let mut last = None;
    for param in modify_user_params(name, password, old) {
        match http.cmd("ModifyUser", 0, param).await {
            Ok(_) => {
                info!(user = %name, "camera user's password changed");
                return Ok(());
            }
            // Refused: nothing changed. Another shape, for firmware that
            // names it differently.
            Err(e @ crate::Error::Api { .. }) => last = Some(e),
            Err(e) => return Err(refused(e)),
        }
    }
    Err(last.map_or(DriverError::InvalidSetting("the camera refused it".into()), refused))
}

pub async fn delete_user(http: &HttpApi, login: &str, name: &str) -> Result<CameraUsers, DriverError> {
    let current = users(http, login).await?;
    current
        .user(name)
        .ok_or_else(|| DriverError::InvalidSetting("no such user".into()))?;
    if current.refuse_delete(name).is_some() {
        return Err(DriverError::InvalidSetting("the hub keeps this user".into()));
    }
    http.cmd("DelUser", 0, json!({ "User": { "userName": name } }))
        .await
        .map_err(refused)?;
    info!(user = %name, "camera user deleted");
    let after = users(http, login).await?;
    if after.user(name).is_some() {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

// ------------------------------------------------------------------- time

const DATE_FORMATS: [(&str, DateFormat); 3] = [
    ("DD/MM/YYYY", DateFormat::Dmy),
    ("MM/DD/YYYY", DateFormat::Mdy),
    ("YYYY/MM/DD", DateFormat::Ymd),
];

fn date_format(s: &str) -> Option<DateFormat> {
    DATE_FORMATS.iter().find(|(k, _)| *k == s).map(|(_, f)| *f)
}

fn date_format_str(f: DateFormat) -> &'static str {
    DATE_FORMATS.iter().find(|(_, v)| *v == f).map_or("DD/MM/YYYY", |(k, _)| k)
}

fn moment(dst: &Value, prefix: &str) -> Option<DstMoment> {
    let n = |key: &str| dst[format!("{prefix}{key}")].as_u64().and_then(|v| u8::try_from(v).ok());
    let m = DstMoment {
        month: n("Mon")?,
        week: n("Week")?,
        weekday: n("Weekday")?,
        hour: n("Hour")?,
        minute: n("Min")?,
    };
    m.valid().then_some(m)
}

/// `GetTime` with ranges (and `GetNtp`'s switch). Reolink's `timeZone` is
/// seconds *west* of UTC (the reset E1 Pro: 28800 read 13:34 at 21:34 UTC).
pub(crate) fn parse_time(reply: &Value, ntp: Option<&Value>) -> Option<CameraTime> {
    let (v, r) = (&reply["value"], &reply["range"]);
    let t = &v["Time"];
    let west = t["timeZone"].as_i64()?;
    let num = |key: &str| t[key].as_u64().and_then(|v| u32::try_from(v).ok());
    let local_time = NaiveDate::from_ymd_opt(i32::try_from(t["year"].as_i64()?).ok()?, num("mon")?, num("day")?)?.and_hms_opt(
        num("hour")?,
        num("min")?,
        num("sec")?,
    )?;
    let tz_range = &r["Time"]["timeZone"];
    let offsets = match (tz_range["min"].as_i64(), tz_range["max"].as_i64()) {
        (Some(min), Some(max)) => Bounds {
            min: -max / 60,
            max: -min / 60,
        },
        _ => Bounds { min: -720, max: 840 },
    };
    let d = &v["Dst"];
    let dst = match (d["enable"].as_i64(), d["offset"].as_i64(), moment(d, "start"), moment(d, "end")) {
        (Some(on), Some(hours), Some(start), Some(end)) => Some(Dst {
            enabled: on == 1,
            offset_minutes: i32::try_from(hours * 60).ok()?,
            start,
            end,
        }),
        _ => None,
    };
    let off = &r["Dst"]["offset"];
    let dst_offsets = match (off["min"].as_i64(), off["max"].as_i64()) {
        (Some(min), Some(max)) if dst.is_some() && min <= max && max <= 3 => (min..=max).map(|h| (h * 60) as i32).collect(),
        _ => vec![],
    };
    let hour_format = match (t["hourFmt"].as_i64(), r["Time"]["hourFmt"].is_object()) {
        (Some(0), true) => Some(HourFormat::H24),
        (Some(1), true) => Some(HourFormat::H12),
        _ => None,
    };
    let date_formats = r["Time"]["timeFmt"]
        .as_array()
        .map(|l| l.iter().filter_map(|v| v.as_str().and_then(date_format)).collect())
        .unwrap_or_default();
    Some(
        CameraTime {
            revision: String::new(),
            utc_offset_minutes: i32::try_from(-west / 60).ok()?,
            offsets,
            dst,
            dst_offsets,
            hour_format,
            date_format: t["timeFmt"].as_str().and_then(date_format),
            date_formats,
            local_time,
            dst_now: t["isDst"].as_i64().map(|v| v == 1),
            drift_seconds: None,
            ntp: ntp.and_then(|n| n["value"]["Ntp"]["enable"].as_i64()).map(|v| v == 1),
            follows: None,
        }
        .sealed(),
    )
}

async fn read_time(http: &HttpApi) -> Result<(CameraTime, Value), DriverError> {
    let cmds = [("GetTime", 1, json!({})), ("GetNtp", 0, json!({}))];
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let time = replies
        .next()
        .ok_or_else(|| DriverError::Unsupported("camera time".into()))?
        .map_err(safe_error)?;
    let ntp = replies.next().and_then(Result::ok);
    let parsed = parse_time(&time, ntp.as_ref()).ok_or_else(|| DriverError::Unsupported("camera time".into()))?;
    Ok((parsed, time))
}

pub async fn time(http: &HttpApi) -> Result<CameraTime, DriverError> {
    Ok(read_time(http).await?.0)
}

/// `SetTime`'s parameter: the camera's own `Time` and `Dst` with the
/// patch's fields and `clock` (the clock is always written, as reolink_aio
/// does: the camera takes the local time it's given).
pub(crate) fn time_edit(reply: &Value, patch: &CameraTimePatch, clock: NaiveDateTime) -> Value {
    let mut t = reply["value"]["Time"].clone();
    let mut d = reply["value"]["Dst"].clone();
    if let Some(m) = patch.utc_offset_minutes {
        t["timeZone"] = json!(-i64::from(m) * 60);
    }
    if let Some(f) = patch.hour_format {
        t["hourFmt"] = json!(u8::from(f == HourFormat::H12));
    }
    if let Some(f) = patch.date_format {
        t["timeFmt"] = json!(date_format_str(f));
    }
    for (key, value) in [
        ("year", clock.year() as u32),
        ("mon", clock.month()),
        ("day", clock.day()),
        ("hour", clock.hour()),
        ("min", clock.minute()),
        ("sec", clock.second()),
    ] {
        t[key] = json!(value);
    }
    if let Some(dst) = &patch.dst {
        d["enable"] = json!(u8::from(dst.enabled));
        d["offset"] = json!(dst.offset_minutes / 60);
        for (prefix, m) in [("start", dst.start), ("end", dst.end)] {
            d[format!("{prefix}Mon")] = json!(m.month);
            d[format!("{prefix}Week")] = json!(m.week);
            d[format!("{prefix}Weekday")] = json!(m.weekday);
            d[format!("{prefix}Hour")] = json!(m.hour);
            d[format!("{prefix}Min")] = json!(m.minute);
            d[format!("{prefix}Sec")] = json!(0);
        }
    }
    let mut param = json!({ "Time": t });
    if d.is_object() {
        param["Dst"] = d;
    }
    param
}

/// Writes `patch` and sets the clock to `now`. The camera reads the clock's
/// fields in the zone it has *before* the write, then keeps that instant in
/// its new zone (the E1 Pro, 2026-10-17: a zone change sent with the new
/// zone's local time put its clock 4 h off). So the fields are `now` in the
/// camera's current zone.
pub async fn set_time(http: &HttpApi, patch: &CameraTimePatch, now: chrono::DateTime<chrono::Utc>) -> Result<CameraTime, DriverError> {
    // The read takes a moment (seconds on a busy E1 Pro): the clock moves on.
    let started = std::time::Instant::now();
    let (current, raw) = read_time(http).await?;
    current.check(patch)?;
    let elapsed = chrono::Duration::from_std(started.elapsed()).unwrap_or_default();
    let clock = current.local_at(now + elapsed);
    http.cmd("SetTime", 0, time_edit(&raw, patch, clock)).await.map_err(refused)?;
    info!("camera time written");
    let after = time(http).await?;
    if !after.shows(patch) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

// --------------------------------------------------------------- firmware

/// `GetDevInfo` and `GetAbility`'s `upgrade` (ver ≥ 2: the camera checks
/// online and takes uploads, as reolink_aio's `update`).
pub(crate) fn parse_firmware(dev: &Value, ability: &Value) -> Firmware {
    let d = &dev["DevInfo"];
    let s = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let update = Abilities::camera(ability).ver("upgrade") >= 2;
    let file_types = d["pakSuffix"]
        .as_str()
        .unwrap_or("pak")
        .split(',')
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()))
        .collect();
    Firmware {
        version: s(&d["firmVer"]),
        build_date: s(&d["buildDay"]).map(|b| b.trim_start_matches("build ").to_string()),
        hardware: s(&d["hardVer"]),
        model: s(&d["model"]),
        online_check: update,
        upload: update,
        file_types,
        last_check: None,
        installing: None,
    }
}

pub async fn firmware(http: &HttpApi, login: &str) -> Result<Firmware, DriverError> {
    let cmds = [
        ("GetDevInfo", 0, json!({})),
        ("GetAbility", 0, json!({ "User": { "userName": login } })),
    ];
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let mut next = || {
        replies
            .next()
            .unwrap_or(Err(crate::Error::Unsupported("missing reply".into())))
            .map(|r| r["value"].clone())
            .map_err(safe_error)
    };
    let (dev, ability) = (next()?, next()?);
    Ok(parse_firmware(&dev, &ability))
}

/// `CheckFirmware`: the camera asks Reolink's servers. `newFirmware` 0 is
/// none, 1 one; anything else is how the camera names it.
pub(crate) fn parse_check(value: &Value) -> (Option<bool>, Option<String>) {
    match &value["newFirmware"] {
        Value::Number(n) if n.as_i64() == Some(0) => (Some(false), None),
        Value::Number(n) if n.as_i64() == Some(1) => (Some(true), None),
        Value::String(s) if !s.is_empty() && s != "0" => (Some(true), Some(s.clone())),
        Value::Number(n) => (Some(true), Some(n.to_string())),
        _ => (None, None),
    }
}

pub async fn check_firmware(http: &HttpApi) -> Result<(Option<bool>, Option<String>), DriverError> {
    match http.cmd_within("CheckFirmware", 0, json!({}), Duration::from_secs(15)).await {
        Ok(value) => Ok(parse_check(&value)),
        // No answer from Reolink in time: the camera can't tell.
        Err(crate::Error::Http(_) | crate::Error::Timeout(_)) => Ok((None, None)),
        Err(e) => Err(safe_error(e)),
    }
}

/// reolink_aio's chunk size.
pub const CHUNK: usize = 40_960;

/// The upload's part names: `name&uuid&chunk&length`, for each chunk.
pub(crate) fn chunk_names(name: &str, upload_id: &str, len: usize) -> Vec<String> {
    (0..len.div_ceil(CHUNK)).map(|i| format!("{name}&{upload_id}&{i}&{len}")).collect()
}

/// Prepares the camera (keeping its settings), then sends the file in
/// chunks. The camera installs it and restarts by itself.
pub async fn install_firmware(http: &HttpApi, name: &str, file: Bytes) -> Result<(), DriverError> {
    http.cmd("UpgradePrepare", 0, json!({ "restoreCfg": 0, "fileName": name }))
        .await
        .map_err(refused)?;
    let upload_id = camstead_core::ids::new_id();
    let names = chunk_names(name, &upload_id, file.len());
    info!(file = name, bytes = file.len(), chunks = names.len(), "sending firmware");
    for (i, part) in names.iter().enumerate() {
        let start = i * CHUNK;
        let chunk = file.slice(start..(start + CHUNK).min(file.len()));
        http.upload_chunk(part, chunk).await.map_err(refused)?;
    }
    info!(file = name, "firmware sent; the camera installs it");
    Ok(())
}

// ------------------------------------------------------ restart and reset

/// `Reboot` over HTTPS (reolink_aio's `reboot` for a host).
pub async fn reboot(http: &HttpApi) -> Result<(), crate::Error> {
    http.cmd("Reboot", 0, json!({})).await.map(|_| ())
}

/// `Restore`: factory settings, users and password.
pub async fn factory_reset(http: &HttpApi) -> Result<(), DriverError> {
    http.cmd("Restore", 0, json!({})).await.map_err(refused)?;
    info!("camera reset to factory settings");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reset E1 Pro's GetUser (fw 3.1.0.4417, 2026-10-17).
    fn user_reply() -> Value {
        json!({"cmd":"GetUser","code":0,"initial":{"User":{"level":"guest"}},
               "range":{"User":{"level":["guest","admin"],"password":{"maxLen":31,"minLen":6},"userName":{"maxLen":31,"minLen":1}}},
               "value":{"User":[{"level":"admin","userName":"admin"},{"level":"guest","userName":"kid"}]}})
    }

    /// Its GetTime and GetNtp.
    fn time_reply() -> Value {
        json!({"cmd":"GetTime","code":0,
            "range":{"Dst":{"enable":"boolean","endHour":{"max":23,"min":0},"endMin":{"max":59,"min":0},"endMon":{"max":12,"min":1},"endSec":{"max":59,"min":0},"endWeek":{"max":5,"min":1},"endWeekday":{"max":6,"min":0},"offset":{"max":2,"min":1},"startHour":{"max":23,"min":0},"startMin":{"max":59,"min":0},"startMon":{"max":12,"min":1},"startSec":{"max":59,"min":0},"startWeek":{"max":5,"min":1},"startWeekday":{"max":6,"min":0}},
                     "Time":{"day":{"max":31,"min":1},"hour":{"max":23,"min":0},"hourFmt":{"max":1,"min":0},"min":{"max":59,"min":0},"mon":{"max":12,"min":1},"sec":{"max":59,"min":0},"timeFmt":["MM/DD/YYYY","YYYY/MM/DD","DD/MM/YYYY"],"timeZone":{"max":43200,"min":-46800},"year":{"max":2100,"min":1900}}},
            "value":{"Dst":{"enable":0,"endHour":2,"endMin":0,"endMon":10,"endSec":0,"endWeek":5,"endWeekday":0,"offset":1,"startHour":2,"startMin":0,"startMon":3,"startSec":0,"startWeek":2,"startWeekday":0},
                     "Time":{"day":17,"hour":13,"hourFmt":0,"isDst":0,"min":34,"mon":10,"sec":10,"timeFmt":"DD/MM/YYYY","timeZone":28800,"year":2026}}})
    }

    fn ntp_reply() -> Value {
        json!({"cmd":"GetNtp","code":0,"value":{"Ntp":{"enable":1,"interval":1440,"port":123,"server":"pool.ntp.org"}}})
    }

    #[test]
    fn reads_the_e1_pros_users_with_the_hubs_login_marked() {
        let u = parse_users(&user_reply(), "admin");
        assert_eq!(u.users.len(), 2);
        assert!(u.users[0].hub && u.users[0].level == UserLevel::Admin);
        assert!(!u.users[1].hub && u.users[1].level == UserLevel::Guest);
        assert_eq!(u.levels, vec![UserLevel::Admin, UserLevel::Guest]);
        assert_eq!(u.password_length, Bounds { min: 6, max: 31 });
        assert_eq!(u.name_length, Bounds { min: 1, max: 31 });
        // Nothing that looks like a password crosses into the API type.
        assert!(!serde_json::to_string(&u).unwrap().contains("password\":\""));
    }

    #[test]
    fn a_new_password_goes_as_new_password_first() {
        // The E1 Pro takes newPassword and refuses password (-4).
        let others = modify_user_params("kid", "n3w-pass", None);
        assert_eq!(others[0], json!({"User": {"userName": "kid", "newPassword": "n3w-pass"}}));
        assert_eq!(others.last().unwrap()["User"]["password"], "n3w-pass");
        // The login changing itself says its old one too, first.
        let own = modify_user_params("admin", "n3w-pass", Some(""));
        assert_eq!(own[0]["User"]["oldPassword"], "");
        assert_eq!(own.len(), 3);
    }

    #[test]
    fn reads_the_e1_pros_clock_and_zone() {
        let t = parse_time(&time_reply(), Some(&ntp_reply())).unwrap();
        // 28800 s west: UTC-8.
        assert_eq!(t.utc_offset_minutes, -480);
        assert_eq!(t.offsets, Bounds { min: -720, max: 780 });
        let dst = t.dst.unwrap();
        assert!(!dst.enabled);
        assert_eq!(dst.offset_minutes, 60);
        assert_eq!((dst.start.month, dst.start.week, dst.start.weekday, dst.start.hour), (3, 2, 0, 2));
        assert_eq!((dst.end.month, dst.end.week), (10, 5));
        assert_eq!(t.dst_offsets, vec![60, 120]);
        assert_eq!(t.hour_format, Some(HourFormat::H24));
        assert_eq!(t.date_format, Some(DateFormat::Dmy));
        assert_eq!(t.date_formats, vec![DateFormat::Mdy, DateFormat::Ymd, DateFormat::Dmy]);
        assert_eq!(t.local_time.to_string(), "2026-10-17 13:34:10");
        assert_eq!((t.dst_now, t.ntp), (Some(false), Some(true)));
    }

    #[test]
    fn a_time_write_edits_the_cameras_objects_and_sets_the_clock() {
        let t = parse_time(&time_reply(), None).unwrap();
        let (offset, dst) = camstead_core::admin::zone_rules(
            "America/New_York",
            chrono::DateTime::parse_from_rfc3339("2026-10-17T21:34:10Z").unwrap().into(),
        )
        .unwrap();
        let patch = CameraTimePatch {
            revision: t.revision.clone(),
            zone: None,
            utc_offset_minutes: Some(offset),
            dst,
            hour_format: Some(HourFormat::H12),
            date_format: Some(DateFormat::Mdy),
        };
        let clock = NaiveDate::from_ymd_opt(2026, 10, 17).unwrap().and_hms_opt(17, 34, 11).unwrap();
        let p = time_edit(&time_reply(), &patch, clock);
        assert_eq!(p["Time"]["timeZone"], 18000);
        assert_eq!(p["Time"]["hourFmt"], 1);
        assert_eq!(p["Time"]["timeFmt"], "MM/DD/YYYY");
        assert_eq!((p["Time"]["hour"].clone(), p["Time"]["sec"].clone()), (json!(17), json!(11)));
        assert_eq!(p["Dst"]["enable"], 1);
        assert_eq!((p["Dst"]["endMon"].clone(), p["Dst"]["endWeek"].clone()), (json!(11), json!(1)));
        assert_eq!(p["Dst"]["offset"], 1);
        // What the patch leaves out is sent back as it was.
        let none = CameraTimePatch {
            utc_offset_minutes: None,
            dst: None,
            hour_format: None,
            date_format: None,
            ..patch
        };
        let p = time_edit(&time_reply(), &none, clock);
        assert_eq!(p["Time"]["timeZone"], 28800);
        assert_eq!(p["Dst"], time_reply()["value"]["Dst"]);
    }

    #[test]
    fn firmware_comes_from_dev_info_and_the_upgrade_ability() {
        let dev = json!({"DevInfo":{"buildDay":"build 2412122130","firmVer":"v3.1.0.4417_2412122130","hardVer":"IPC_NT1NA45MP","model":"E1 Pro","pakSuffix":"pak,paks"}});
        let ability = json!({"Ability":{"upgrade":{"permit":1,"ver":2},"abilityChn":[{}]}});
        let f = parse_firmware(&dev, &ability);
        assert_eq!(f.version.as_deref(), Some("v3.1.0.4417_2412122130"));
        assert_eq!(f.build_date.as_deref(), Some("2412122130"));
        assert_eq!(f.hardware.as_deref(), Some("IPC_NT1NA45MP"));
        assert!(f.online_check && f.upload);
        assert_eq!(f.file_types, vec!["pak", "paks"]);
        let old = parse_firmware(&dev, &json!({"Ability":{"upgrade":{"permit":1,"ver":1}}}));
        assert!(!old.online_check && !old.upload);
        assert_eq!(parse_check(&json!({"newFirmware": 0})), (Some(false), None));
        assert_eq!(parse_check(&json!({"newFirmware": 1})), (Some(true), None));
        assert_eq!(
            parse_check(&json!({"newFirmware": "v3.1.0.5000"})),
            (Some(true), Some("v3.1.0.5000".into()))
        );
        assert_eq!(parse_check(&json!({})), (None, None));
    }

    #[test]
    fn firmware_goes_in_named_chunks() {
        let names = chunk_names("fw.pak", "u1", CHUNK * 2 + 1);
        assert_eq!(names, vec!["fw.pak&u1&0&81921", "fw.pak&u1&1&81921", "fw.pak&u1&2&81921"]);
        assert_eq!(chunk_names("fw.pak", "u1", CHUNK).len(), 1);
    }
}
