//! PTZ presets, the guard position and patrols (`contracts/hub-api.md`,
//! "PTZ presets, guard and patrol"). Driver-neutral and allowlisted: the
//! ranges are the camera's own, and raw vendor replies never cross this
//! boundary.
//!
//! Going to a preset or to the guard position is a [`crate::api::PtzRequest`]
//! (`preset`, `guard`): it goes through the hub's PTZ queue with every
//! other move.

use serde::{Deserialize, Serialize};

use crate::detection::{Level, revision};
use crate::driver::DriverError;

/// `GET /v1/cameras/{id}/ptz/presets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtzPresets {
    /// Saved positions, in the camera's order.
    pub presets: Vec<PtzPreset>,
    /// How many the camera keeps.
    pub max_presets: u16,
    /// The longest name it keeps, in bytes (UTF-8).
    pub max_name_length: u8,
}

/// A saved position. `id` is what `{"action":"preset","preset":id}` goes to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtzPreset {
    pub id: u32,
    pub name: String,
}

/// `POST /v1/cameras/{id}/ptz/presets` (the current position, as a new
/// preset) and `PATCH …/ptz/presets/{presetId}` (a new name; the position
/// stays).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetRequest {
    pub name: String,
}

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

impl PtzPresets {
    pub fn get(&self, id: u32) -> Option<&PtzPreset> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// `name` trimmed, if the camera can keep it: not empty, no control
    /// characters, at most [`Self::max_name_length`] bytes.
    pub fn name(&self, name: &str) -> Result<String, DriverError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(invalid("a preset needs a name"));
        }
        if name.chars().any(char::is_control) {
            return Err(invalid("a preset name is one line of text"));
        }
        if name.len() > usize::from(self.max_name_length) {
            return Err(invalid("that name is longer than the camera keeps"));
        }
        Ok(name.to_string())
    }

    /// Whether another preset fits.
    pub fn full(&self) -> bool {
        self.presets.len() >= usize::from(self.max_presets)
    }
}

/// `GET /v1/cameras/{id}/ptz/guard`: the position the camera goes back to
/// when nobody has moved it for a while.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtzGuard {
    pub revision: String,
    /// It goes back by itself after [`Self::return_after`] seconds.
    pub enabled: bool,
    /// A guard position is saved.
    pub set: bool,
    /// Seconds without a move before it goes back.
    pub return_after: Level,
}

/// `PUT /v1/cameras/{id}/ptz/guard`; what's left out stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GuardPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_after: Option<i64>,
    /// Saves where the camera points now as the guard position.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub set_here: bool,
}

impl PtzGuard {
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = revision(&self);
        self
    }

    pub fn check(&self, patch: &GuardPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if let Some(secs) = patch.return_after
            && !self.return_after.accepts(secs)
        {
            return Err(invalid("return time outside the camera's range"));
        }
        if patch.enabled == Some(true) && !self.set && !patch.set_here {
            return Err(invalid("save a guard position first"));
        }
        Ok(())
    }

    /// Whether this (read back after a write) shows `patch`.
    pub fn shows(&self, patch: &GuardPatch) -> bool {
        patch.enabled.is_none_or(|on| self.enabled == on)
            && patch.return_after.is_none_or(|s| self.return_after.value == s)
            && (!patch.set_here || self.set)
    }
}

/// The smallest and largest value the camera takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds {
    pub min: i64,
    pub max: i64,
}

impl Bounds {
    pub fn accepts(&self, value: i64) -> bool {
        (self.min..=self.max).contains(&value)
    }
}

/// `GET /v1/cameras/{id}/ptz/patrol`: the camera tours its presets in
/// order, waiting at each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtzPatrol {
    pub revision: String,
    /// Touring now.
    pub running: bool,
    pub stops: Vec<PatrolStop>,
    /// Seconds at each stop.
    pub dwell: Bounds,
    /// How fast it moves between stops.
    pub speed: Bounds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatrolStop {
    /// A saved preset's id.
    pub preset: u32,
    pub dwell_seconds: i64,
    pub speed: i64,
}

/// `PUT /v1/cameras/{id}/ptz/patrol`. `stops`, when sent, are all of them
/// (none: no patrol); `running` starts or stops the tour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PatrolPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stops: Option<Vec<PatrolStop>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<bool>,
}

impl PtzPatrol {
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = revision(&self);
        self
    }

    /// `presets`: the camera's saved presets (each stop is one of them, at
    /// most once).
    pub fn check(&self, patch: &PatrolPatch, presets: &PtzPresets) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if let Some(stops) = &patch.stops {
            let mut seen = std::collections::BTreeSet::new();
            for s in stops {
                if presets.get(s.preset).is_none() {
                    return Err(invalid("a stop that isn't a saved preset"));
                }
                if !seen.insert(s.preset) {
                    return Err(invalid("each preset once"));
                }
                if !self.dwell.accepts(s.dwell_seconds) || !self.speed.accepts(s.speed) {
                    return Err(invalid("dwell or speed outside the camera's range"));
                }
            }
        }
        let stops = patch.stops.as_ref().unwrap_or(&self.stops);
        if patch.running == Some(true) && stops.len() < 2 {
            return Err(invalid("a patrol needs two stops"));
        }
        Ok(())
    }

    pub fn shows(&self, patch: &PatrolPatch) -> bool {
        patch.stops.as_ref().is_none_or(|s| &self.stops == s) && patch.running.is_none_or(|r| self.running == r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presets() -> PtzPresets {
        PtzPresets {
            presets: vec![
                PtzPreset {
                    id: 0,
                    name: "Door".into(),
                },
                PtzPreset {
                    id: 3,
                    name: "Window".into(),
                },
            ],
            max_presets: 3,
            max_name_length: 8,
        }
    }

    #[test]
    fn names_fit_the_camera() {
        let p = presets();
        assert_eq!(p.name("  Sofa ").unwrap(), "Sofa");
        assert_eq!(p.name("12345678").unwrap(), "12345678");
        for bad in ["", "   ", "123456789", "a\nb", "\u{7}"] {
            assert!(matches!(p.name(bad), Err(DriverError::InvalidSetting(_))), "{bad:?}");
        }
        // Bytes, not characters: four two-byte letters fill eight.
        assert!(p.name("éééé").is_ok());
        assert!(p.name("ééééé").is_err());
        assert!(!p.full());
        let mut full = p.clone();
        full.presets.push(PtzPreset { id: 7, name: "x".into() });
        assert!(full.full());
        assert_eq!(p.get(3).map(|p| p.name.as_str()), Some("Window"));
    }

    fn guard() -> PtzGuard {
        PtzGuard {
            revision: String::new(),
            enabled: false,
            set: false,
            return_after: Level {
                value: 60,
                min: 10,
                max: 300,
            },
        }
        .sealed()
    }

    fn guard_patch(g: &PtzGuard) -> GuardPatch {
        GuardPatch {
            revision: g.revision.clone(),
            enabled: None,
            return_after: None,
            set_here: false,
        }
    }

    #[test]
    fn a_guard_needs_a_position_and_a_time_in_range() {
        let g = guard();
        assert_eq!(g.check(&guard_patch(&g)), Ok(()));
        let stale = GuardPatch {
            revision: "x".into(),
            ..guard_patch(&g)
        };
        assert_eq!(g.check(&stale), Err(DriverError::SettingChanged));
        let on = GuardPatch {
            enabled: Some(true),
            ..guard_patch(&g)
        };
        assert!(matches!(g.check(&on), Err(DriverError::InvalidSetting(_))));
        let here = GuardPatch {
            set_here: true,
            ..on.clone()
        };
        assert_eq!(g.check(&here), Ok(()));
        for secs in [9, 301] {
            let bad = GuardPatch {
                return_after: Some(secs),
                ..guard_patch(&g)
            };
            assert!(g.check(&bad).is_err(), "{secs}");
        }
        let after = PtzGuard {
            enabled: true,
            set: true,
            ..g.clone()
        };
        assert!(after.shows(&here));
        assert!(!g.shows(&here));
        assert_ne!(after.sealed().revision, g.revision);
    }

    fn patrol() -> PtzPatrol {
        PtzPatrol {
            revision: String::new(),
            running: false,
            stops: vec![],
            dwell: Bounds { min: 1, max: 300 },
            speed: Bounds { min: 1, max: 64 },
        }
        .sealed()
    }

    #[test]
    fn patrol_stops_are_saved_presets_once_each() {
        let p = patrol();
        let stop = |preset| PatrolStop {
            preset,
            dwell_seconds: 10,
            speed: 32,
        };
        let with = |stops: Vec<PatrolStop>, running: Option<bool>| PatrolPatch {
            revision: p.revision.clone(),
            stops: Some(stops),
            running,
        };
        assert_eq!(p.check(&with(vec![stop(0), stop(3)], Some(true)), &presets()), Ok(()));
        assert_eq!(p.check(&with(vec![], None), &presets()), Ok(()));
        for bad in [
            with(vec![stop(0), stop(5)], None),
            with(vec![stop(0), stop(0)], None),
            with(
                vec![PatrolStop {
                    dwell_seconds: 0,
                    ..stop(0)
                }],
                None,
            ),
            with(vec![PatrolStop { speed: 65, ..stop(0) }], None),
            // A tour of one place isn't one.
            with(vec![stop(0)], Some(true)),
        ] {
            assert!(matches!(p.check(&bad, &presets()), Err(DriverError::InvalidSetting(_))), "{bad:?}");
        }
        let stale = PatrolPatch {
            revision: "x".into(),
            stops: None,
            running: Some(false),
        };
        assert_eq!(p.check(&stale, &presets()), Err(DriverError::SettingChanged));
        let after = PtzPatrol {
            running: true,
            stops: vec![stop(0), stop(3)],
            ..p.clone()
        };
        assert!(after.shows(&with(vec![stop(0), stop(3)], Some(true))));
        assert!(!p.shows(&with(vec![stop(0), stop(3)], Some(true))));
    }
}
