//! Detection settings and privacy masks (`contracts/hub-api.md`, "Detection
//! settings" and "Privacy masks"). Driver-neutral and allowlisted: the
//! ranges are the camera's own, and raw vendor replies never cross this
//! boundary.
//!
//! Every editor carries the `revision` it loaded. A write is checked
//! against a fresh read first, so a change made meanwhile (another phone,
//! the vendor's app) is refused instead of overwritten.

use serde::{Deserialize, Serialize};

use crate::api::Detection;
use crate::driver::DriverError;

/// `GET /v1/cameras/{id}/detection`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectionSettings {
    /// One per kind the camera detects and lets the hub adjust.
    pub types: Vec<DetectionType>,
}

impl DetectionSettings {
    pub fn get(&self, kind: Detection) -> Option<&DetectionType> {
        self.types.iter().find(|t| t.kind == kind)
    }
}

/// One kind of detection and what the camera lets change about it. A
/// setting the camera doesn't have (or reports no range for) is absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectionType {
    pub kind: Detection,
    /// Changes whenever anything below changes; a `PUT` names the one its
    /// editor loaded.
    pub revision: String,
    /// On or off. Absent when the camera can't switch it (motion on the E1
    /// Pro is always on; what it triggers is the recording's and alerts'
    /// own business).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Higher is more sensitive, whatever the camera counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitivity: Option<Level>,
    /// Seconds something must stay in view before it counts ("stay time").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<Level>,
    /// Where in the picture it counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<Zone>,
    /// The smallest and largest objects that count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_size: Option<TargetSize>,
    /// Times of day with a sensitivity of their own (motion). Their
    /// sensitivity has the same range as [`Self::sensitivity`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub periods: Vec<SensitivityPeriod>,
}

/// A number and the range the camera reported for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub value: i64,
    pub min: i64,
    pub max: i64,
}

impl Level {
    pub fn accepts(&self, value: i64) -> bool {
        (self.min..=self.max).contains(&value)
    }
}

/// The camera's grid over the picture: `cells` row by row from the top
/// left, `1` where detections count and `0` where they don't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    pub cols: u16,
    pub rows: u16,
    pub cells: String,
}

impl Zone {
    /// A grid this size: `cols × rows` cells, each `0` or `1`.
    pub fn accepts(&self, cells: &str) -> bool {
        cells.len() == usize::from(self.cols) * usize::from(self.rows) && cells.bytes().all(|b| b == b'0' || b == b'1')
    }
}

/// The smallest and largest objects that count, in percent of the
/// picture's width and height (a largest size of 100: no upper limit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSize {
    pub min_width: u8,
    pub min_height: u8,
    pub max_width: u8,
    pub max_height: u8,
}

impl TargetSize {
    pub fn valid(&self) -> bool {
        [self.min_width, self.min_height, self.max_width, self.max_height]
            .iter()
            .all(|v| *v <= 100)
            && self.min_width <= self.max_width
            && self.min_height <= self.max_height
    }
}

/// A time of day with its own sensitivity, in the camera's local time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensitivityPeriod {
    pub enabled: bool,
    /// `HH:MM`.
    pub start: String,
    /// `HH:MM` (Reolink's last minute of the day is `23:59`).
    pub end: String,
    pub sensitivity: i64,
}

/// `HH:MM` as minutes after midnight.
pub fn parse_hm(hm: &str) -> Option<(u32, u32)> {
    let (h, m) = hm.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

/// `PUT /v1/cameras/{id}/detection`: one kind; what's left out stays as
/// it is.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DetectionPatch {
    pub kind: Detection,
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitivity: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<i64>,
    /// The zone's cells, the size the camera reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_size: Option<TargetSize>,
    /// Every period, in the order read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub periods: Option<Vec<SensitivityPeriod>>,
}

impl std::fmt::Debug for DetectionPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DetectionPatch")
            .field("kind", &self.kind)
            .field("enabled", &self.enabled)
            .field("sensitivity", &self.sensitivity)
            .field("delay", &self.delay)
            .field("zone", &self.zone.as_ref().map(|z| z.bytes().filter(|b| *b == b'1').count()))
            .field("targetSize", &self.target_size)
            .field("periods", &self.periods.as_ref().map(Vec::len))
            .finish()
    }
}

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

fn unsupported(what: &str) -> DriverError {
    DriverError::Unsupported(what.into())
}

impl DetectionType {
    /// Fills in [`Self::revision`] from everything else.
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = revision(&self);
        self
    }

    /// Whether `patch` may be written over what the camera reports now:
    /// `SettingChanged` when it was made from an older read, `Unsupported`
    /// for a setting this kind doesn't have, `InvalidSetting` for a value
    /// outside the camera's range.
    pub fn check(&self, patch: &DetectionPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if patch.enabled.is_some() && self.enabled.is_none() {
            return Err(unsupported("this detection can't be switched off"));
        }
        if let Some(value) = patch.sensitivity {
            let level = self.sensitivity.ok_or_else(|| unsupported("sensitivity"))?;
            if !level.accepts(value) {
                return Err(invalid("sensitivity outside the camera's range"));
            }
        }
        if let Some(value) = patch.delay {
            let level = self.delay.ok_or_else(|| unsupported("delay"))?;
            if !level.accepts(value) {
                return Err(invalid("delay outside the camera's range"));
            }
        }
        if let Some(cells) = &patch.zone {
            let zone = self.zone.as_ref().ok_or_else(|| unsupported("detection zone"))?;
            if !zone.accepts(cells) {
                return Err(invalid("zone must have one 0 or 1 per cell"));
            }
        }
        if let Some(size) = &patch.target_size {
            if self.target_size.is_none() {
                return Err(unsupported("target size"));
            }
            if !size.valid() {
                return Err(invalid("target sizes are 0-100 with the smallest below the largest"));
            }
        }
        if let Some(periods) = &patch.periods {
            if self.periods.is_empty() {
                return Err(unsupported("sensitivity periods"));
            }
            if periods.len() != self.periods.len() {
                return Err(invalid("every period, in the order read"));
            }
            let level = self.sensitivity.ok_or_else(|| unsupported("sensitivity"))?;
            for p in periods {
                let (Some(start), Some(end)) = (parse_hm(&p.start), parse_hm(&p.end)) else {
                    return Err(invalid("period times are HH:MM"));
                };
                if start >= end {
                    return Err(invalid("a period ends after it starts"));
                }
                if !level.accepts(p.sensitivity) {
                    return Err(invalid("sensitivity outside the camera's range"));
                }
            }
        }
        Ok(())
    }

    /// Whether this (read back after a write) shows every change in `patch`.
    pub fn shows(&self, patch: &DetectionPatch) -> bool {
        patch.enabled.is_none_or(|v| self.enabled == Some(v))
            && patch.sensitivity.is_none_or(|v| self.sensitivity.is_some_and(|l| l.value == v))
            && patch.delay.is_none_or(|v| self.delay.is_some_and(|l| l.value == v))
            && patch
                .zone
                .as_ref()
                .is_none_or(|cells| self.zone.as_ref().is_some_and(|z| &z.cells == cells))
            && patch.target_size.is_none_or(|s| self.target_size == Some(s))
            && patch.periods.as_ref().is_none_or(|p| &self.periods == p)
    }
}

/// `GET /v1/cameras/{id}/privacy-masks`: areas blacked out of the picture
/// (and so of recordings and anything that watches it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyMasks {
    pub revision: String,
    pub enabled: bool,
    /// How many areas the camera keeps.
    pub max_areas: u8,
    pub areas: Vec<MaskArea>,
}

/// A rectangle in fractions of the picture (0–1 from the top left).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MaskArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

const EDGE: f64 = 1e-9;

impl MaskArea {
    pub fn valid(&self) -> bool {
        let parts = [self.x, self.y, self.width, self.height];
        parts.iter().all(|v| v.is_finite())
            && self.x >= 0.0
            && self.y >= 0.0
            && self.width > 0.0
            && self.height > 0.0
            && self.x + self.width <= 1.0 + EDGE
            && self.y + self.height <= 1.0 + EDGE
    }

    /// The same place, give or take `slack` (the camera's grid rounds).
    pub fn near(&self, other: &MaskArea, slack: f64) -> bool {
        (self.x - other.x).abs() <= slack
            && (self.y - other.y).abs() <= slack
            && (self.width - other.width).abs() <= slack
            && (self.height - other.height).abs() <= slack
    }
}

/// `PUT /v1/cameras/{id}/privacy-masks`: the whole list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrivacyMasksPatch {
    pub revision: String,
    pub enabled: bool,
    pub areas: Vec<MaskArea>,
}

impl PrivacyMasks {
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        self.revision = revision(&self);
        self
    }

    pub fn check(&self, patch: &PrivacyMasksPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if patch.areas.len() > usize::from(self.max_areas) {
            return Err(invalid("more areas than the camera keeps"));
        }
        if !patch.areas.iter().all(MaskArea::valid) {
            return Err(invalid("areas lie inside the picture and have a size"));
        }
        Ok(())
    }

    /// Whether this (read back after a write) shows `patch`, each area
    /// within `slack`.
    pub fn shows(&self, patch: &PrivacyMasksPatch, slack: f64) -> bool {
        self.enabled == patch.enabled
            && self.areas.len() == patch.areas.len()
            && self.areas.iter().zip(&patch.areas).all(|(a, b)| a.near(b, slack))
    }
}

/// FNV-1a over the JSON: stable, and nothing secret goes in.
pub(crate) fn revision<T: Serialize>(value: &T) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person() -> DetectionType {
        DetectionType {
            kind: Detection::Person,
            revision: String::new(),
            enabled: Some(true),
            sensitivity: Some(Level {
                value: 60,
                min: 0,
                max: 100,
            }),
            delay: Some(Level { value: 0, min: 0, max: 8 }),
            zone: Some(Zone {
                cols: 4,
                rows: 2,
                cells: "11111111".into(),
            }),
            target_size: Some(TargetSize {
                min_width: 0,
                min_height: 0,
                max_width: 100,
                max_height: 100,
            }),
            periods: vec![],
        }
        .sealed()
    }

    fn patch(t: &DetectionType) -> DetectionPatch {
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

    #[test]
    fn a_revision_follows_every_setting() {
        let a = person();
        let mut b = a.clone();
        b.zone.as_mut().unwrap().cells = "01111111".into();
        assert_ne!(a.revision, b.sealed().revision);
        assert_eq!(a.revision, a.clone().sealed().revision);
        assert_eq!(a.revision.len(), 16);
    }

    #[test]
    fn patches_are_checked_against_the_cameras_ranges() {
        let t = person();
        assert_eq!(t.check(&patch(&t)), Ok(()));
        let stale = DetectionPatch {
            revision: "0".into(),
            ..patch(&t)
        };
        assert_eq!(t.check(&stale), Err(DriverError::SettingChanged));
        for bad in [
            DetectionPatch {
                sensitivity: Some(101),
                ..patch(&t)
            },
            DetectionPatch {
                delay: Some(9),
                ..patch(&t)
            },
            DetectionPatch {
                zone: Some("1111".into()),
                ..patch(&t)
            },
            DetectionPatch {
                zone: Some("1111x111".into()),
                ..patch(&t)
            },
            DetectionPatch {
                target_size: Some(TargetSize {
                    min_width: 50,
                    min_height: 0,
                    max_width: 40,
                    max_height: 100,
                }),
                ..patch(&t)
            },
        ] {
            assert!(matches!(t.check(&bad), Err(DriverError::InvalidSetting(_))), "{bad:?}");
        }
        let ok = DetectionPatch {
            enabled: Some(false),
            sensitivity: Some(0),
            delay: Some(8),
            zone: Some("00110011".into()),
            ..patch(&t)
        };
        assert_eq!(t.check(&ok), Ok(()));
    }

    #[test]
    fn settings_a_kind_lacks_are_unsupported() {
        let motion = DetectionType {
            kind: Detection::Motion,
            enabled: None,
            delay: None,
            target_size: None,
            periods: vec![SensitivityPeriod {
                enabled: false,
                start: "00:00".into(),
                end: "06:00".into(),
                sensitivity: 41,
            }],
            ..person()
        }
        .sealed();
        let person = person();
        for (t, bad) in [
            (
                &motion,
                DetectionPatch {
                    enabled: Some(false),
                    ..patch(&motion)
                },
            ),
            (
                &motion,
                DetectionPatch {
                    delay: Some(1),
                    ..patch(&motion)
                },
            ),
            (
                &person,
                DetectionPatch {
                    periods: Some(vec![]),
                    ..patch(&person)
                },
            ),
        ] {
            assert!(matches!(t.check(&bad), Err(DriverError::Unsupported(_))), "{bad:?}");
        }
    }

    #[test]
    fn periods_keep_their_count_and_times() {
        let motion = DetectionType {
            kind: Detection::Motion,
            enabled: None,
            sensitivity: Some(Level {
                value: 41,
                min: 1,
                max: 50,
            }),
            periods: vec![
                SensitivityPeriod {
                    enabled: false,
                    start: "00:00".into(),
                    end: "06:00".into(),
                    sensitivity: 41,
                },
                SensitivityPeriod {
                    enabled: false,
                    start: "18:00".into(),
                    end: "23:59".into(),
                    sensitivity: 41,
                },
            ],
            ..person()
        }
        .sealed();
        let with = |periods: Vec<SensitivityPeriod>| DetectionPatch {
            periods: Some(periods),
            ..patch(&motion)
        };
        let mut night = motion.periods.clone();
        night[1].enabled = true;
        night[1].sensitivity = 50;
        assert_eq!(motion.check(&with(night.clone())), Ok(()));
        assert!(motion.check(&with(night[..1].to_vec())).is_err());
        for (start, end) in [("06:00", "06:00"), ("7:00", "08:00"), ("24:00", "23:59"), ("10:60", "11:00")] {
            let mut bad = night.clone();
            bad[0].start = start.into();
            bad[0].end = end.into();
            assert!(motion.check(&with(bad)).is_err(), "{start}-{end}");
        }
        night[0].sensitivity = 0;
        assert!(motion.check(&with(night)).is_err());
    }

    #[test]
    fn a_read_back_shows_a_patch_or_not() {
        let t = person();
        let p = DetectionPatch {
            sensitivity: Some(70),
            zone: Some("00001111".into()),
            ..patch(&t)
        };
        assert!(!t.shows(&p));
        let mut after = t.clone();
        after.sensitivity.as_mut().unwrap().value = 70;
        after.zone.as_mut().unwrap().cells = "00001111".into();
        assert!(after.shows(&p));
        assert!(after.shows(&patch(&t)));
    }

    #[test]
    fn mask_areas_stay_in_the_picture() {
        let masks = PrivacyMasks {
            revision: String::new(),
            enabled: false,
            max_areas: 2,
            areas: vec![],
        }
        .sealed();
        let area = |x, y, width, height| MaskArea { x, y, width, height };
        let with = |areas: Vec<MaskArea>| PrivacyMasksPatch {
            revision: masks.revision.clone(),
            enabled: true,
            areas,
        };
        assert_eq!(masks.check(&with(vec![area(0.0, 0.0, 1.0, 1.0)])), Ok(()));
        assert_eq!(masks.check(&with(vec![area(0.75, 0.5, 0.25, 0.5)])), Ok(()));
        for bad in [
            area(0.8, 0.0, 0.25, 0.5),
            area(-0.1, 0.0, 0.2, 0.2),
            area(0.1, 0.1, 0.0, 0.2),
            area(0.1, 0.1, f64::NAN, 0.2),
        ] {
            assert!(masks.check(&with(vec![bad])).is_err(), "{bad:?}");
        }
        let three = vec![area(0.0, 0.0, 0.1, 0.1); 3];
        assert!(masks.check(&with(three)).is_err());
        let stale = PrivacyMasksPatch {
            revision: "x".into(),
            ..with(vec![])
        };
        assert_eq!(masks.check(&stale), Err(DriverError::SettingChanged));
        let read = PrivacyMasks {
            enabled: true,
            areas: vec![area(0.1, 0.1, 0.2, 0.2)],
            ..masks.clone()
        };
        assert!(read.shows(&with(vec![area(0.1004, 0.1, 0.2, 0.2)]), 0.001));
        assert!(!read.shows(&with(vec![area(0.11, 0.1, 0.2, 0.2)]), 0.001));
    }

    #[test]
    fn hours_and_minutes() {
        assert_eq!(parse_hm("23:59"), Some((23, 59)));
        assert_eq!(parse_hm("00:00"), Some((0, 0)));
        for bad in ["24:00", "1:00", "12:5", "ab:cd", "12-00", ""] {
            assert_eq!(parse_hm(bad), None, "{bad}");
        }
    }
}
