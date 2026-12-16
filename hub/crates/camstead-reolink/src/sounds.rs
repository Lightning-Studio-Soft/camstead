//! The camera's sounds (2026-10-17), **never a sound played**:
//! - `GetAudioCfg` / `SetAudioCfg`: the speaker's volume (`volume`), the
//!   talk and quick-reply volume (`talkAndReplyVolume`), a doorbell's own
//!   volume and button sound (`visitorVolume`, `visitorLoudspeaker`);
//! - `GetDeviceAudioCfg` / `SetDeviceAudioCfg` (a channel of a Home Hub or
//!   NVR): its alarm and prompt volumes and the tunes it plays for this
//!   camera's alarms and doorbell presses (`alarmRingToneId`,
//!   `ringToneId`);
//! - a doorbell's chimes: `GetDingDongList`, `DingDongOpt` option 2 (read)
//!   and 3 (volume, light), and Baichuan 486 / 487 (`GetDingDongCfg` /
//!   `SetDingDongCfg`: the tune per detection).
//!
//! Never sent: `AudioAlarmPlay`, `QuickReplyPlay`, `DingDongOpt` option 4
//! (a chime's test ring). The commands, fields, tune numbers and the chime
//! XML follow reolink_aio (https://github.com/starkillerOG/reolink_aio, MIT
//! License, Copyright (c) 2021 starkillerOG). The E1 Pro (fw 3.1.0.4417)
//! has only the speaker's volume; everything else is tested against a fake
//! camera.

use std::collections::BTreeMap;

use camstead_core::api::Detection;
use camstead_core::detection::Level;
use camstead_core::driver::DriverError;
use camstead_core::sounds::{CameraSounds, Chime, ChimeTune, HubTune, SoundsPatch, Tune, TuneEvent, Volume, VolumeKind};
use serde_json::{Value, json};

use crate::baichuan::BaichuanClient;
use crate::baichuan::xml;
use crate::http::HttpApi;
use crate::settings::safe_error;

/// Reolink's tune numbers (reolink_aio's `HubToneEnum`; a chime's `-1` is
/// "off", which the hub shows as no tune).
const TUNES: [(i64, Tune); 11] = [
    (-1, Tune::Alarm),
    (0, Tune::Citybird),
    (1, Tune::Originaltune),
    (2, Tune::Pianokey),
    (3, Tune::Loop),
    (4, Tune::Attraction),
    (5, Tune::Hophop),
    (6, Tune::Goodday),
    (7, Tune::Operetta),
    (8, Tune::Moonlight),
    (9, Tune::Waybackhome),
];

fn tune_of(id: i64) -> Option<Tune> {
    TUNES.iter().find(|(n, _)| *n == id).map(|(_, t)| *t)
}

fn tune_id(tune: Tune) -> i64 {
    TUNES.iter().find(|(_, t)| *t == tune).map_or(1, |(n, _)| *n)
}

/// `AudioCfg`'s levels.
const CAMERA_VOLUMES: [(&str, VolumeKind); 3] = [
    ("volume", VolumeKind::Speaker),
    ("talkAndReplyVolume", VolumeKind::Talk),
    ("visitorVolume", VolumeKind::Doorbell),
];

/// A Home Hub's or NVR's (`DeviceAudioCfg`).
const HUB_VOLUMES: [(&str, VolumeKind); 2] = [("alarmVolume", VolumeKind::Alarm), ("cuesVolume", VolumeKind::Message)];

/// A chime's detection types as `GetDingDongCfg` names them.
fn chime_kind(raw: &str) -> Option<Detection> {
    Some(match raw.to_ascii_lowercase().as_str() {
        "visitor" => Detection::Visitor,
        "md" | "other" => Detection::Motion,
        "people" => Detection::Person,
        "vehicle" => Detection::Vehicle,
        "dog_cat" => Detection::Pet,
        _ => return None,
    })
}

/// What one read needs to know about the camera.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub channel: u8,
    /// A channel of a Home Hub or NVR (its own audio settings apply).
    pub on_hub: bool,
    /// A doorbell: its button sound, visitor tune and chimes.
    pub doorbell: bool,
}

/// One chime as read, with what a write needs.
#[derive(Debug, Clone)]
struct RawChime {
    chime: Chime,
    /// Detection → the type name its config uses (`md` or `other`…).
    types: BTreeMap<Detection, String>,
    /// Each type's tune number as read (kept when a type is switched off).
    music: BTreeMap<Detection, i64>,
}

struct Read {
    sounds: CameraSounds,
    audio: Option<Value>,
    chimes: Vec<RawChime>,
}

fn level(value: &Value, range: &Value) -> Option<Level> {
    let v = value.as_i64()?;
    // The camera's range, or reolink_aio's 0-100 where it gives none.
    let (min, max) = match (range["min"].as_i64(), range["max"].as_i64()) {
        (Some(min), Some(max)) => (min, max),
        _ => (0, 100),
    };
    Some(Level { value: v, min, max })
}

fn parse_audio(reply: &Value, doorbell: bool, out: &mut CameraSounds) {
    let (v, r) = (&reply["value"]["AudioCfg"], &reply["range"]["AudioCfg"]);
    for (key, kind) in CAMERA_VOLUMES {
        if kind == VolumeKind::Doorbell && !doorbell {
            continue;
        }
        if let Some(l) = level(&v[key], &r[key]) {
            out.volumes.push(Volume {
                kind,
                value: l.value,
                min: l.min,
                max: l.max,
            });
        }
    }
    if doorbell && let Some(b) = v["visitorLoudspeaker"].as_i64().filter(|b| matches!(b, 0 | 1)) {
        out.doorbell_button = Some(b == 1);
    }
}

fn parse_hub(reply: &Value, doorbell: bool, out: &mut CameraSounds) {
    let v = &reply["value"]["AudioCfg"];
    let r = &reply["range"]["AudioCfg"];
    for (key, kind) in HUB_VOLUMES {
        if let Some(l) = level(&v[key], &r[key]) {
            out.volumes.push(Volume {
                kind,
                value: l.value,
                min: l.min,
                max: l.max,
            });
        }
    }
    if let Some(t) = v["alarmRingToneId"].as_i64().and_then(tune_of) {
        out.tunes.push(HubTune {
            event: TuneEvent::Alarm,
            tune: t,
        });
    }
    if doorbell && let Some(t) = v["ringToneId"].as_i64().and_then(tune_of) {
        out.tunes.push(HubTune {
            event: TuneEvent::Visitor,
            tune: t,
        });
    }
}

/// `GetDingDongCfg`'s XML (Baichuan 486): each chime's tunes by type.
fn parse_chime_cfg(xml_body: &str, chimes: &mut [RawChime]) {
    let Ok(root) = xml::parse(xml_body) else { return };
    let mut devices = vec![];
    root.find_all("deviceCfg", &mut devices);
    for dev in devices {
        let Some(id) = dev.int_of("id") else { continue };
        let Some(raw) = chimes.iter_mut().find(|c| c.chime.id == id) else {
            continue;
        };
        let mut cfgs = vec![];
        dev.find_all("alarminCfg", &mut cfgs);
        for cfg in cfgs {
            let Some(name) = cfg.text_of("type") else { continue };
            let Some(kind) = chime_kind(name) else { continue };
            // `other` stands for motion where both are listed (as reolink_aio).
            if raw.types.contains_key(&kind) && name.eq_ignore_ascii_case("md") {
                continue;
            }
            let on = cfg.int_of("valid") == Some(1);
            let music = cfg.int_of("musicId").unwrap_or(1);
            raw.types.insert(kind, name.to_string());
            raw.music.insert(kind, music);
            let tune = if on { tune_of(music).filter(|t| *t != Tune::Alarm) } else { None };
            raw.chime.tunes.retain(|t| t.kind != kind);
            raw.chime.tunes.push(ChimeTune { kind, tune });
        }
    }
}

fn not_unsupported<T>(reply: Option<crate::Result<T>>) -> Result<Option<T>, DriverError> {
    match reply {
        None => Ok(None),
        Some(Ok(v)) => Ok(Some(v)),
        Some(Err(e)) => match safe_error(e) {
            DriverError::Unsupported(_) => Ok(None),
            other => Err(other),
        },
    }
}

async fn read(http: &HttpApi, bc: Option<&BaichuanClient>, cam: Camera) -> Result<Read, DriverError> {
    let ch = json!({ "channel": cam.channel });
    let mut cmds: Vec<(&str, u8, Value)> = vec![("GetAudioCfg", 1, ch.clone())];
    if cam.on_hub {
        cmds.push(("GetDeviceAudioCfg", 1, ch.clone()));
    }
    if cam.doorbell {
        cmds.push(("GetDingDongList", 0, ch.clone()));
    }
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let audio = not_unsupported(replies.next())?;
    let hub = if cam.on_hub { not_unsupported(replies.next())? } else { None };
    let list = if cam.doorbell { not_unsupported(replies.next())? } else { None };

    let mut sounds = CameraSounds {
        revision: String::new(),
        volumes: vec![],
        doorbell_button: None,
        tunes: vec![],
        chimes: vec![],
    };
    if let Some(a) = &audio {
        parse_audio(a, cam.doorbell, &mut sounds);
    }
    if let Some(h) = &hub {
        parse_hub(h, cam.doorbell, &mut sounds);
    }
    let mut chimes: Vec<RawChime> = list
        .as_ref()
        .and_then(|l| l["value"]["DingDongList"]["pairedlist"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|d| {
            Some(RawChime {
                chime: Chime {
                    id: d["deviceId"].as_i64()?,
                    name: d["deviceName"].as_str().unwrap_or("Chime").to_string(),
                    online: d["netState"].as_i64() == Some(2),
                    volume: None,
                    led: None,
                    tunes: vec![],
                },
                types: BTreeMap::new(),
                music: BTreeMap::new(),
            })
        })
        .collect();
    // Each online chime's volume, light and name (option 2 reads them).
    let online: Vec<i64> = chimes.iter().filter(|c| c.chime.online).map(|c| c.chime.id).collect();
    if !online.is_empty() {
        let opts: Vec<(&str, u8, Value)> = online
            .iter()
            .map(|id| {
                (
                    "DingDongOpt",
                    0,
                    json!({ "DingDong": { "channel": cam.channel, "option": 2, "id": id } }),
                )
            })
            .collect();
        for (id, reply) in online.iter().zip(http.batch(&opts).await.map_err(safe_error)?) {
            let Ok(reply) = reply else { continue };
            let v = &reply["value"]["DingDong"];
            if let Some(c) = chimes.iter_mut().find(|c| c.chime.id == *id) {
                if let Some(name) = v["name"].as_str().filter(|n| !n.is_empty()) {
                    c.chime.name = name.to_string();
                }
                c.chime.volume = v["volLevel"].as_i64().map(|value| Level { value, min: 0, max: 4 });
                c.chime.led = v["ledState"].as_i64().map(|l| l == 1);
            }
        }
        if let Some(bc) = bc
            && let Ok(body) = bc.request(486, Some(cam.channel), "").await
        {
            parse_chime_cfg(&body, &mut chimes);
        }
    }
    for c in &mut chimes {
        c.chime.tunes.sort_by_key(|t| t.kind);
    }
    sounds.chimes = chimes.iter().map(|c| c.chime.clone()).collect();
    let sounds = sounds.sealed();
    if sounds.is_empty() {
        return Err(DriverError::Unsupported("sounds".into()));
    }
    Ok(Read { sounds, audio, chimes })
}

pub async fn get(http: &HttpApi, bc: Option<&BaichuanClient>, cam: Camera) -> Result<CameraSounds, DriverError> {
    Ok(read(http, bc, cam).await?.sounds)
}

/// `SetDingDongCfg` (Baichuan 487) for one type of one chime, as
/// reolink_aio writes it.
fn chime_cfg_xml(id: i64, kind: &str, on: bool, music: i64) -> String {
    format!(
        "{}<body>\n<dingdongCfg version=\"1.1\">\n<deviceCfg>\n<id>{id}</id>\n<alarminCfg>\n<valid>{}</valid>\n<musicId>{music}</musicId>\n<type>{}</type>\n</alarminCfg>\n</deviceCfg>\n</dingdongCfg>\n</body>\n",
        xml::HEADER,
        u8::from(on),
        xml::escape(kind)
    )
}

pub async fn set(http: &HttpApi, bc: Option<&BaichuanClient>, cam: Camera, patch: &SoundsPatch) -> Result<CameraSounds, DriverError> {
    let r = read(http, bc, cam).await?;
    let current = &r.sounds;
    current.check(patch)?;
    let changed = |kind: VolumeKind| {
        patch
            .volumes
            .as_ref()
            .and_then(|v| v.get(&kind))
            .filter(|v| current.volume(kind).is_none_or(|l| l.value != **v))
            .copied()
    };

    // The camera's own levels and button sound: its whole AudioCfg, edited.
    let mut audio_edits = vec![];
    for (key, kind) in CAMERA_VOLUMES {
        if let Some(v) = changed(kind) {
            audio_edits.push((key, v));
        }
    }
    if let Some(on) = patch.doorbell_button.filter(|on| current.doorbell_button != Some(*on)) {
        audio_edits.push(("visitorLoudspeaker", i64::from(on)));
    }
    if !audio_edits.is_empty() {
        let mut value = r.audio.as_ref().map(|a| a["value"].clone()).unwrap_or(Value::Null);
        for (key, v) in audio_edits {
            value["AudioCfg"][key] = json!(v);
        }
        value["AudioCfg"]["channel"] = json!(cam.channel);
        http.cmd("SetAudioCfg", 0, value).await.map_err(safe_error)?;
    }

    // A Home Hub's or NVR's: only what changes (as reolink_aio).
    let mut hub = serde_json::Map::new();
    for (key, kind) in HUB_VOLUMES {
        if let Some(v) = changed(kind) {
            hub.insert(key.into(), json!(v));
        }
    }
    for t in patch.tunes.iter().flatten() {
        if current.tune(t.event) != Some(t.tune) {
            let key = match t.event {
                TuneEvent::Alarm => "alarmRingToneId",
                TuneEvent::Visitor => "ringToneId",
            };
            hub.insert(key.into(), json!(tune_id(t.tune)));
        }
    }
    if !hub.is_empty() {
        hub.insert("channel".into(), json!(cam.channel));
        http.cmd("SetDeviceAudioCfg", 0, json!({ "DeviceAudioCfg": Value::Object(hub) }))
            .await
            .map_err(safe_error)?;
    }

    // Chimes: volume and light together (option 3), then each tune.
    for c in patch.chimes.iter().flatten() {
        let Some(raw) = r.chimes.iter().find(|rc| rc.chime.id == c.id) else {
            continue;
        };
        let chime = &raw.chime;
        let volume = c.volume.or(chime.volume.map(|l| l.value));
        let led = c.led.or(chime.led);
        let opt_changes =
            c.volume.is_some_and(|v| chime.volume.is_none_or(|l| l.value != v)) || c.led.is_some_and(|l| chime.led != Some(l));
        if opt_changes && let (Some(volume), Some(led)) = (volume, led) {
            let param = json!({ "DingDong": { "channel": cam.channel, "option": 3, "id": c.id, "name": chime.name,
                                              "volLevel": volume, "ledState": u8::from(led) } });
            http.cmd("DingDongOpt", 0, param).await.map_err(safe_error)?;
        }
        for t in c.tunes.iter().flatten() {
            if chime.tunes.iter().any(|ct| ct.kind == t.kind && ct.tune == t.tune) {
                continue;
            }
            let bc = bc.ok_or_else(|| DriverError::Offline("camera settings unavailable".into()))?;
            let kind = raw.types.get(&t.kind).cloned().unwrap_or_else(|| "visitor".into());
            // Off keeps the tune it had (a switch, as reolink_aio).
            let music = match t.tune {
                Some(tune) => tune_id(tune),
                None => raw.music.get(&t.kind).copied().filter(|m| *m >= 0).unwrap_or(1),
            };
            bc.request(487, Some(cam.channel), &chime_cfg_xml(c.id, &kind, t.tune.is_some(), music))
                .await
                .map_err(safe_error)?;
        }
    }

    let after = get(http, bc, cam).await?;
    if !after.shows(patch) {
        return Err(DriverError::SettingChanged);
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_e1_pro_has_its_speaker_s_volume_only() {
        // GetAudioCfg as the E1 Pro answers (fw 3.1.0.4417, 2026-10-17).
        let reply = json!({"cmd":"GetAudioCfg","code":0,"initial":{"AudioCfg":{"volume":50}},
                           "range":{"AudioCfg":{"volume":{"max":100,"min":0}}},"value":{"AudioCfg":{"volume":90}}});
        let mut s = CameraSounds {
            revision: String::new(),
            volumes: vec![],
            doorbell_button: None,
            tunes: vec![],
            chimes: vec![],
        };
        parse_audio(&reply, false, &mut s);
        assert_eq!(
            s.volumes,
            vec![Volume {
                kind: VolumeKind::Speaker,
                value: 90,
                min: 0,
                max: 100
            }]
        );
        assert_eq!(s.doorbell_button, None);
    }

    #[test]
    fn a_doorbell_has_its_own_levels_and_button_sound() {
        let reply = json!({"value":{"AudioCfg":{"volume":80,"talkAndReplyVolume":70,"visitorVolume":60,"visitorLoudspeaker":1}}});
        let mut s = CameraSounds {
            revision: String::new(),
            volumes: vec![],
            doorbell_button: None,
            tunes: vec![],
            chimes: vec![],
        };
        parse_audio(&reply, true, &mut s);
        let kinds: Vec<VolumeKind> = s.volumes.iter().map(|v| v.kind).collect();
        assert_eq!(kinds, [VolumeKind::Speaker, VolumeKind::Talk, VolumeKind::Doorbell]);
        assert!(s.volumes.iter().all(|v| (v.min, v.max) == (0, 100)));
        assert_eq!(s.doorbell_button, Some(true));
    }

    #[test]
    fn chime_tunes_come_from_their_config_and_other_stands_for_motion() {
        let mut chimes = vec![RawChime {
            chime: Chime {
                id: 3,
                name: "Hall".into(),
                online: true,
                volume: None,
                led: None,
                tunes: vec![],
            },
            types: BTreeMap::new(),
            music: BTreeMap::new(),
        }];
        let body = format!(
            "{}<body><dingdongCfg version=\"1.1\"><deviceCfg><id>3</id><version>v1</version>\
             <alarminCfg><type>visitor</type><valid>1</valid><musicId>2</musicId></alarminCfg>\
             <alarminCfg><type>other</type><valid>0</valid><musicId>4</musicId></alarminCfg>\
             <alarminCfg><type>md</type><valid>1</valid><musicId>5</musicId></alarminCfg>\
             <alarminCfg><type>package</type><valid>1</valid><musicId>5</musicId></alarminCfg>\
             </deviceCfg></dingdongCfg></body>",
            xml::HEADER
        );
        parse_chime_cfg(&body, &mut chimes);
        let c = &chimes[0];
        assert!(c.chime.tunes.contains(&ChimeTune {
            kind: Detection::Visitor,
            tune: Some(Tune::Pianokey)
        }));
        assert!(c.chime.tunes.contains(&ChimeTune {
            kind: Detection::Motion,
            tune: None
        }));
        assert_eq!(c.chime.tunes.len(), 2, "package isn't a kind the hub names");
        assert_eq!(c.types[&Detection::Motion], "other");
        assert_eq!(c.music[&Detection::Motion], 4);
        let x = chime_cfg_xml(3, "other", false, 4);
        assert!(x.contains("<valid>0</valid>") && x.contains("<musicId>4</musicId>") && x.contains("<type>other</type>"));
    }

    #[test]
    fn tune_numbers_are_reolink_s() {
        assert_eq!(tune_of(-1), Some(Tune::Alarm));
        assert_eq!(tune_of(9), Some(Tune::Waybackhome));
        assert_eq!(tune_of(10), None);
        for (n, t) in TUNES {
            assert_eq!(tune_id(t), n);
        }
    }
}
