//! The camera's sounds (`contracts/hub-api.md`, "Sounds"): its volumes as
//! the camera reports them, the doorbell's own button sound, the tunes a
//! Reolink Home Hub or NVR plays for this camera, and the chimes paired
//! with a doorbell.
//!
//! **Nothing here plays a sound.** Reading and writing these settings never
//! sounds the siren, a tune or a chime: the hub never sends a test play
//! (Reolink `AudioAlarmPlay`, `QuickReplyPlay`, `DingDongOpt` option 4).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::api::Detection;
use crate::detection::{Level, revision};
use crate::driver::DriverError;

/// Which of the camera's levels a volume is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VolumeKind {
    /// The camera's speaker: its siren, talk and other sounds (Reolink
    /// `AudioCfg.volume`, the siren settings' volume too).
    Speaker,
    /// The voice from the app when someone talks through the camera, and
    /// quick replies (`talkAndReplyVolume`).
    Talk,
    /// The doorbell's own sound when it's pressed (`visitorVolume`).
    Doorbell,
    /// A Home Hub's or NVR's alarm sound (`DeviceAudioCfg.alarmVolume`).
    Alarm,
    /// A Home Hub's or NVR's spoken prompts (`DeviceAudioCfg.cuesVolume`).
    Message,
}

/// One level and the range the camera reported for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
    pub kind: VolumeKind,
    pub value: i64,
    pub min: i64,
    pub max: i64,
}

impl Volume {
    pub fn accepts(&self, value: i64) -> bool {
        (self.min..=self.max).contains(&value)
    }
}

/// Reolink's tunes, by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tune {
    /// The siren's own sound (a Home Hub's alarm tune only).
    Alarm,
    Citybird,
    Originaltune,
    Pianokey,
    Loop,
    Attraction,
    Hophop,
    Goodday,
    Operetta,
    Moonlight,
    Waybackhome,
}

impl Tune {
    /// The melodies, without the siren's sound: a chime's choices.
    pub const MELODIES: [Tune; 10] = [
        Tune::Citybird,
        Tune::Originaltune,
        Tune::Pianokey,
        Tune::Loop,
        Tune::Attraction,
        Tune::Hophop,
        Tune::Goodday,
        Tune::Operetta,
        Tune::Moonlight,
        Tune::Waybackhome,
    ];
}

/// What a Home Hub or NVR plays a tune for: this camera's alarms, or a
/// press of this doorbell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TuneEvent {
    Alarm,
    Visitor,
}

/// The tune the hub plays for an event of this camera. Its choices are
/// `alarm` and every melody ([`Tune::MELODIES`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubTune {
    pub event: TuneEvent,
    pub tune: Tune,
}

/// What a chime plays for one kind of detection: a melody, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChimeTune {
    pub kind: Detection,
    pub tune: Option<Tune>,
}

/// A Reolink chime paired with this doorbell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chime {
    pub id: i64,
    pub name: String,
    /// Reachable now; an offline chime's settings can't change.
    pub online: bool,
    /// Its loudness (Reolink: 0-4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<Level>,
    /// Its light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub led: Option<bool>,
    /// What it plays for each kind of detection it can ring for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tunes: Vec<ChimeTune>,
}

/// `GET /v1/cameras/{id}/sounds`. What the camera hasn't got is absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraSounds {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<Volume>,
    /// The doorbell plays its own sound when pressed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doorbell_button: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tunes: Vec<HubTune>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chimes: Vec<Chime>,
}

/// One chime's changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChimePatch {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub led: Option<bool>,
    /// Only the kinds that change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunes: Option<Vec<ChimeTune>>,
}

/// `PUT /v1/cameras/{id}/sounds`: what's left out stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SoundsPatch {
    pub revision: String,
    /// Only the levels that change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volumes: Option<BTreeMap<VolumeKind, i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doorbell_button: Option<bool>,
    /// Only the events that change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunes: Option<Vec<HubTune>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chimes: Option<Vec<ChimePatch>>,
}

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

fn unsupported(what: &str) -> DriverError {
    DriverError::Unsupported(what.into())
}

impl CameraSounds {
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = revision(&self);
        self
    }

    pub fn volume(&self, kind: VolumeKind) -> Option<&Volume> {
        self.volumes.iter().find(|v| v.kind == kind)
    }

    pub fn tune(&self, event: TuneEvent) -> Option<Tune> {
        self.tunes.iter().find(|t| t.event == event).map(|t| t.tune)
    }

    pub fn chime(&self, id: i64) -> Option<&Chime> {
        self.chimes.iter().find(|c| c.id == id)
    }

    /// Nothing to show: the camera has none of these.
    pub fn is_empty(&self) -> bool {
        self.volumes.is_empty() && self.doorbell_button.is_none() && self.tunes.is_empty() && self.chimes.is_empty()
    }

    pub fn check(&self, patch: &SoundsPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        for (kind, value) in patch.volumes.iter().flatten() {
            let level = self.volume(*kind).ok_or_else(|| unsupported("a volume the camera doesn't have"))?;
            if !level.accepts(*value) {
                return Err(invalid("volume outside the camera's range"));
            }
        }
        if patch.doorbell_button.is_some() && self.doorbell_button.is_none() {
            return Err(unsupported("the doorbell's button sound"));
        }
        let mut events = BTreeSet::new();
        for t in patch.tunes.iter().flatten() {
            if self.tune(t.event).is_none() {
                return Err(unsupported("a tune the camera doesn't have"));
            }
            if !events.insert(t.event) {
                return Err(invalid("each event once"));
            }
        }
        let mut ids = BTreeSet::new();
        for c in patch.chimes.iter().flatten() {
            let chime = self.chime(c.id).ok_or_else(|| invalid("no such chime"))?;
            if !ids.insert(c.id) {
                return Err(invalid("each chime once"));
            }
            if !chime.online {
                return Err(invalid("the chime is offline"));
            }
            if let Some(v) = c.volume {
                let level = chime.volume.ok_or_else(|| unsupported("the chime's volume"))?;
                if !level.accepts(v) {
                    return Err(invalid("chime volume outside its range"));
                }
            }
            if c.led.is_some() && chime.led.is_none() {
                return Err(unsupported("the chime's light"));
            }
            let mut kinds = BTreeSet::new();
            for t in c.tunes.iter().flatten() {
                if !chime.tunes.iter().any(|ct| ct.kind == t.kind) {
                    return Err(unsupported("a detection the chime doesn't ring for"));
                }
                if !kinds.insert(t.kind) {
                    return Err(invalid("each detection once"));
                }
                if t.tune == Some(Tune::Alarm) {
                    return Err(invalid("a chime plays melodies"));
                }
            }
        }
        Ok(())
    }

    /// The sounds read back have everything `patch` asked for.
    pub fn shows(&self, patch: &SoundsPatch) -> bool {
        patch
            .volumes
            .iter()
            .flatten()
            .all(|(kind, v)| self.volume(*kind).is_some_and(|l| l.value == *v))
            && patch.doorbell_button.is_none_or(|on| self.doorbell_button == Some(on))
            && patch.tunes.iter().flatten().all(|t| self.tune(t.event) == Some(t.tune))
            && patch.chimes.iter().flatten().all(|c| {
                self.chime(c.id).is_some_and(|chime| {
                    c.volume.is_none_or(|v| chime.volume.is_some_and(|l| l.value == v))
                        && c.led.is_none_or(|on| chime.led == Some(on))
                        && c.tunes
                            .iter()
                            .flatten()
                            .all(|t| chime.tunes.iter().any(|ct| ct.kind == t.kind && ct.tune == t.tune))
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sounds() -> CameraSounds {
        CameraSounds {
            revision: String::new(),
            volumes: vec![
                Volume {
                    kind: VolumeKind::Speaker,
                    value: 90,
                    min: 0,
                    max: 100,
                },
                Volume {
                    kind: VolumeKind::Talk,
                    value: 80,
                    min: 0,
                    max: 100,
                },
            ],
            doorbell_button: Some(true),
            tunes: vec![HubTune {
                event: TuneEvent::Alarm,
                tune: Tune::Alarm,
            }],
            chimes: vec![Chime {
                id: 3,
                name: "Hall".into(),
                online: true,
                volume: Some(Level { value: 3, min: 0, max: 4 }),
                led: Some(true),
                tunes: vec![
                    ChimeTune {
                        kind: Detection::Visitor,
                        tune: Some(Tune::Citybird),
                    },
                    ChimeTune {
                        kind: Detection::Motion,
                        tune: None,
                    },
                ],
            }],
        }
        .sealed()
    }

    fn patch(s: &CameraSounds) -> SoundsPatch {
        SoundsPatch {
            revision: s.revision.clone(),
            volumes: None,
            doorbell_button: None,
            tunes: None,
            chimes: None,
        }
    }

    #[test]
    fn volumes_are_checked_against_the_camera_s_own_ranges() {
        let s = sounds();
        let ok = SoundsPatch {
            volumes: Some(BTreeMap::from([(VolumeKind::Speaker, 55)])),
            ..patch(&s)
        };
        assert_eq!(s.check(&ok), Ok(()));
        assert!(!s.shows(&ok));
        let high = SoundsPatch {
            volumes: Some(BTreeMap::from([(VolumeKind::Talk, 101)])),
            ..patch(&s)
        };
        assert!(matches!(s.check(&high), Err(DriverError::InvalidSetting(_))));
        let absent = SoundsPatch {
            volumes: Some(BTreeMap::from([(VolumeKind::Alarm, 10)])),
            ..patch(&s)
        };
        assert!(matches!(s.check(&absent), Err(DriverError::Unsupported(_))));
        let stale = SoundsPatch {
            revision: "old".into(),
            ..ok
        };
        assert_eq!(s.check(&stale), Err(DriverError::SettingChanged));
    }

    #[test]
    fn chimes_play_melodies_for_what_they_ring_for() {
        let s = sounds();
        let chime = |tunes: Vec<ChimeTune>| SoundsPatch {
            chimes: Some(vec![ChimePatch {
                id: 3,
                volume: Some(4),
                led: None,
                tunes: Some(tunes),
            }]),
            ..patch(&s)
        };
        let fine = chime(vec![ChimeTune {
            kind: Detection::Motion,
            tune: Some(Tune::Moonlight),
        }]);
        assert_eq!(s.check(&fine), Ok(()));
        let alarm = chime(vec![ChimeTune {
            kind: Detection::Visitor,
            tune: Some(Tune::Alarm),
        }]);
        assert!(s.check(&alarm).is_err());
        let person = chime(vec![ChimeTune {
            kind: Detection::Person,
            tune: Some(Tune::Loop),
        }]);
        assert!(matches!(s.check(&person), Err(DriverError::Unsupported(_))));
        // An offline chime keeps its settings.
        let mut off = s.clone();
        off.chimes[0].online = false;
        let off = off.sealed();
        let mut p = fine.clone();
        p.revision = off.revision.clone();
        assert!(matches!(off.check(&p), Err(DriverError::InvalidSetting(_))));
    }

    #[test]
    fn the_hub_s_tunes_are_its_own_and_once_each() {
        let s = sounds();
        let twice = SoundsPatch {
            tunes: Some(vec![
                HubTune {
                    event: TuneEvent::Alarm,
                    tune: Tune::Loop,
                },
                HubTune {
                    event: TuneEvent::Alarm,
                    tune: Tune::Hophop,
                },
            ]),
            ..patch(&s)
        };
        assert!(s.check(&twice).is_err());
        let visitor = SoundsPatch {
            tunes: Some(vec![HubTune {
                event: TuneEvent::Visitor,
                tune: Tune::Loop,
            }]),
            ..patch(&s)
        };
        assert!(matches!(s.check(&visitor), Err(DriverError::Unsupported(_))));
    }
}
