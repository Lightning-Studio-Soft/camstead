//! PTZ presets, guard and tracking, siren and light settings on a real
//! camera, through the driver's own code (`camstead_reolink::{ptz, siren,
//! light, settings}`). One request at a time. **Never a sound**: no siren,
//! no `AudioAlarmPlay`, and the siren's alarm switch is never turned on.
//!
//! ```text
//! CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example ptz_siren_light_probe -- <host> <private dir> [read|roundtrip|home <pan>]
//! ```
//!
//! - `read` (default): what the camera offers, through the driver; the raw
//!   configuration in `<private dir>/before.json` (a `private/` folder).
//! - `roundtrip`: saves the raw configuration and the PTZ position, then
//!   1. presets: saves the current position as a preset, turns away,
//!      renames it there, goes back to it and reads the position, deletes
//!      it;
//!   2. guard: changes its return time and puts it back (never saves a
//!      guard position or switches the guard on: that can't be undone, and
//!      an enabled guard turns the camera by itself);
//!   3. tracking (when `aiTrack` says so): on, read back, off;
//!   4. siren settings: the volume and one hour of motion's schedule,
//!      read back, put back (the alarm switch stays as it is);
//!   5. light settings: read only (written only with a floodlight);
//!   6. turns back to the starting pan and tilt;
//!
//!   then reads the raw configuration again (`after.json`) and checks it's
//!   the same.
//! - `home <pan> [<tilt>]`: turns, in small steps, to that motor position.
//!
//! `CAM_USER` is the login's user (default `admin`); an empty `CAM_PASS`
//! as admin is a reset camera's factory login.

use std::path::{Path, PathBuf};
use std::time::Duration;

use camstead_core::light::LightSettings;
use camstead_core::ptz::GuardPatch;
use camstead_core::settings::SettingPatch;
use camstead_core::siren::{SirenPatch, SirenSchedule};
use camstead_reolink::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT};
use camstead_reolink::http::HttpApi;
use camstead_reolink::{light, ptz, settings, siren};
use serde_json::{Map, Value, json};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const CH: u8 = 0;
/// A preset that goes back within this many motor steps is back.
const TOLERANCE: i64 = 12;

fn save(dir: &Path, name: &str, value: &Value) -> Res<()> {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_vec_pretty(value)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// The configuration the round trip must leave as it found it: each
/// command's value (no ranges), and the Baichuan replies the driver reads.
async fn raw(http: &HttpApi, bc: &BaichuanClient) -> Res<Value> {
    let ch = json!({ "channel": CH });
    let names = [
        "GetPtzPreset",
        "GetPtzGuard",
        "GetPtzPatrol",
        "GetAiCfg",
        "GetAudioAlarmV20",
        "GetAudioCfg",
        "GetWhiteLed",
    ];
    let cmds: Vec<(&str, u8, Value)> = names.iter().map(|n| (*n, 0, ch.clone())).collect();
    let mut out = Map::new();
    for (name, reply) in names.iter().zip(http.batch(&cmds).await?) {
        out.insert(
            (*name).to_string(),
            match reply {
                Ok(r) => r["value"].clone(),
                Err(e) => json!({ "error": e.to_string() }),
            },
        );
    }
    for (name, cmd) in [
        ("bc 190 PtzPreset", 190),
        ("bc 332 PtzGuard", 332),
        ("bc 264 AudioCfg", 264),
        ("bc 289 FloodlightTask", 289),
    ] {
        let reply = bc.request(cmd, Some(CH), "").await;
        out.insert(name.into(), reply.map_or_else(|e| json!({ "error": e.to_string() }), Value::String));
    }
    Ok(Value::Object(out))
}

/// The paths where `a` and `b` differ.
fn diff(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                diff(
                    &x.get(k).cloned().unwrap_or(Value::Null),
                    &y.get(k).cloned().unwrap_or(Value::Null),
                    &format!("{path}/{k}"),
                    out,
                );
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diff(p, q, &format!("{path}/{i}"), out);
            }
        }
        _ if a != b => out.push(format!("{path}: {a} -> {b}")),
        _ => {}
    }
}

/// Writes back every preset slot that differs from `saved` (a `raw`
/// reading), as it was there, and waits until the camera lists it so.
async fn restore_presets(http: &HttpApi, saved: &Value) -> Res<()> {
    let slots = |v: &Value| v["GetPtzPreset"]["PtzPreset"].as_array().cloned().unwrap_or_default();
    let want = slots(saved);
    let now = http.cmd("GetPtzPreset", 0, json!({ "channel": CH })).await?;
    let have = now["PtzPreset"].as_array().cloned().unwrap_or_default();
    for slot in &want {
        if have.iter().any(|s| s == slot) {
            continue;
        }
        println!("  slot {} back to {slot}", slot["id"]);
        http.cmd("SetPtzPreset", 0, json!({ "PtzPreset": slot })).await?;
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let read = http.cmd("GetPtzPreset", 0, json!({ "channel": CH })).await?;
            if read["PtzPreset"].as_array().is_some_and(|a| a.contains(slot)) {
                break;
            }
        }
    }
    Ok(())
}

/// The position once the motors stop (two equal readings 400 ms apart).
async fn settled(bc: &BaichuanClient) -> Res<(i64, i64)> {
    let mut last = bc.ptz_position(CH).await?;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let now = bc.ptz_position(CH).await?;
        if now == last {
            return Ok(now);
        }
        last = now;
    }
    Err("the camera kept turning".into())
}

/// Turns `op` (`Left`, `Up`…) at `speed` for `ms`, then stops.
async fn pulse(bc: &BaichuanClient, op: &str, speed: u8, ms: u64) -> Res<()> {
    bc.ptz(CH, op, Some(speed)).await?;
    tokio::time::sleep(Duration::from_millis(ms)).await;
    // A stop must land: try it again if the camera was busy.
    for attempt in 0..3 {
        match bc.ptz(CH, "Stop", None).await {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 2 => {
                println!("    stop failed ({e}); again");
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// At most this many pulses per axis.
const HOME_PULSES: u32 = 80;

/// Short pulses toward `target`, one axis at a time, until it's exactly
/// there or [`HOME_PULSES`] were sent. Left lowers the pan (seen on the
/// E1 Pro); which of up and down lowers the tilt is learnt from the first
/// pulse. At speed 1 a 20 ms pulse moved the E1 Pro 18-88 steps, unevenly.
async fn home(bc: &BaichuanClient, target: (i64, i64)) -> Res<(i64, i64)> {
    let mut at = settled(bc).await?;
    println!("  at {at:?}, going to {target:?}");
    for axis in [0usize, 1] {
        let get = |p: (i64, i64)| if axis == 0 { p.0 } else { p.1 };
        let want = get(target);
        // The op that lowers the value, and the one that raises it.
        let mut ops: Option<(&str, &str)> = (axis == 0).then_some(("Left", "Right"));
        for _ in 0..HOME_PULSES {
            let off = get(at) - want;
            if off == 0 {
                break;
            }
            let op = match ops {
                Some((lower, raise)) => {
                    if off > 0 {
                        lower
                    } else {
                        raise
                    }
                }
                None => "Down",
            };
            let ms = match off.abs() {
                0..=60 => 5,
                61..=200 => 20,
                _ => 60,
            };
            pulse(bc, op, 1, ms).await?;
            let now = settled(bc).await?;
            let moved = get(now) - get(at);
            println!("    {op} {ms} ms: {at:?} -> {now:?} ({moved:+})");
            if ops.is_none() && moved != 0 {
                ops = Some(if moved < 0 { ("Down", "Up") } else { ("Up", "Down") });
            }
            at = now;
        }
    }
    Ok(at)
}

fn describe_light(l: &LightSettings) -> String {
    format!(
        "mode {:?} of {:?}, brightness {:?}, schedule {:?}, triggers {:?}, duration {:?}",
        l.mode,
        l.modes,
        l.brightness.map(|b| b.value),
        l.schedule.as_ref().map(|w| format!("{}-{}", w.start, w.end)),
        l.triggers
            .iter()
            .map(|t| format!("{}={}", t.kind.as_str(), t.on))
            .collect::<Vec<_>>(),
        l.duration.map(|d| (d.value, d.min, d.max)),
    )
}

async fn report(http: &HttpApi, bc: &BaichuanClient) -> Res<()> {
    let ability = http
        .cmd("GetAbility", 0, json!({ "User": { "userName": http.username() } }))
        .await?;
    let chn = &ability["Ability"]["abilityChn"][0];
    let ver = |k: &str| {
        chn[k]["ver"]
            .as_u64()
            .or_else(|| ability["Ability"][k]["ver"].as_u64())
            .unwrap_or(0)
    };
    println!("abilities:");
    for k in [
        "ptzCtrl",
        "ptzType",
        "ptzPreset",
        "ptzPatrol",
        "ptzTattern",
        "aiTrack",
        "supportPtzCalibration",
        "supportPtzCheck",
        "supportGuardPointImage",
        "alarmAudio",
        "supportAudioAlarm",
        "supportAudioAlarmEnable",
        "supportAudioAlarmSchedule",
        "floodLight",
        "supportFLswitch",
        "supportFLSchedule",
        "supportFLKeepOn",
        "supportFLIntelligent",
    ] {
        println!("  {k}: {}", ver(k));
    }
    println!("position: {:?}", bc.ptz_position(CH).await?);
    match ptz::presets(http, CH).await {
        Ok(p) => println!(
            "presets: {} of {} (names up to {} bytes): {:?}",
            p.presets.len(),
            p.max_presets,
            p.max_name_length,
            p.presets
        ),
        Err(e) => println!("presets: {e}"),
    }
    match ptz::guard(http, CH).await {
        Ok(g) => println!(
            "guard: enabled {}, set {}, returns after {} s ({}-{})",
            g.enabled, g.set, g.return_after.value, g.return_after.min, g.return_after.max
        ),
        Err(e) => println!("guard: {e}"),
    }
    match ptz::patrol(http, CH).await {
        Ok(p) => println!(
            "patrol reply (ability says {}): running {}, stops {:?}",
            ver("ptzPatrol"),
            p.running,
            p.stops
        ),
        Err(e) => println!("patrol: {e}"),
    }
    match settings::get(http, CH, "tracking").await {
        Ok(s) => println!(
            "tracking section: {:?}",
            s.fields.iter().map(|f| (&f.id, &f.value)).collect::<Vec<_>>()
        ),
        Err(e) => println!("tracking: {e}"),
    }
    match siren::get(http, CH).await {
        Ok(s) => println!(
            "siren: alarm {:?}, volume {:?}, schedule {:?}",
            s.enabled,
            s.volume.map(|v| (v.value, v.min, v.max)),
            s.schedule
                .iter()
                .map(|x| format!("{} {}/168 h", x.kind.as_str(), x.hours.bytes().filter(|b| *b == b'1').count()))
                .collect::<Vec<_>>()
        ),
        Err(e) => println!("siren: {e}"),
    }
    match light::get(http, Some(bc), CH, http.username()).await {
        Ok(l) => println!(
            "light (floodLight {}, supportFLswitch {}: placeholders when 0): {}",
            ver("floodLight"),
            ver("supportFLswitch"),
            describe_light(&l)
        ),
        Err(e) => println!("light: {e}"),
    }
    Ok(())
}

async fn roundtrip(http: &HttpApi, bc: &BaichuanClient, dir: &Path) -> Res<bool> {
    let before = raw(http, bc).await?;
    save(dir, "before.json", &before)?;
    let start = settled(bc).await?;
    println!("start position: {start:?}");
    let mut ok = true;

    // 1. Presets.
    println!("presets:");
    let near = |p: (i64, i64)| ((p.0 - start.0).abs(), (p.1 - start.1).abs());
    let saved = ptz::save_preset(http, CH, "Camstead QA").await?;
    println!("  saved {:?} at {:?}", saved, settled(bc).await?);
    pulse(bc, "Right", 16, 1000).await?;
    println!("  turned right to {:?}", settled(bc).await?);
    // Renaming turns back to the preset first (SetPtzPreset saves the
    // position it's at).
    let renamed = ptz::rename_preset(http, Some(bc), CH, saved.id, "Camstead QA 2").await?;
    let at_rename = settled(bc).await?;
    println!(
        "  renamed {renamed:?}, the camera at {at_rename:?} ({:?} from where it was saved)",
        near(at_rename)
    );
    pulse(bc, "Right", 16, 1000).await?;
    println!("  turned right to {:?}", settled(bc).await?);
    bc.ptz_preset(CH, saved.id).await?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let back = settled(bc).await?;
    let off = near(back);
    let kept = off.0 <= TOLERANCE && off.1 <= TOLERANCE;
    println!(
        "  went to the preset: {back:?}, {off:?} from where it was saved ({})",
        if kept { "back" } else { "NOT back" }
    );
    ok &= kept;
    let listed = ptz::presets(http, CH).await?;
    println!("  listed: {:?}", listed.presets);
    ptz::delete_preset(http, CH, saved.id).await?;
    println!("  deleted; listed: {:?}", ptz::presets(http, CH).await?.presets);
    // The E1 Pro names a deleted slot pos<id+1> again; anything else goes back.
    restore_presets(http, &before).await?;

    // 2. Guard: its return time only.
    println!("guard:");
    let g = ptz::guard(http, CH).await?;
    let other = if g.return_after.value + 10 <= g.return_after.max {
        g.return_after.value + 10
    } else {
        g.return_after.value - 10
    };
    let patch = |g: &camstead_core::ptz::PtzGuard, secs| GuardPatch {
        revision: g.revision.clone(),
        enabled: None,
        return_after: Some(secs),
        set_here: false,
    };
    let changed = ptz::set_guard(http, CH, &patch(&g, other)).await?;
    println!(
        "  return time {} -> {} (read back; enabled {}, set {})",
        g.return_after.value, changed.return_after.value, changed.enabled, changed.set
    );
    ok &= changed.return_after.value == other && changed.set == g.set && changed.enabled == g.enabled;
    let restored = ptz::set_guard(http, CH, &patch(&changed, g.return_after.value)).await?;
    println!("  put back: {} s", restored.return_after.value);
    ok &= restored == g;

    // 3. Tracking, when the camera has it.
    let ability = http
        .cmd("GetAbility", 0, json!({ "User": { "userName": http.username() } }))
        .await?;
    if ability["Ability"]["abilityChn"][0]["aiTrack"]["ver"].as_u64().unwrap_or(0) > 0 {
        println!("tracking:");
        let set = |value: bool| SettingPatch {
            field: "autoTracking".into(),
            value: json!(value),
            expected: json!(!value),
        };
        let current = settings::get(http, CH, "tracking").await?;
        let was = current.fields.iter().find(|f| f.id == "autoTracking").map(|f| f.value.clone());
        println!("  auto tracking: {was:?}");
        if was == Some(json!(false)) {
            let on = settings::set(http, CH, "tracking", &set(true)).await?;
            let read = on.fields.iter().find(|f| f.id == "autoTracking").map(|f| f.value.clone());
            println!("  on, read back: {read:?}");
            let off = settings::set(http, CH, "tracking", &set(false)).await?;
            let read2 = off.fields.iter().find(|f| f.id == "autoTracking").map(|f| f.value.clone());
            println!("  off, read back: {read2:?}");
            ok &= read == Some(json!(true)) && read2 == Some(json!(false));
        }
    } else {
        println!("tracking: not in the abilities; skipped");
    }
    if ability["Ability"]["abilityChn"][0]["ptzPatrol"]["ver"].as_u64().unwrap_or(0) == 0 {
        println!("patrol: ptzPatrol ver 0; skipped (its GetPtzPatrol reply is a placeholder)");
    }

    // 4. Siren settings: volume and one hour of motion's schedule. The
    // alarm switch stays as it is; nothing plays.
    println!("siren settings:");
    let s = siren::get(http, CH).await?;
    let volume = s.volume.ok_or("no volume")?;
    let motion = s
        .schedule
        .iter()
        .find(|x| x.kind == camstead_core::api::Detection::Motion)
        .ok_or("no motion schedule")?
        .clone();
    let flipped: String = motion
        .hours
        .char_indices()
        .map(|(i, c)| if i == 3 { if c == '1' { '0' } else { '1' } } else { c })
        .collect();
    let new_volume = if volume.value - 5 >= volume.min {
        volume.value - 5
    } else {
        volume.value + 5
    };
    let changed = siren::set(
        http,
        CH,
        &SirenPatch {
            revision: s.revision.clone(),
            enabled: None,
            volume: Some(new_volume),
            schedule: Some(vec![SirenSchedule {
                kind: motion.kind,
                hours: flipped.clone(),
            }]),
            plays: None,
        },
    )
    .await?;
    let read_hours = changed.schedule.iter().find(|x| x.kind == motion.kind).map(|x| x.hours.clone());
    println!(
        "  volume {} -> {} and Sunday 03:00 for motion {} -> {} (read back; alarm still {:?})",
        volume.value,
        changed.volume.map_or(-1, |v| v.value),
        &motion.hours[3..4],
        read_hours.as_deref().map_or("?", |h| &h[3..4]),
        changed.enabled
    );
    ok &= changed.volume.map(|v| v.value) == Some(new_volume)
        && read_hours.as_deref() == Some(flipped.as_str())
        && changed.enabled == s.enabled;
    let restored = siren::set(
        http,
        CH,
        &SirenPatch {
            revision: changed.revision.clone(),
            enabled: None,
            volume: Some(volume.value),
            schedule: Some(vec![motion.clone()]),
            plays: None,
        },
    )
    .await?;
    println!("  put back: volume {:?}", restored.volume.map(|v| v.value));
    ok &= restored == s;

    // 5. Light: read only.
    match light::get(http, Some(bc), CH, http.username()).await {
        Ok(l) => println!("light (read only): {}", describe_light(&l)),
        Err(e) => println!("light: {e}"),
    }

    // 6. Back where it started.
    println!("position:");
    let end = home(bc, start).await?;
    println!("  end position: {end:?} (start {start:?})");

    let after = raw(http, bc).await?;
    save(dir, "after.json", &after)?;
    let mut changes = vec![];
    diff(&before, &after, "", &mut changes);
    if changes.is_empty() {
        println!("configuration: after.json is exactly before.json");
    } else {
        ok = false;
        println!("configuration: {} differences", changes.len());
        for c in changes {
            println!("  {c}");
        }
    }
    Ok(ok && end == start)
}

#[tokio::main]
async fn main() -> Res<()> {
    let mut args = std::env::args().skip(1);
    let host = args.next().ok_or("host")?;
    let dir = PathBuf::from(args.next().ok_or("private dir")?);
    if !dir.components().any(|c| c.as_os_str() == "private") {
        return Err("the folder must be a private/ one".into());
    }
    std::fs::create_dir_all(&dir)?;
    let mode = args.next().unwrap_or_else(|| "read".into());
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS").unwrap_or_default(),
    };
    let http = HttpApi::new(&host, 443, creds.clone())?;
    let bc = BaichuanClient::connect(&host, DEFAULT_PORT, &creds).await?;
    let result = match mode.as_str() {
        "read" => {
            save(&dir, "before.json", &raw(&http, &bc).await?)?;
            report(&http, &bc).await.map(|()| true)
        }
        "roundtrip" => {
            report(&http, &bc).await?;
            roundtrip(&http, &bc, &dir).await
        }
        // Presets back to a saved reading (`undo original.json`).
        "undo" => {
            let file = dir.join(args.next().ok_or("a saved reading")?);
            let saved: Value = serde_json::from_slice(&std::fs::read(file)?)?;
            restore_presets(&http, &saved).await?;
            let mut changes = vec![];
            diff(
                &saved["GetPtzPreset"],
                &raw(&http, &bc).await?["GetPtzPreset"],
                "/GetPtzPreset",
                &mut changes,
            );
            println!(
                "presets: {}",
                if changes.is_empty() {
                    "as saved".to_string()
                } else {
                    changes.join("; ")
                }
            );
            Ok(changes.is_empty())
        }
        "home" => {
            let pan: i64 = args.next().ok_or("pan")?.parse()?;
            let now = bc.ptz_position(CH).await?;
            let tilt: i64 = args.next().map_or(Ok(now.1), |t| t.parse())?;
            let end = home(&bc, (pan, tilt)).await?;
            println!("end position: {end:?}");
            Ok(end == (pan, tilt))
        }
        other => Err(format!("unknown mode {other}").into()),
    };
    http.logout().await;
    let ok = result?;
    println!("{}", if ok { "PASS" } else { "FAIL" });
    if !ok {
        std::process::exit(1);
    }
    Ok(())
}
