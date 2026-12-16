//! Floodlight (spotlight) settings (`contracts/hub-api.md`, "Light
//! settings"): its brightness, when it comes on by itself (with motion at
//! night, with night vision, on a schedule), which detections switch it on
//! and for how long. Switching it on and off now is `PUT …/light`.

use serde::{Deserialize, Serialize};

use crate::api::Detection;
use crate::detection::{Level, parse_hm, revision};
use crate::driver::DriverError;

/// When the light comes on by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LightMode {
    /// Only when someone switches it on.
    Off,
    /// At night, when something is detected ([`LightSettings::triggers`]),
    /// for [`LightSettings::duration`].
    Motion,
    /// Whenever night vision is on.
    Night,
    /// During [`LightSettings::schedule`].
    Schedule,
    /// A mode set in another app that the hub doesn't name; shown, never
    /// written.
    Other,
}

/// From `start` to `end`, `HH:MM` in the camera's clock; past midnight when
/// `end` is earlier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightWindow {
    pub start: String,
    pub end: String,
}

impl LightWindow {
    pub fn valid(&self) -> bool {
        matches!((parse_hm(&self.start), parse_hm(&self.end)), (Some(a), Some(b)) if a != b)
    }
}

/// A detection that switches the light on in [`LightMode::Motion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightTrigger {
    pub kind: Detection,
    pub on: bool,
}

/// `GET /v1/cameras/{id}/light-settings`. What the camera doesn't have is
/// absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightSettings {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<Level>,
    pub mode: LightMode,
    /// The modes the camera offers (never `other`).
    pub modes: Vec<LightMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<LightWindow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<LightTrigger>,
    /// Seconds it stays on after a detection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Level>,
}

/// `PUT /v1/cameras/{id}/light-settings`: what's left out stays as it is;
/// `triggers` lists only those that change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LightSettingsPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<LightMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<LightWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggers: Option<Vec<LightTrigger>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<i64>,
}

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

fn unsupported(what: &str) -> DriverError {
    DriverError::Unsupported(what.into())
}

impl LightSettings {
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = revision(&self);
        self
    }

    pub fn trigger(&self, kind: Detection) -> Option<bool> {
        self.triggers.iter().find(|t| t.kind == kind).map(|t| t.on)
    }

    pub fn check(&self, patch: &LightSettingsPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if let Some(b) = patch.brightness {
            let level = self.brightness.ok_or_else(|| unsupported("brightness"))?;
            if !level.accepts(b) {
                return Err(invalid("brightness outside the camera's range"));
            }
        }
        if let Some(mode) = patch.mode
            && (mode == LightMode::Other || !self.modes.contains(&mode))
        {
            return Err(unsupported("a light mode the camera doesn't have"));
        }
        if let Some(w) = &patch.schedule {
            if self.schedule.is_none() {
                return Err(unsupported("light schedule"));
            }
            if !w.valid() {
                return Err(invalid("a schedule is HH:MM to another HH:MM"));
            }
        }
        if let Some(triggers) = &patch.triggers {
            let mut seen = std::collections::BTreeSet::new();
            for t in triggers {
                if self.trigger(t.kind).is_none() {
                    return Err(unsupported("a detection that can't switch the light on"));
                }
                if !seen.insert(t.kind) {
                    return Err(invalid("each detection once"));
                }
            }
        }
        if let Some(d) = patch.duration {
            let level = self.duration.ok_or_else(|| unsupported("light duration"))?;
            if !level.accepts(d) {
                return Err(invalid("duration outside the camera's range"));
            }
        }
        Ok(())
    }

    pub fn shows(&self, patch: &LightSettingsPatch) -> bool {
        patch.brightness.is_none_or(|b| self.brightness.is_some_and(|l| l.value == b))
            && patch.mode.is_none_or(|m| self.mode == m)
            && patch.schedule.as_ref().is_none_or(|w| self.schedule.as_ref() == Some(w))
            && patch
                .triggers
                .as_ref()
                .is_none_or(|ts| ts.iter().all(|t| self.trigger(t.kind) == Some(t.on)))
            && patch.duration.is_none_or(|d| self.duration.is_some_and(|l| l.value == d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> LightSettings {
        LightSettings {
            revision: String::new(),
            brightness: Some(Level {
                value: 85,
                min: 0,
                max: 100,
            }),
            mode: LightMode::Motion,
            modes: vec![LightMode::Off, LightMode::Motion, LightMode::Schedule],
            schedule: Some(LightWindow {
                start: "18:00".into(),
                end: "06:00".into(),
            }),
            triggers: vec![
                LightTrigger {
                    kind: Detection::Person,
                    on: true,
                },
                LightTrigger {
                    kind: Detection::Pet,
                    on: false,
                },
            ],
            duration: Some(Level {
                value: 180,
                min: 30,
                max: 900,
            }),
        }
        .sealed()
    }

    fn patch(s: &LightSettings) -> LightSettingsPatch {
        LightSettingsPatch {
            revision: s.revision.clone(),
            brightness: None,
            mode: None,
            schedule: None,
            triggers: None,
            duration: None,
        }
    }

    #[test]
    fn patches_follow_what_the_camera_offers() {
        let s = settings();
        let ok = LightSettingsPatch {
            brightness: Some(100),
            mode: Some(LightMode::Schedule),
            schedule: Some(LightWindow {
                start: "22:30".into(),
                end: "05:00".into(),
            }),
            triggers: Some(vec![LightTrigger {
                kind: Detection::Pet,
                on: true,
            }]),
            duration: Some(30),
            ..patch(&s)
        };
        assert_eq!(s.check(&ok), Ok(()));
        for (bad, unsupported) in [
            (
                LightSettingsPatch {
                    mode: Some(LightMode::Night),
                    ..patch(&s)
                },
                true,
            ),
            (
                LightSettingsPatch {
                    mode: Some(LightMode::Other),
                    ..patch(&s)
                },
                true,
            ),
            (
                LightSettingsPatch {
                    triggers: Some(vec![LightTrigger {
                        kind: Detection::Vehicle,
                        on: true,
                    }]),
                    ..patch(&s)
                },
                true,
            ),
            (
                LightSettingsPatch {
                    brightness: Some(101),
                    ..patch(&s)
                },
                false,
            ),
            (
                LightSettingsPatch {
                    duration: Some(10),
                    ..patch(&s)
                },
                false,
            ),
            (
                LightSettingsPatch {
                    schedule: Some(LightWindow {
                        start: "06:00".into(),
                        end: "06:00".into(),
                    }),
                    ..patch(&s)
                },
                false,
            ),
            (
                LightSettingsPatch {
                    schedule: Some(LightWindow {
                        start: "6:00".into(),
                        end: "07:00".into(),
                    }),
                    ..patch(&s)
                },
                false,
            ),
        ] {
            let result = s.check(&bad);
            if unsupported {
                assert!(matches!(result, Err(DriverError::Unsupported(_))), "{bad:?}");
            } else {
                assert!(matches!(result, Err(DriverError::InvalidSetting(_))), "{bad:?}");
            }
        }
        let stale = LightSettingsPatch {
            revision: "x".into(),
            ..patch(&s)
        };
        assert_eq!(s.check(&stale), Err(DriverError::SettingChanged));
        let mut after = s.clone();
        after.brightness.as_mut().unwrap().value = 100;
        after.mode = LightMode::Schedule;
        after.schedule = ok.schedule.clone();
        after.triggers[1].on = true;
        after.duration.as_mut().unwrap().value = 30;
        assert!(after.shows(&ok));
        assert!(!s.shows(&ok));
    }

    #[test]
    fn modes_on_the_wire() {
        let json = serde_json::to_value([
            LightMode::Off,
            LightMode::Motion,
            LightMode::Night,
            LightMode::Schedule,
            LightMode::Other,
        ])
        .unwrap();
        assert_eq!(json, serde_json::json!(["off", "motion", "night", "schedule", "other"]));
    }
}
