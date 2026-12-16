//! Siren settings (`contracts/hub-api.md`, "Siren settings"): whether the
//! camera sounds its siren on its own alarms, which detections do and when,
//! its volume, and how many times it plays when someone sounds it.
//!
//! Nothing here plays a sound: reading and writing these settings never
//! sounds the siren (`POST /v1/cameras/{id}/siren` does).

use serde::{Deserialize, Serialize};

use crate::api::Detection;
use crate::detection::{Level, revision};
use crate::driver::DriverError;

/// Hours in a week's schedule: Sunday 00:00 first, one character per hour.
pub const WEEK_HOURS: usize = 168;

/// How many times the siren plays when nobody says for how long (about
/// 5 s each on Reolink): the hub's own setting, per camera.
pub const PLAYS: Level = Level { value: 2, min: 1, max: 10 };

/// `GET /v1/cameras/{id}/siren-settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SirenSettings {
    pub revision: String,
    /// The camera sounds it on its own alarms ([`Self::schedule`] says
    /// which and when). Absent when the camera has no such setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The camera's speaker volume: the siren's, talk's and its sounds'.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<Level>,
    /// For each detection that can sound it, the hours of the week it does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schedule: Vec<SirenSchedule>,
    /// How many times it plays when sounded from the app or Home Assistant
    /// without a duration ([`PLAYS`]). Kept by the hub.
    pub plays: Level,
}

/// The hours of the week a detection sounds the siren, in the camera's
/// clock: [`WEEK_HOURS`] characters, `1` where it does, Sunday 00:00 first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SirenSchedule {
    pub kind: Detection,
    pub hours: String,
}

/// A week of hours: [`WEEK_HOURS`] characters, each `0` or `1`.
pub fn valid_week(hours: &str) -> bool {
    hours.len() == WEEK_HOURS && hours.bytes().all(|b| b == b'0' || b == b'1')
}

/// `PUT /v1/cameras/{id}/siren-settings`: what's left out stays as it is;
/// `schedule` lists only the kinds that change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SirenPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Vec<SirenSchedule>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plays: Option<i64>,
}

impl SirenPatch {
    /// Changes to the camera's own settings (not only [`Self::plays`]).
    pub fn touches_camera(&self) -> bool {
        self.enabled.is_some() || self.volume.is_some() || self.schedule.is_some()
    }
}

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

fn unsupported(what: &str) -> DriverError {
    DriverError::Unsupported(what.into())
}

impl SirenSettings {
    /// Only the hub's part: a camera without siren settings of its own.
    pub fn hub_only(plays: i64) -> Self {
        Self {
            revision: String::new(),
            enabled: None,
            volume: None,
            schedule: vec![],
            plays: Level { value: plays, ..PLAYS },
        }
        .sealed()
    }

    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = revision(&self);
        self
    }

    pub fn schedule_of(&self, kind: Detection) -> Option<&SirenSchedule> {
        self.schedule.iter().find(|s| s.kind == kind)
    }

    pub fn check(&self, patch: &SirenPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if patch.enabled.is_some() && self.enabled.is_none() {
            return Err(unsupported("siren alarm switch"));
        }
        if let Some(v) = patch.volume {
            let level = self.volume.ok_or_else(|| unsupported("siren volume"))?;
            if !level.accepts(v) {
                return Err(invalid("volume outside the camera's range"));
            }
        }
        if let Some(schedule) = &patch.schedule {
            let mut seen = std::collections::BTreeSet::new();
            for s in schedule {
                if self.schedule_of(s.kind).is_none() {
                    return Err(unsupported("a detection that can't sound the siren"));
                }
                if !seen.insert(s.kind) {
                    return Err(invalid("each detection once"));
                }
                if !valid_week(&s.hours) {
                    return Err(invalid("a schedule is 168 hours of 0 or 1"));
                }
            }
        }
        if let Some(n) = patch.plays
            && !self.plays.accepts(n)
        {
            return Err(invalid("plays are 1-10"));
        }
        Ok(())
    }

    pub fn shows(&self, patch: &SirenPatch) -> bool {
        patch.enabled.is_none_or(|on| self.enabled == Some(on))
            && patch.volume.is_none_or(|v| self.volume.is_some_and(|l| l.value == v))
            && patch
                .schedule
                .as_ref()
                .is_none_or(|s| s.iter().all(|s| self.schedule_of(s.kind).is_some_and(|c| c.hours == s.hours)))
            && patch.plays.is_none_or(|n| self.plays.value == n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> SirenSettings {
        SirenSettings {
            revision: String::new(),
            enabled: Some(false),
            volume: Some(Level {
                value: 90,
                min: 0,
                max: 100,
            }),
            schedule: vec![
                SirenSchedule {
                    kind: Detection::Motion,
                    hours: "1".repeat(WEEK_HOURS),
                },
                SirenSchedule {
                    kind: Detection::Person,
                    hours: "1".repeat(WEEK_HOURS),
                },
            ],
            plays: PLAYS,
        }
        .sealed()
    }

    fn patch(s: &SirenSettings) -> SirenPatch {
        SirenPatch {
            revision: s.revision.clone(),
            enabled: None,
            volume: None,
            schedule: None,
            plays: None,
        }
    }

    #[test]
    fn patches_follow_the_cameras_ranges() {
        let s = settings();
        assert_eq!(s.check(&patch(&s)), Ok(()));
        let nights = format!("{}{}", "0".repeat(WEEK_HOURS - 6), "1".repeat(6));
        let ok = SirenPatch {
            enabled: Some(true),
            volume: Some(0),
            schedule: Some(vec![SirenSchedule {
                kind: Detection::Person,
                hours: nights.clone(),
            }]),
            plays: Some(10),
            ..patch(&s)
        };
        assert_eq!(s.check(&ok), Ok(()));
        assert!(ok.touches_camera());
        assert!(
            !SirenPatch {
                plays: Some(3),
                ..patch(&s)
            }
            .touches_camera()
        );
        for bad in [
            SirenPatch {
                volume: Some(101),
                ..patch(&s)
            },
            SirenPatch {
                plays: Some(0),
                ..patch(&s)
            },
            SirenPatch {
                schedule: Some(vec![SirenSchedule {
                    kind: Detection::Motion,
                    hours: "1".repeat(167),
                }]),
                ..patch(&s)
            },
            SirenPatch {
                schedule: Some(vec![SirenSchedule {
                    kind: Detection::Motion,
                    hours: "2".repeat(WEEK_HOURS),
                }]),
                ..patch(&s)
            },
            SirenPatch {
                schedule: Some(vec![
                    SirenSchedule {
                        kind: Detection::Motion,
                        hours: nights.clone(),
                    },
                    SirenSchedule {
                        kind: Detection::Motion,
                        hours: nights.clone(),
                    },
                ]),
                ..patch(&s)
            },
        ] {
            assert!(matches!(s.check(&bad), Err(DriverError::InvalidSetting(_))), "{bad:?}");
        }
        let pet = SirenPatch {
            schedule: Some(vec![SirenSchedule {
                kind: Detection::Pet,
                hours: nights.clone(),
            }]),
            ..patch(&s)
        };
        assert!(matches!(s.check(&pet), Err(DriverError::Unsupported(_))));
        let stale = SirenPatch {
            revision: "x".into(),
            ..patch(&s)
        };
        assert_eq!(s.check(&stale), Err(DriverError::SettingChanged));
        let mut after = s.clone();
        after.enabled = Some(true);
        after.volume.as_mut().unwrap().value = 0;
        after.schedule[1].hours = nights;
        after.plays.value = 10;
        assert!(after.shows(&ok));
        assert!(!s.shows(&ok));
    }

    #[test]
    fn a_camera_without_settings_still_has_plays() {
        let s = SirenSettings::hub_only(4);
        assert_eq!(s.plays.value, 4);
        assert!(s.enabled.is_none() && s.volume.is_none() && s.schedule.is_empty());
        let on = SirenPatch {
            enabled: Some(true),
            ..patch(&s)
        };
        assert!(matches!(s.check(&on), Err(DriverError::Unsupported(_))));
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["plays"], serde_json::json!({ "value": 4, "min": 1, "max": 10 }));
        assert!(json.get("enabled").is_none() && json.get("schedule").is_none());
    }

    #[test]
    fn weeks_are_168_hours() {
        assert!(valid_week(&"01".repeat(84)));
        assert!(!valid_week(&"1".repeat(169)));
        assert!(!valid_week(""));
    }
}
