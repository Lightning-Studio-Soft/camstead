//! The camera's card, sounds and picture (Storage, Sounds, Display) on a
//! real camera, through the driver's own code. One request at a time.
//! **Never a sound and never a format**: no siren, no `AudioAlarmPlay`, no
//! `QuickReplyPlay`, no chime test (`DingDongOpt` option 4), no `Format`.
//!
//! ```text
//! CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example media_storage_probe -- <host> <private dir> [read|roundtrip]
//! ```
//!
//! - `read` (default): the raw replies (values and ranges) in
//!   `<private dir>/read.json`, and what the driver makes of them in
//!   `typed.json` (the card, the sounds, the `display`, `sounds` and
//!   `storage` sections).
//! - `roundtrip`: the configuration saved (`before.json`, values only),
//!   then, each read back and put back as it was: the speaker's volume
//!   (`crate::sounds`), the sub stream's bit rate, frame rate and keyframe
//!   interval, and the picture's brightness (`crate::settings`, `display`);
//!   then the configuration read again (`after.json`) and compared. Only
//!   the sub stream's encoder changes; nothing else is written.
//!
//! `CAM_USER` is the login's user (default `admin`); an empty `CAM_PASS`
//! as admin is a reset camera's factory login.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use camstead_core::settings::{CameraSettings, SettingPatch};
use camstead_core::sounds::{SoundsPatch, VolumeKind};
use camstead_reolink::baichuan::{BaichuanClient, Credentials, DEFAULT_PORT};
use camstead_reolink::http::HttpApi;
use camstead_reolink::{card, settings, sounds};
use serde_json::{Map, Value, json};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const CH: u8 = 0;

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

/// Every command these pages read, with ranges (`action` 1), one at a time.
const READS: [&str; 12] = [
    "GetAbility",
    "GetHddInfo",
    "GetRecV20",
    "GetAudioCfg",
    "GetDeviceAudioCfg",
    "GetAudioFileList",
    "GetAutoReply",
    "GetDingDongList",
    "GetEnc",
    "GetIsp",
    "GetImage",
    "GetAudioAlarmV20",
];

async fn raw(http: &HttpApi, bc: Option<&BaichuanClient>) -> Res<Value> {
    let mut out = Map::new();
    for cmd in READS {
        let param = if cmd == "GetAbility" {
            json!({ "User": { "userName": http.username() } })
        } else {
            json!({ "channel": CH })
        };
        let reply = match http.cmd_full(cmd, 1, param).await {
            Ok(r) => r,
            Err(e) => json!({ "error": e.to_string() }),
        };
        println!("{cmd}: {}", if reply.get("error").is_some() { "absent" } else { "read" });
        out.insert(cmd.into(), reply);
    }
    if let Some(bc) = bc {
        // The audio settings over Baichuan (reolink_aio reads them there).
        let reply = match bc.request(264, Some(CH), "").await {
            Ok(xml) => json!({ "xml": xml }),
            Err(e) => json!({ "error": e.to_string() }),
        };
        out.insert("bc264".into(), reply);
    }
    Ok(Value::Object(out))
}

/// The configuration a round trip must leave as it found it: each
/// command's value (no ranges; the card's free space left out, the camera
/// records meanwhile) and the Baichuan audio settings.
async fn config(http: &HttpApi, bc: Option<&BaichuanClient>) -> Res<Value> {
    let ch = json!({ "channel": CH });
    let names = ["GetAudioCfg", "GetEnc", "GetImage", "GetIsp", "GetOsd", "GetRecV20", "GetHddInfo"];
    let mut out = Map::new();
    for name in names {
        let param = if name == "GetHddInfo" { json!({}) } else { ch.clone() };
        let mut v = match http.cmd(name, 0, param).await {
            Ok(v) => v,
            Err(e) => json!({ "error": e.to_string() }),
        };
        if let Some(disks) = v["HddInfo"].as_array_mut() {
            for d in disks {
                d.as_object_mut().map(|o| o.remove("size"));
            }
        }
        out.insert(name.into(), v);
    }
    if let Some(bc) = bc {
        out.insert("bc264".into(), json!(bc264(bc).await));
    }
    Ok(Value::Object(out))
}

/// The audio settings over Baichuan, asked up to three times (the session
/// can drop while the camera's encoder restarts), on a new session if the
/// old one closed.
async fn bc264(bc: &BaichuanClient) -> String {
    for attempt in 0..3 {
        let fresh;
        let client = if bc.is_closed() {
            let creds = Credentials {
                username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
                password: std::env::var("CAM_PASS").unwrap_or_default(),
            };
            match BaichuanClient::connect(bc.host(), DEFAULT_PORT, &creds).await {
                Ok(c) => {
                    fresh = c;
                    &fresh
                }
                Err(_) => continue,
            }
        } else {
            bc
        };
        match client.request(264, Some(CH), "").await {
            Ok(xml) => return xml,
            Err(e) => {
                println!("Baichuan 264 (attempt {}): {e}", attempt + 1);
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
    String::new()
}

fn value_of(s: &CameraSettings, id: &str) -> Option<Value> {
    s.fields.iter().find(|f| f.id == id).map(|f| f.value.clone())
}

/// One `display` field to `to`, read back, and back to what it was.
async fn round_trip_display(http: &HttpApi, id: &str, pick: impl Fn(&camstead_core::settings::CameraSetting) -> Option<Value>) -> Res<()> {
    let before = settings::get(http, CH, "display").await?;
    let field = before.fields.iter().find(|f| f.id == id).ok_or(format!("no {id}"))?.clone();
    if !field.writable {
        println!("{id}: {} (not writable here; left)", field.value);
        return Ok(());
    }
    let to = pick(&field).ok_or(format!("no other value for {id}"))?;
    let t = Instant::now();
    let changed = settings::set(
        http,
        CH,
        "display",
        &SettingPatch {
            field: id.into(),
            value: to.clone(),
            expected: field.value.clone(),
        },
    )
    .await?;
    println!(
        "{id}: {} → {} (read back {}, {} ms)",
        field.value,
        to,
        value_of(&changed, id).unwrap_or_default(),
        t.elapsed().as_millis()
    );
    // An encoder change restarts the stream: give it a moment.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let t = Instant::now();
    let back = settings::set(
        http,
        CH,
        "display",
        &SettingPatch {
            field: id.into(),
            value: field.value.clone(),
            expected: to,
        },
    )
    .await?;
    println!(
        "{id}: back to {} (read back {}, {} ms)",
        field.value,
        value_of(&back, id).unwrap_or_default(),
        t.elapsed().as_millis()
    );
    tokio::time::sleep(Duration::from_secs(4)).await;
    Ok(())
}

/// The next option below (or above) the current one.
fn neighbour(f: &camstead_core::settings::CameraSetting) -> Option<Value> {
    let i = f.options.iter().position(|o| *o == f.value)?;
    f.options
        .get(i + 1)
        .or_else(|| i.checked_sub(1).and_then(|j| f.options.get(j)))
        .cloned()
}

async fn roundtrip(http: &HttpApi, bc: Option<&BaichuanClient>, dir: &Path) -> Res<()> {
    let before = config(http, bc).await?;
    save(dir, "before.json", &before)?;

    // The speaker's volume, through the sounds page's code. Silent.
    let cam = sounds::Camera {
        channel: CH,
        on_hub: false,
        doorbell: false,
    };
    let s = sounds::get(http, bc, cam).await?;
    let v = s.volume(VolumeKind::Speaker).ok_or("no speaker volume")?.value;
    let to = if v >= 10 { v - 5 } else { v + 5 };
    let patch = |rev: &str, value: i64| SoundsPatch {
        revision: rev.into(),
        volumes: Some(std::collections::BTreeMap::from([(VolumeKind::Speaker, value)])),
        doorbell_button: None,
        tunes: None,
        chimes: None,
    };
    let changed = sounds::set(http, bc, cam, &patch(&s.revision, to)).await?;
    println!(
        "speaker volume: {v} → {to} (read back {})",
        changed.volume(VolumeKind::Speaker).map_or(-1, |l| l.value)
    );
    let back = sounds::set(http, bc, cam, &patch(&changed.revision, v)).await?;
    println!(
        "speaker volume: back to {v} (read back {})",
        back.volume(VolumeKind::Speaker).map_or(-1, |l| l.value)
    );

    // The sub stream's encoder, then the picture's brightness.
    round_trip_display(http, "sdBitrate", neighbour).await?;
    round_trip_display(http, "sdFps", neighbour).await?;
    round_trip_display(http, "sdKeyframe", |f| {
        let v = f.value.as_i64()?;
        let (min, max) = (f.min?, f.max?);
        Some(json!(if v > min { v - 1 } else { (v + 1).min(max) }))
    })
    .await?;
    round_trip_display(http, "brightness", |f| {
        let v = f.value.as_i64()?;
        Some(json!(if v + 8 <= f.max? { v + 8 } else { v - 8 }))
    })
    .await?;

    compare(http, bc, dir, &before).await
}

/// The configuration now against `before`: `after.json`, and what differs.
async fn compare(http: &HttpApi, bc: Option<&BaichuanClient>, dir: &Path, before: &Value) -> Res<()> {
    let after = config(http, bc).await?;
    save(dir, "after.json", &after)?;
    let same: Vec<&str> = [
        "GetAudioCfg",
        "GetEnc",
        "GetImage",
        "GetIsp",
        "GetOsd",
        "GetRecV20",
        "GetHddInfo",
        "bc264",
    ]
    .into_iter()
    .filter(|k| before[*k] == after[*k])
    .collect();
    let differ: Vec<&str> = [
        "GetAudioCfg",
        "GetEnc",
        "GetImage",
        "GetIsp",
        "GetOsd",
        "GetRecV20",
        "GetHddInfo",
        "bc264",
    ]
    .into_iter()
    .filter(|k| before[*k] != after[*k])
    .collect();
    println!("restored identical: {}", same.join(", "));
    if differ.is_empty() {
        println!("RESTORED: before.json and after.json are identical");
    } else {
        println!("DIFFERENT after the round trip: {}", differ.join(", "));
        return Err("the configuration isn't what it was".into());
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Res<()> {
    let mut args = std::env::args().skip(1);
    let host = args.next().ok_or("give the camera's address")?;
    let dir = PathBuf::from(args.next().ok_or("give a private/ folder")?);
    if !dir.components().any(|c| c.as_os_str() == "private") {
        return Err("raw camera replies go under a private/ folder".into());
    }
    std::fs::create_dir_all(&dir)?;
    let mode = args.next().unwrap_or_else(|| "read".into());
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS").unwrap_or_default(),
    };
    let http = HttpApi::new(&host, 443, creds.clone())?;
    let bc = BaichuanClient::connect(&host, DEFAULT_PORT, &creds).await.ok();
    match mode.as_str() {
        "read" => {
            let read = raw(&http, bc.as_ref()).await?;
            save(&dir, "read.json", &read)?;
            println!("saved {}", dir.join("read.json").display());
            let cam = sounds::Camera {
                channel: CH,
                on_hub: false,
                doorbell: false,
            };
            let mut typed = Map::new();
            let as_json = |r: Result<Value, String>| r.unwrap_or_else(|e| json!({ "error": e }));
            typed.insert(
                "card".into(),
                as_json(card::get(&http, CH).await.map(|c| json!(c)).map_err(|e| e.to_string())),
            );
            typed.insert(
                "sounds".into(),
                as_json(
                    sounds::get(&http, bc.as_ref(), cam)
                        .await
                        .map(|s| json!(s))
                        .map_err(|e| e.to_string()),
                ),
            );
            for section in ["display", "sounds", "storage", "recording"] {
                typed.insert(
                    format!("section {section}"),
                    as_json(settings::get(&http, CH, section).await.map(|s| json!(s)).map_err(|e| e.to_string())),
                );
            }
            let typed = Value::Object(typed);
            save(&dir, "typed.json", &typed)?;
            println!("card: {}", typed["card"]);
            println!("sounds: {}", typed["sounds"]);
            let display = &typed["section display"]["fields"];
            for f in display.as_array().into_iter().flatten() {
                println!(
                    "display {}: {} ({}{})",
                    f["id"].as_str().unwrap_or(""),
                    f["value"],
                    f["kind"].as_str().unwrap_or(""),
                    if f["options"].is_array() {
                        format!(" {}", f["options"])
                    } else {
                        String::new()
                    }
                );
            }
        }
        "roundtrip" => roundtrip(&http, bc.as_ref(), &dir).await?,
        // Puts back what a round trip changed and couldn't restore (an
        // answer lost to a busy camera): only the commands it changes
        // (the speaker's volume, the encoder, the picture, the ISP), each
        // only when it differs from `before.json`, as it was there.
        "restore" => {
            let before: Value = serde_json::from_slice(&std::fs::read(dir.join("before.json"))?)?;
            let now = config(&http, bc.as_ref()).await?;
            for (get, set, root) in [
                ("GetAudioCfg", "SetAudioCfg", "AudioCfg"),
                ("GetEnc", "SetEnc", "Enc"),
                ("GetImage", "SetImage", "Image"),
                ("GetIsp", "SetIsp", "Isp"),
            ] {
                if before[get] == now[get] || before[get].get("error").is_some() {
                    continue;
                }
                let mut value = before[get].clone();
                value[root]["channel"] = json!(CH);
                println!("{get} differs: {set} with what before.json has");
                http.cmd(set, 0, value).await?;
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
            compare(&http, bc.as_ref(), &dir, &before).await?;
        }
        // Read only: the configuration now against the saved `before.json`.
        "compare" => {
            let before: Value = serde_json::from_slice(&std::fs::read(dir.join("before.json"))?)?;
            compare(&http, bc.as_ref(), &dir, &before).await?;
        }
        other => return Err(format!("unknown mode {other}").into()),
    }
    http.logout().await;
    Ok(())
}
