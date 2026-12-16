//! The hub's own motion zones, sensitivity and privacy zones, for every
//! camera (ADR 0112; `contracts/hub-api.md` → "Hub zones"). The camera's
//! own zones and masks are [`crate::detection`]'s.
//!
//! - **Boxes** ([`Position`]) come from any source: the camera's events
//!   (Dahua's IVS boxes), ONVIF analytics, the hub's own detectors. With
//!   motion zones on, a kind that has boxes counts only while one of them
//!   [`counts`](MotionZone::counts) in the zone.
//! - **No boxes:** the hub's motion detector ([`crate::motion`]) runs on the
//!   sub stream where the hub can afford it, and [`filter`] decides from it.
//! - **Privacy zones** are rectangles in fractions of the picture
//!   ([`MaskArea`], as the camera's own masks): blacked out of every picture
//!   the hub makes, drawn over video by the app.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::api::Detection;
use crate::detection::{MaskArea, Zone, revision};
use crate::driver::DriverError;

/// The motion grid's columns and rows: cells over the whole picture.
pub const GRID_COLS: u16 = 32;
pub const GRID_ROWS: u16 = 18;
/// Privacy zones a camera keeps on the hub.
pub const MAX_PRIVACY_ZONES: usize = 8;
pub const SENSITIVITY_MIN: u8 = 1;
pub const SENSITIVITY_MAX: u8 = 10;
pub const SENSITIVITY_DEFAULT: u8 = 5;
/// A [`Position`]'s unit: 10,000 is the picture's whole width or height.
pub const UNIT: u16 = 10_000;
/// A box from a source other than the camera's event counts this long
/// after it was reported (a detector sends them again while it sees it).
pub const BOX_FRESH_MS: u64 = 2_000;
/// An object the camera reports with no box counts when the hub saw
/// motion in the zone this recently.
pub const MOTION_RECENT_MS: u64 = 3_000;
/// Of a box, the share over zone cells that makes it count even when its
/// bottom centre is outside.
pub const BOX_COVERAGE: f64 = 0.25;

/// Where something was seen: a box in [`UNIT`]ths of the picture from its
/// top left (`x + width` and `y + height` at most [`UNIT`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Position {
    pub kind: Detection,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    /// How sure the source is, in percent, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
}

impl Position {
    /// A box from fractions (clamped into the picture).
    pub fn from_fractions(kind: Detection, left: f64, top: f64, right: f64, bottom: f64) -> Option<Self> {
        let at = |v: f64| (v.clamp(0.0, 1.0) * f64::from(UNIT)).round() as u16;
        let (l, t, r, b) = (at(left.min(right)), at(top.min(bottom)), at(left.max(right)), at(top.max(bottom)));
        (left.is_finite() && top.is_finite() && right.is_finite() && bottom.is_finite()).then_some(Self {
            kind,
            x: l,
            y: t,
            width: r - l,
            height: b - t,
            score: None,
        })
    }

    pub fn valid(&self) -> bool {
        u32::from(self.x) + u32::from(self.width) <= u32::from(UNIT) && u32::from(self.y) + u32::from(self.height) <= u32::from(UNIT)
    }
}

/// Who reported a box. Only the status and logs tell them apart: every
/// source is filtered alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionSource {
    /// The camera's own events (`DriverEvent::Positions`): held while the
    /// camera holds that kind.
    Camera,
    /// A camera's analytics metadata (ONVIF `tt:Frame`).
    Analytics,
    /// The hub's own object detection.
    Hub,
}

/// The motion part of [`HubZones`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionZone {
    pub enabled: bool,
    /// [`SENSITIVITY_MIN`]–[`SENSITIVITY_MAX`]; higher sees smaller changes.
    pub sensitivity: u8,
    /// [`GRID_COLS`] × [`GRID_ROWS`] cells, `1` where detections count.
    pub zone: Zone,
}

impl Default for MotionZone {
    fn default() -> Self {
        Self {
            enabled: false,
            sensitivity: SENSITIVITY_DEFAULT,
            zone: Zone {
                cols: GRID_COLS,
                rows: GRID_ROWS,
                cells: "1".repeat(usize::from(GRID_COLS) * usize::from(GRID_ROWS)),
            },
        }
    }
}

/// The privacy part of [`HubZones`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyZones {
    pub enabled: bool,
    pub areas: Vec<MaskArea>,
}

impl PrivacyZones {
    /// The areas that apply now: none when off.
    pub fn active(&self) -> &[MaskArea] {
        if self.enabled { &self.areas } else { &[] }
    }
}

/// What the hub stores per camera (`cameras.hub_zones`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZonesConfig {
    #[serde(default)]
    pub motion: MotionZone,
    #[serde(default)]
    pub privacy: PrivacyZones,
}

/// How motion zones work on this camera now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionBy {
    /// Motion zones are off.
    Off,
    /// The camera (or another source) gives boxes: they're filtered.
    Positions,
    /// The hub decodes every frame of the sub stream.
    Pixels,
    /// The hub decodes keyframes only (it can't afford more, or the
    /// detector is starting).
    Keyframes,
    /// The hub can't watch this camera ([`ZonesStatus::reason`]); its
    /// detections pass unfiltered.
    Unavailable,
}

/// Why the hub can't watch a camera's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZonesUnavailable {
    /// Its video is H.265 (no decoder).
    H265,
    /// A battery camera: its stream would keep it awake.
    Battery,
    /// Its stream opens only on demand (a maker's cloud, a GoPro…).
    OnDemand,
    /// No sub stream the hub receives.
    NoStream,
    /// This build of the hub decodes no video.
    NoDecoder,
}

/// Read-only: how the zones apply on this camera (not in the revision).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZonesStatus {
    pub motion: MotionBy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<ZonesUnavailable>,
    /// The detector's share of one core, measured (percent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<f32>,
}

/// `GET /v1/cameras/{id}/hub-zones`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubZones {
    pub revision: String,
    pub motion: MotionZone,
    pub privacy: PrivacyZones,
    pub max_privacy_zones: u8,
    pub status: ZonesStatus,
}

impl HubZones {
    pub fn new(config: &ZonesConfig, status: ZonesStatus) -> Self {
        Self {
            revision: config.revision(),
            motion: config.motion.clone(),
            privacy: config.privacy.clone(),
            max_privacy_zones: MAX_PRIVACY_ZONES as u8,
            status,
        }
    }
}

/// `PUT /v1/cameras/{id}/hub-zones`: either part, or both; a part left
/// out stays as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HubZonesPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<MotionZone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privacy: Option<PrivacyZones>,
}

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

impl ZonesConfig {
    pub fn revision(&self) -> String {
        revision(self)
    }

    /// `patch` applied, or why it can't be: `SettingChanged` when made from
    /// an older read, `InvalidSetting` for a value out of range.
    pub fn apply(&self, patch: &HubZonesPatch) -> Result<Self, DriverError> {
        if patch.revision != self.revision() {
            return Err(DriverError::SettingChanged);
        }
        let mut next = self.clone();
        if let Some(m) = &patch.motion {
            if !(SENSITIVITY_MIN..=SENSITIVITY_MAX).contains(&m.sensitivity) {
                return Err(invalid("sensitivity is 1-10"));
            }
            if m.zone.cols != GRID_COLS || m.zone.rows != GRID_ROWS || !m.zone.accepts(&m.zone.cells) {
                return Err(invalid("the zone is 32 x 18 cells, each 0 or 1"));
            }
            next.motion = m.clone();
        }
        if let Some(p) = &patch.privacy {
            if p.areas.len() > MAX_PRIVACY_ZONES {
                return Err(invalid("at most 8 privacy zones"));
            }
            if !p.areas.iter().all(MaskArea::valid) {
                return Err(invalid("areas lie inside the picture and have a size"));
            }
            next.privacy = p.clone();
        }
        Ok(next)
    }
}

// ---------------------------------------------------------------- geometry

/// Whether `(x, y)` (fractions) lies inside any of `areas`.
pub fn in_areas(areas: &[MaskArea], x: f64, y: f64) -> bool {
    areas
        .iter()
        .any(|a| x >= a.x && x < a.x + a.width && y >= a.y && y < a.y + a.height)
}

impl Zone {
    /// Whether the cell `(col, row)` is on (out of the grid: off).
    pub fn on(&self, col: usize, row: usize) -> bool {
        col < usize::from(self.cols)
            && row < usize::from(self.rows)
            && self.cells.as_bytes().get(row * usize::from(self.cols) + col) == Some(&b'1')
    }

    /// Whether the cell under `(x, y)` (fractions) is on.
    pub fn on_at(&self, x: f64, y: f64) -> bool {
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return false;
        }
        let col = ((x * f64::from(self.cols)) as usize).min(usize::from(self.cols).saturating_sub(1));
        let row = ((y * f64::from(self.rows)) as usize).min(usize::from(self.rows).saturating_sub(1));
        self.on(col, row)
    }

    /// The share of a rectangle (fractions) that lies over cells that are
    /// on and whose centre isn't under a privacy area.
    pub fn coverage(&self, rect: &MaskArea, privacy: &[MaskArea]) -> f64 {
        let area = rect.width * rect.height;
        if area <= 0.0 || self.cols == 0 || self.rows == 0 {
            return 0.0;
        }
        let (cw, ch) = (1.0 / f64::from(self.cols), 1.0 / f64::from(self.rows));
        let mut covered = 0.0;
        for row in 0..usize::from(self.rows) {
            let (top, bottom) = (row as f64 * ch, (row + 1) as f64 * ch);
            let dy = bottom.min(rect.y + rect.height) - top.max(rect.y);
            if dy <= 0.0 {
                continue;
            }
            for col in 0..usize::from(self.cols) {
                let (left, right) = (col as f64 * cw, (col + 1) as f64 * cw);
                let dx = right.min(rect.x + rect.width) - left.max(rect.x);
                if dx <= 0.0 || !self.on(col, row) || in_areas(privacy, left + cw / 2.0, top + ch / 2.0) {
                    continue;
                }
                covered += dx * dy;
            }
        }
        covered / area
    }

    /// For a `width × height` grid of blocks over the picture, which blocks
    /// count: their centre over a cell that's on and not under `privacy`.
    pub fn block_mask(&self, width: usize, height: usize, privacy: &[MaskArea]) -> Vec<bool> {
        let mut out = Vec::with_capacity(width * height);
        for by in 0..height {
            for bx in 0..width {
                let (x, y) = ((bx as f64 + 0.5) / width as f64, (by as f64 + 0.5) / height as f64);
                out.push(self.on_at(x, y) && !in_areas(privacy, x, y));
            }
        }
        out
    }
}

impl MotionZone {
    /// Whether a box counts in this zone: its bottom centre (where a person
    /// stands) over a cell that's on, or [`BOX_COVERAGE`] of it over such
    /// cells; never from under a privacy zone.
    pub fn counts(&self, p: &Position, privacy: &[MaskArea]) -> bool {
        let unit = f64::from(UNIT);
        let rect = MaskArea {
            x: f64::from(p.x) / unit,
            y: f64::from(p.y) / unit,
            width: f64::from(p.width) / unit,
            height: f64::from(p.height) / unit,
        };
        // Just inside the bottom edge, so a box that ends at the picture's
        // edge still has a cell under its feet.
        let (fx, fy) = (rect.x + rect.width / 2.0, (rect.y + rect.height - 1e-6).max(rect.y));
        if self.zone.on_at(fx, fy) && !in_areas(privacy, fx, fy) {
            return true;
        }
        self.zone.coverage(&rect, privacy) >= BOX_COVERAGE
    }
}

// ---------------------------------------------------------------- filter

/// What the hub's motion detector says, for [`filter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HubMotion {
    /// Motion in the zone now (the hub's motion event).
    pub active: bool,
    /// Motion in the zone within [`MOTION_RECENT_MS`].
    pub recent: bool,
}

/// Everything [`filter`] decides from.
#[derive(Debug, Clone, Copy)]
pub struct FilterInput<'a> {
    pub zone: &'a MotionZone,
    pub privacy: &'a [MaskArea],
    /// What the camera says is active (its `DriverEvent::Detections`).
    pub raw: &'a BTreeSet<Detection>,
    /// The boxes that apply now, by kind, from any source.
    pub boxes: &'a BTreeMap<Detection, Vec<Position>>,
    /// The hub's detector, when it runs on this camera.
    pub hub: Option<HubMotion>,
    /// What [`filter`] returned last (an object that started in the zone
    /// stays until the camera ends it).
    pub was: &'a BTreeSet<Detection>,
}

/// Kinds that have no place in the picture: never filtered.
pub fn placeless(kind: Detection) -> bool {
    matches!(kind, Detection::Visitor | Detection::Cry)
}

/// The detections that count, with motion zones on (ADR 0112, rule 2–3):
/// - a kind with boxes: while one of them counts (boxes alone make it
///   active: a hub detector's are its detections);
/// - motion, with the hub's detector running: the hub's own motion;
/// - another kind with no box, with the detector running: the camera's,
///   when the hub saw motion in the zone within [`MOTION_RECENT_MS`] or it
///   already counted;
/// - anything else, and everything with zones off: as the camera says.
pub fn filter(input: &FilterInput<'_>) -> BTreeSet<Detection> {
    if !input.zone.enabled {
        return input.raw.clone();
    }
    let mut out = BTreeSet::new();
    for kind in Detection::ALL {
        let raw = input.raw.contains(&kind);
        let is = if placeless(kind) {
            raw
        } else if let Some(boxes) = input.boxes.get(&kind).filter(|b| !b.is_empty()) {
            boxes.iter().any(|p| input.zone.counts(p, input.privacy))
        } else if let Some(hub) = input.hub {
            if kind == Detection::Motion {
                hub.active
            } else {
                raw && (hub.recent || hub.active || input.was.contains(&kind))
            }
        } else {
            raw
        };
        if is {
            out.insert(kind);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone_left_half() -> MotionZone {
        let mut cells = String::new();
        for _ in 0..GRID_ROWS {
            for col in 0..GRID_COLS {
                cells.push(if col < GRID_COLS / 2 { '1' } else { '0' });
            }
        }
        MotionZone {
            enabled: true,
            sensitivity: 5,
            zone: Zone {
                cols: GRID_COLS,
                rows: GRID_ROWS,
                cells,
            },
        }
    }

    fn person(left: f64, top: f64, right: f64, bottom: f64) -> Position {
        Position::from_fractions(Detection::Person, left, top, right, bottom).unwrap()
    }

    #[test]
    fn positions_from_fractions_stay_in_the_picture() {
        let p = Position::from_fractions(Detection::Pet, -0.2, 0.5, 1.4, 0.25).unwrap();
        assert_eq!((p.x, p.y, p.width, p.height), (0, 2500, 10_000, 2500));
        assert!(p.valid());
        assert!(Position::from_fractions(Detection::Pet, f64::NAN, 0.0, 1.0, 1.0).is_none());
        let bad = Position { x: 9000, width: 2000, ..p };
        assert!(!bad.valid());
    }

    #[test]
    fn a_box_counts_by_its_feet_or_its_share() {
        let z = zone_left_half();
        // Standing in the left half.
        assert!(z.counts(&person(0.1, 0.2, 0.3, 0.9), &[]));
        // In the right half entirely.
        assert!(!z.counts(&person(0.6, 0.2, 0.8, 0.9), &[]));
        // Feet on the right, but most of the box over the left half.
        assert!(z.counts(&person(0.2, 0.1, 0.55, 0.9), &[]));
        // Feet on the right and only a sliver on the left (under 25 %).
        assert!(!z.counts(&person(0.48, 0.1, 0.9, 0.9), &[]));
        // A box down to the picture's bottom edge has feet in the last row.
        assert!(z.counts(&person(0.1, 0.5, 0.2, 1.0), &[]));
    }

    #[test]
    fn privacy_zones_hide_boxes_too() {
        let z = zone_left_half();
        let hide = [MaskArea {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 1.0,
        }];
        assert!(!z.counts(&person(0.1, 0.2, 0.3, 0.9), &hide));
        assert_eq!(
            z.zone.coverage(
                &MaskArea {
                    x: 0.0,
                    y: 0.0,
                    width: 0.5,
                    height: 1.0
                },
                &hide
            ),
            0.0
        );
    }

    #[test]
    fn coverage_and_block_masks_follow_the_cells() {
        let z = zone_left_half().zone;
        let whole = MaskArea {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        assert!((z.coverage(&whole, &[]) - 0.5).abs() < 1e-9);
        let mask = z.block_mask(64, 36, &[]);
        assert_eq!(mask.len(), 64 * 36);
        assert!(mask[0] && mask[31] && !mask[32] && !mask[63]);
        assert_eq!(mask.iter().filter(|b| **b).count(), 32 * 36);
        assert!(z.on_at(0.0, 0.0) && !z.on_at(0.99, 0.5) && !z.on_at(1.5, 0.5));
        let top_left = [MaskArea {
            x: 0.0,
            y: 0.0,
            width: 0.25,
            height: 0.5,
        }];
        let masked = z.block_mask(64, 36, &top_left);
        assert!(!masked[0] && masked[64 * 35]);
        assert_eq!(masked.iter().filter(|b| **b).count(), 32 * 36 - 16 * 18);
    }

    #[test]
    fn patches_are_checked() {
        let config = ZonesConfig::default();
        let rev = config.revision();
        let mut motion = zone_left_half();
        let ok = HubZonesPatch {
            revision: rev.clone(),
            motion: Some(motion.clone()),
            privacy: None,
        };
        let next = config.apply(&ok).unwrap();
        assert_eq!(next.motion, motion);
        assert_ne!(next.revision(), rev, "the revision follows the settings");
        assert_eq!(next.apply(&ok), Err(DriverError::SettingChanged), "a stale revision");
        motion.sensitivity = 11;
        let loud = HubZonesPatch {
            motion: Some(motion.clone()),
            ..ok.clone()
        };
        assert!(matches!(config.apply(&loud), Err(DriverError::InvalidSetting(_))));
        motion.sensitivity = 5;
        motion.zone.cells.pop();
        assert!(matches!(
            config.apply(&HubZonesPatch {
                motion: Some(motion),
                ..ok.clone()
            }),
            Err(DriverError::InvalidSetting(_))
        ));
        let area = MaskArea {
            x: 0.5,
            y: 0.5,
            width: 0.2,
            height: 0.2,
        };
        let many = PrivacyZones {
            enabled: true,
            areas: vec![area; 9],
        };
        let p = |privacy| HubZonesPatch {
            revision: rev.clone(),
            motion: None,
            privacy: Some(privacy),
        };
        assert!(config.apply(&p(many)).is_err());
        let outside = PrivacyZones {
            enabled: true,
            areas: vec![MaskArea { x: 0.9, ..area }],
        };
        assert!(config.apply(&p(outside)).is_err());
        let fine = PrivacyZones {
            enabled: true,
            areas: vec![area],
        };
        assert_eq!(config.apply(&p(fine.clone())).unwrap().privacy, fine);
        assert!(
            PrivacyZones {
                enabled: false,
                ..fine.clone()
            }
            .active()
            .is_empty()
        );
        assert_eq!(fine.active().len(), 1);
    }

    fn set(kinds: &[Detection]) -> BTreeSet<Detection> {
        kinds.iter().copied().collect()
    }

    #[test]
    fn the_filter_trusts_boxes_then_the_hubs_motion() {
        use Detection::*;
        let zone = zone_left_half();
        let none = BTreeMap::new();
        let base = FilterInput {
            zone: &zone,
            privacy: &[],
            raw: &BTreeSet::new(),
            boxes: &none,
            hub: None,
            was: &BTreeSet::new(),
        };
        // Zones off: the camera's set as it is.
        let raw = set(&[Motion, Person, Visitor]);
        let off = MotionZone {
            enabled: false,
            ..zone.clone()
        };
        assert_eq!(
            filter(&FilterInput {
                zone: &off,
                raw: &raw,
                ..base
            }),
            raw
        );

        // Boxes decide their kind; a doorbell press is never filtered.
        let outside = BTreeMap::from([(Person, vec![person(0.6, 0.1, 0.8, 0.9)])]);
        assert_eq!(
            filter(&FilterInput {
                raw: &raw,
                boxes: &outside,
                ..base
            }),
            set(&[Motion, Visitor])
        );
        let inside = BTreeMap::from([(Person, vec![person(0.6, 0.1, 0.8, 0.9), person(0.1, 0.1, 0.2, 0.5)])]);
        assert_eq!(
            filter(&FilterInput {
                raw: &raw,
                boxes: &inside,
                ..base
            }),
            raw
        );
        // A hub detector's boxes are detections of their own.
        assert_eq!(filter(&FilterInput { boxes: &inside, ..base }), set(&[Person]));

        // No boxes, the hub's detector running: motion is the hub's.
        let quiet = Some(HubMotion::default());
        let moving = Some(HubMotion {
            active: true,
            recent: true,
        });
        let lately = Some(HubMotion {
            active: false,
            recent: true,
        });
        assert_eq!(
            filter(&FilterInput {
                raw: &raw,
                hub: quiet,
                ..base
            }),
            set(&[Visitor])
        );
        assert_eq!(filter(&FilterInput { hub: moving, ..base }), set(&[Motion]));
        assert_eq!(
            filter(&FilterInput {
                raw: &raw,
                hub: lately,
                ..base
            }),
            set(&[Person, Visitor])
        );
        // A person that started in the zone stays until the camera ends it.
        let was = set(&[Person]);
        assert_eq!(
            filter(&FilterInput {
                raw: &set(&[Person]),
                hub: quiet,
                was: &was,
                ..base
            }),
            set(&[Person])
        );
        assert_eq!(
            filter(&FilterInput {
                hub: quiet,
                was: &was,
                ..base
            }),
            set(&[])
        );
        // No detector, no boxes: the camera's.
        assert_eq!(filter(&FilterInput { raw: &raw, ..base }), raw);
    }
}
