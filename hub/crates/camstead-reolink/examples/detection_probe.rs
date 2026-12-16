//! Detection settings and privacy masks on a real camera, through the
//! driver's own code (`camstead_reolink::detection`). One request at a time;
//! never a siren.
//!
//! ```text
//! CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example detection_probe -- <host> <private dir> [--roundtrip] [--only motion,person,pet,masks] [--zone-check [--stimulus pan|daynight]]
//! ```
//!
//! - Always: prints what the camera offers and saves the raw configuration
//!   (`before.json`) in `<private dir>`, which must be a `private/` folder.
//! - `--roundtrip`: changes each setting it offers (one at a time), reads it
//!   back, puts it back the way it was, then reads the raw configuration
//!   again (`after.json`) and checks it's exactly what it was before.
//! - `--zone-check`: motion with a zone that leaves out the whole picture,
//!   then with the camera's own zone, each while something changes the
//!   picture: the camera pans right and back (Baichuan; `pan`), or its day
//!   and night setting goes to black and white and back (`daynight`). The
//!   first should see no motion, the second should. Zone and setting are
//!   put back.
//!
//! `CAM_USER` is the login's user (default `admin`); an empty `CAM_PASS`
//! as admin is a reset camera's factory login.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::api::Detection;
use camstead_core::detection::{DetectionPatch, DetectionSettings, DetectionType, MaskArea, PrivacyMasksPatch, TargetSize};
use camstead_reolink::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT, Push};
use camstead_reolink::detection;
use camstead_reolink::http::HttpApi;
use serde_json::{Map, Value, json};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn empty(t: &DetectionType) -> DetectionPatch {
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

/// The raw configuration the round trip must leave as it found it.
async fn raw(http: &HttpApi) -> Res<Value> {
    let ch = json!({ "channel": 0 });
    let cmds = vec![
        ("GetMdAlarm", 0, ch.clone()),
        ("GetAiCfg", 0, ch.clone()),
        ("GetAiAlarm", 0, json!({ "channel": 0, "ai_type": "people" })),
        ("GetAiAlarm", 0, json!({ "channel": 0, "ai_type": "vehicle" })),
        ("GetAiAlarm", 0, json!({ "channel": 0, "ai_type": "dog_cat" })),
        ("GetMask", 0, ch.clone()),
        // The zone check's day and night switch.
        ("GetIsp", 0, ch),
    ];
    let names = [
        "GetMdAlarm",
        "GetAiCfg",
        "GetAiAlarm people",
        "GetAiAlarm vehicle",
        "GetAiAlarm dog_cat",
        "GetMask",
        "GetIsp",
    ];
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
    Ok(Value::Object(out))
}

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

fn describe(s: &DetectionSettings) {
    for t in &s.types {
        let mut parts = vec![];
        parts.push(match t.enabled {
            Some(on) => format!("switch {}", if on { "on" } else { "off" }),
            None => "always on".into(),
        });
        if let Some(l) = t.sensitivity {
            parts.push(format!("sensitivity {} ({}-{})", l.value, l.min, l.max));
        }
        if let Some(l) = t.delay {
            parts.push(format!("delay {} s ({}-{})", l.value, l.min, l.max));
        }
        if let Some(z) = &t.zone {
            let on = z.cells.bytes().filter(|b| *b == b'1').count();
            parts.push(format!("zone {}x{} ({on} of {} cells)", z.cols, z.rows, z.cells.len()));
        }
        if let Some(s) = t.target_size {
            parts.push(format!(
                "target size {}-{} % wide, {}-{} % high",
                s.min_width, s.max_width, s.min_height, s.max_height
            ));
        }
        if !t.periods.is_empty() {
            let p: Vec<_> = t
                .periods
                .iter()
                .map(|p| format!("{}-{} {}{}", p.start, p.end, p.sensitivity, if p.enabled { "" } else { " (off)" }))
                .collect();
            parts.push(format!("periods [{}]", p.join(", ")));
        }
        println!("  {}: {}", t.kind.as_str(), parts.join("; "));
    }
}

/// The change a round trip makes to one setting of `t`, if it has it.
fn change(setting: &str, t: &DetectionType) -> Option<DetectionPatch> {
    let nudge = |v: i64, min: i64, max: i64| if v < max { v + 1 } else { (v - 1).max(min) };
    let base = empty(t);
    Some(match setting {
        "enabled" => DetectionPatch {
            enabled: Some(!t.enabled?),
            ..base
        },
        "sensitivity" => {
            let l = t.sensitivity?;
            DetectionPatch {
                sensitivity: Some(nudge(l.value, l.min, l.max)),
                ..base
            }
        }
        "delay" => {
            let l = t.delay?;
            DetectionPatch {
                delay: Some(nudge(l.value, l.min, l.max)),
                ..base
            }
        }
        "zone" => {
            let z = t.zone.as_ref()?;
            // The top row the other way round.
            let cols = usize::from(z.cols);
            let flipped: String = z.cells[..cols].chars().map(|c| if c == '1' { '0' } else { '1' }).collect();
            DetectionPatch {
                zone: Some(format!("{flipped}{}", &z.cells[cols..])),
                ..base
            }
        }
        "targetSize" => {
            let s = t.target_size?;
            DetectionPatch {
                target_size: Some(TargetSize {
                    min_width: if s.min_width >= 10 { 0 } else { 10 },
                    max_height: if s.max_height == 100 { 90 } else { 100 },
                    ..s
                }),
                ..base
            }
        }
        "periods" => {
            let mut periods = t.periods.clone();
            let l = t.sensitivity?;
            let first = periods.first_mut()?;
            first.enabled = !first.enabled;
            first.sensitivity = nudge(first.sensitivity, l.min, l.max);
            // A start half an hour later (still before its end).
            if first.start == "00:00" {
                first.start = "00:30".into();
            } else {
                first.start = "00:00".into();
            }
            DetectionPatch {
                periods: Some(periods),
                ..base
            }
        }
        _ => return None,
    })
}

/// The patch that puts `setting` back to how it was in `original`.
fn restore(setting: &str, original: &DetectionType, now: &DetectionType) -> DetectionPatch {
    let base = empty(now);
    match setting {
        "enabled" => DetectionPatch {
            enabled: original.enabled,
            ..base
        },
        "sensitivity" => DetectionPatch {
            sensitivity: original.sensitivity.map(|l| l.value),
            ..base
        },
        "delay" => DetectionPatch {
            delay: original.delay.map(|l| l.value),
            ..base
        },
        "zone" => DetectionPatch {
            zone: original.zone.as_ref().map(|z| z.cells.clone()),
            ..base
        },
        "targetSize" => DetectionPatch {
            target_size: original.target_size,
            ..base
        },
        _ => DetectionPatch {
            periods: Some(original.periods.clone()),
            ..base
        },
    }
}

fn summary(setting: &str, t: &DetectionType) -> String {
    match setting {
        "enabled" => format!("{:?}", t.enabled),
        "sensitivity" => format!("{:?}", t.sensitivity.map(|l| l.value)),
        "delay" => format!("{:?}", t.delay.map(|l| l.value)),
        "zone" => t
            .zone
            .as_ref()
            .map_or("-".into(), |z| format!("top row {}", &z.cells[..usize::from(z.cols)])),
        "targetSize" => format!("{:?}", t.target_size),
        _ => t
            .periods
            .first()
            .map_or("-".into(), |p| format!("{} {}-{} {}", p.enabled, p.start, p.end, p.sensitivity)),
    }
}

async fn roundtrip(http: &HttpApi, kinds: &[Detection]) -> Res<u32> {
    let mut failures = 0;
    for kind in kinds {
        for setting in ["enabled", "sensitivity", "delay", "zone", "targetSize", "periods"] {
            let before = detection::get(http, 0).await?;
            let Some(original) = before.get(*kind).cloned() else { break };
            let Some(patch) = change(setting, &original) else { continue };
            let changed = detection::set(http, 0, &patch).await;
            // Read whatever happened, then put it back regardless.
            let now = detection::get(http, 0).await?;
            let now = now.get(*kind).ok_or("the kind disappeared")?.clone();
            let shown = now.shows(&patch);
            let back = detection::set(http, 0, &restore(setting, &original, &now)).await?;
            let back = back.get(*kind).ok_or("the kind disappeared")?;
            let restored = back.clone().sealed() == original.clone().sealed();
            let ok = changed.is_ok() && shown && restored;
            failures += u32::from(!ok);
            println!(
                "  {} {setting}: {} -> {} -> {}  {}{}",
                kind.as_str(),
                summary(setting, &original),
                summary(setting, &now),
                summary(setting, back),
                if ok { "ok" } else { "FAILED" },
                changed.err().map(|e| format!(" ({e})")).unwrap_or_default()
            );
        }
    }
    Ok(failures)
}

async fn masks_roundtrip(http: &HttpApi, bc: &BaichuanClient, dir: &Path) -> Res<u32> {
    let original = detection::masks(http, 0).await?;
    let mut areas = original.areas.clone();
    if areas.len() >= usize::from(original.max_areas) {
        println!("  masks: every area is used; skipped");
        return Ok(0);
    }
    // The top-left corner, a fifth of the picture each way.
    areas.push(MaskArea {
        x: 0.05,
        y: 0.05,
        width: 0.2,
        height: 0.2,
    });
    let patch = PrivacyMasksPatch {
        revision: original.revision.clone(),
        enabled: true,
        areas,
    };
    let changed = detection::set_masks(http, 0, &patch).await;
    let now = detection::masks(http, 0).await?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    if let Ok(jpeg) = bc.snapshot(0, false).await {
        std::fs::write(dir.join("mask-on.jpg"), &jpeg)?;
    }
    let back = detection::set_masks(
        http,
        0,
        &PrivacyMasksPatch {
            revision: now.revision.clone(),
            enabled: original.enabled,
            areas: original.areas.clone(),
        },
    )
    .await?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    if let Ok(jpeg) = bc.snapshot(0, false).await {
        std::fs::write(dir.join("mask-off.jpg"), &jpeg)?;
    }
    let ok = changed.is_ok() && now.enabled && now.areas.len() == patch.areas.len() && back == original;
    println!(
        "  masks: {} area(s) {} -> {} area(s) {} -> {} area(s) {}  {}{}",
        original.areas.len(),
        if original.enabled { "on" } else { "off" },
        now.areas.len(),
        if now.enabled { "on" } else { "off" },
        back.areas.len(),
        if back.enabled { "on" } else { "off" },
        if ok { "ok" } else { "FAILED" },
        changed.err().map(|e| format!(" ({e})")).unwrap_or_default()
    );
    Ok(u32::from(!ok))
}

/// Pans right and back while watching for motion (Baichuan pushes and
/// `GetMdState`, one request at a time): whether any was seen.
async fn pan_and_watch(http: &HttpApi, bc: &BaichuanClient, seen: &Arc<Mutex<BTreeSet<Detection>>>) -> Res<bool> {
    async fn moving(http: &HttpApi) -> Res<bool> {
        let state = http.cmd("GetMdState", 0, json!({ "channel": 0 })).await?;
        Ok(state["state"].as_i64() == Some(1))
    }
    seen.lock().unwrap().clear();
    bc.ptz(0, "Right", Some(16)).await?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    bc.ptz(0, "Stop", None).await?;
    let mut flagged = moving(http).await?;
    bc.ptz(0, "Left", Some(16)).await?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    bc.ptz(0, "Stop", None).await?;
    for _ in 0..5 {
        flagged |= moving(http).await?;
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
    Ok(flagged || seen.lock().unwrap().contains(&Detection::Motion))
}

/// The camera's day and night switch to black and white and back (the
/// picture changes all over), watching for motion; the setting is put
/// back as it was.
async fn daynight_and_watch(http: &HttpApi, seen: &Arc<Mutex<BTreeSet<Detection>>>) -> Res<bool> {
    use camstead_core::settings::SettingPatch;
    use camstead_reolink::settings;
    async fn moving(http: &HttpApi) -> Res<bool> {
        let state = http.cmd("GetMdState", 0, json!({ "channel": 0 })).await?;
        Ok(state["state"].as_i64() == Some(1))
    }
    let display = settings::get(http, 0, "display").await?;
    let field = display
        .fields
        .iter()
        .find(|f| f.id == "dayNight" && f.writable)
        .ok_or("no day and night setting")?
        .clone();
    let other = if field.value == "Black&White" {
        json!("Color")
    } else {
        json!("Black&White")
    };
    seen.lock().unwrap().clear();
    let switched = settings::set(
        http,
        0,
        "display",
        &SettingPatch {
            field: field.id.clone(),
            value: other.clone(),
            expected: field.value.clone(),
        },
    )
    .await;
    let mut flagged = false;
    for _ in 0..4 {
        tokio::time::sleep(Duration::from_millis(800)).await;
        flagged |= moving(http).await?;
    }
    let now = settings::get(http, 0, "display").await?;
    let current = now.fields.iter().find(|f| f.id == field.id).map(|f| f.value.clone());
    settings::set(
        http,
        0,
        "display",
        &SettingPatch {
            field: field.id.clone(),
            value: field.value.clone(),
            expected: current.unwrap_or(other),
        },
    )
    .await?;
    for _ in 0..4 {
        tokio::time::sleep(Duration::from_millis(800)).await;
        flagged |= moving(http).await?;
    }
    switched?;
    Ok(flagged || seen.lock().unwrap().contains(&Detection::Motion))
}

async fn stimulate(stimulus: &str, http: &HttpApi, bc: &BaichuanClient, seen: &Arc<Mutex<BTreeSet<Detection>>>) -> Res<bool> {
    match stimulus {
        "daynight" => daynight_and_watch(http, seen).await,
        _ => pan_and_watch(http, bc, seen).await,
    }
}

async fn zone_check(http: &HttpApi, bc: &BaichuanClient, stimulus: &str) -> Res<u32> {
    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    let mut rx = bc.subscribe().await?;
    let sink = Arc::clone(&seen);
    let listener = tokio::spawn(async move {
        while let Ok(push) = rx.recv().await {
            match push {
                Push::Alarm(states) => {
                    for s in states.into_iter().filter(|s| s.channel == 0) {
                        sink.lock().unwrap().extend(s.active);
                    }
                }
                Push::Disconnected => break,
                _ => {}
            }
        }
    });
    let start = bc.ptz_position(0).await.ok();
    let settings = detection::get(http, 0).await?;
    let motion = settings.get(Detection::Motion).ok_or("no motion settings")?.clone();
    let zone = motion.zone.clone().ok_or("no motion zone")?;
    let nothing = "0".repeat(zone.cells.len());
    detection::set(
        http,
        0,
        &DetectionPatch {
            zone: Some(nothing),
            ..empty(&motion)
        },
    )
    .await?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let with_nothing = stimulate(stimulus, http, bc, &seen).await;
    // Back to the camera's zone whatever the check found.
    let now = detection::get(http, 0).await?;
    let now = now.get(Detection::Motion).ok_or("no motion settings")?;
    let back = detection::set(
        http,
        0,
        &DetectionPatch {
            zone: Some(zone.cells.clone()),
            ..empty(now)
        },
    )
    .await?;
    let restored = back.get(Detection::Motion).is_some_and(|t| t.zone.as_ref() == Some(&zone));
    tokio::time::sleep(Duration::from_secs(3)).await;
    let with_zone = stimulate(stimulus, http, bc, &seen).await?;
    let with_nothing = with_nothing?;
    let end = bc.ptz_position(0).await.ok();
    listener.abort();
    let ok = !with_nothing && with_zone && restored;
    println!(
        "  zone check ({stimulus}): motion with no zone: {with_nothing}; with the camera's zone ({} of {} cells): {with_zone}; zone restored: {restored}  {}",
        zone.cells.bytes().filter(|b| *b == b'1').count(),
        zone.cells.len(),
        if ok { "ok" } else { "FAILED" }
    );
    println!("  pan/tilt position before {start:?}, after {end:?}");
    Ok(u32::from(!ok))
}

#[tokio::main]
async fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let host = args.first().ok_or("usage: detection_probe <host> <private dir> [options]")?.clone();
    let dir = PathBuf::from(args.get(1).ok_or("give a private/ folder for the raw configuration")?);
    if !dir.components().any(|part| part.as_os_str() == "private") {
        return Err("raw camera settings must be saved under private/".into());
    }
    std::fs::create_dir_all(&dir)?;
    let only: Option<Vec<String>> = args
        .iter()
        .position(|a| a == "--only")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.split(',').map(str::to_string).collect());
    let wanted = |name: &str| only.as_ref().is_none_or(|o| o.iter().any(|x| x == name));
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS")?,
    };
    let http = HttpApi::new(&host, 443, creds.clone())?;

    let before = raw(&http).await?;
    save(&dir, "before.json", &before)?;
    let settings = detection::get(&http, 0).await?;
    println!("detection settings ({} kinds):", settings.types.len());
    describe(&settings);
    match detection::masks(&http, 0).await {
        Ok(m) => println!(
            "privacy masks: {} ({} of {} areas)",
            if m.enabled { "on" } else { "off" },
            m.areas.len(),
            m.max_areas
        ),
        Err(e) => println!("privacy masks: {e}"),
    }

    let mut failures = 0;
    let needs_bc = args.iter().any(|a| a == "--zone-check") || (args.iter().any(|a| a == "--roundtrip") && wanted("masks"));
    let bc = if needs_bc {
        Some(BaichuanClient::connect(&host, DEFAULT_PORT, &creds).await?)
    } else {
        None
    };
    if args.iter().any(|a| a == "--roundtrip") {
        println!("round trip:");
        let kinds: Vec<Detection> = settings.types.iter().map(|t| t.kind).filter(|k| wanted(k.as_str())).collect();
        failures += roundtrip(&http, &kinds).await?;
        if let Some(bc) = &bc
            && wanted("masks")
        {
            failures += masks_roundtrip(&http, bc, &dir).await?;
        }
        let after = raw(&http).await?;
        save(&dir, "after.json", &after)?;
        if after == before {
            println!("raw configuration after the round trip: identical to before");
        } else {
            failures += 1;
            for (key, value) in after.as_object().into_iter().flatten() {
                if before.get(key) != Some(value) {
                    println!("raw configuration after the round trip: {key} DIFFERS");
                }
            }
        }
    }
    if let Some(bc) = &bc
        && args.iter().any(|a| a == "--zone-check")
    {
        println!("zone check:");
        let stimulus = args
            .iter()
            .position(|a| a == "--stimulus")
            .and_then(|i| args.get(i + 1))
            .map_or("pan", String::as_str);
        failures += zone_check(&http, bc, stimulus).await?;
        let after = raw(&http).await?;
        save(&dir, "after-zone-check.json", &after)?;
        println!(
            "raw configuration after the zone check: {}",
            if after == before { "identical to before" } else { "DIFFERS" }
        );
        failures += u32::from(after != before);
    }
    http.logout().await;
    if failures > 0 {
        return Err(format!("{failures} check(s) failed").into());
    }
    Ok(())
}
