//! PTZ over ISAPI (`/ISAPI/PTZCtrl/channels/{ch}/…`): continuous moves
//! (`continuous`, pan and tilt from -100 to 100; zeros stop), presets
//! (`presets`: list; `PUT presets/{id}` saves where the camera points now
//! under a name; `presets/{id}/goto`; `DELETE presets/{id}`), the motor
//! position (`status`) and what the channel can do (`capabilities`,
//! `PTZChanelCap`, Hikvision's spelling).
//!
//! Speed domes keep some preset numbers for their own functions (33 flips
//! the image, 94 reboots, 92-93 set limits…): those are never listed,
//! chosen for a new preset or gone to.

use camstead_core::api::{PtzCaps, PtzDirection};
use camstead_core::ptz::{PtzPreset, PtzPresets};

use crate::xml;

/// The hub's speeds run 1-64 (`contracts/hub-api.md`).
pub const DEFAULT_SPEED: u8 = 32;
/// A name's length when the camera doesn't say.
const DEFAULT_NAME_LENGTH: u8 = 32;
const DEFAULT_MAX_PRESETS: u32 = 255;

/// Preset numbers a Hikvision speed dome keeps for itself: 33 auto flip,
/// 34 back to origin, 35-38 patrols, 39-40 day and night, 41-44 patterns,
/// 45 one-touch patrol, 46 day/night auto, 92-93 limits, 94 remote
/// reboot, 95 the OSD menu, 96-101 scans, 102-105 patrols 5-8.
pub fn special(id: u32) -> bool {
    (33..=46).contains(&id) || (92..=105).contains(&id)
}

/// What a channel's `PTZChanelCap` says it can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub pan_tilt: bool,
    pub zoom: bool,
    pub max_presets: u32,
    pub name_length: u8,
}

impl Caps {
    /// The hub's view: pan and tilt, presets. A lens that only zooms has
    /// no control in the hub, so no PTZ.
    pub fn hub(&self) -> Option<PtzCaps> {
        self.pan_tilt.then(|| PtzCaps {
            pan: true,
            tilt: true,
            zoom: self.zoom,
            presets: self.max_presets > 0,
            ..PtzCaps::default()
        })
    }
}

pub fn parse_caps(text: &str) -> Option<Caps> {
    let doc = xml::parse(text.trim()).ok()?;
    let root = doc.root_element();
    if !root.tag_name().name().starts_with("PTZChan") {
        return None;
    }
    let name_length = xml::find(root, "maxPresetNameLength")
        .and_then(xml::own_text)
        .and_then(|t| t.parse::<u8>().ok())
        .or_else(|| {
            xml::find(root, "presetName")
                .and_then(xml::bounds)
                .and_then(|(_, max)| u8::try_from(max).ok())
        })
        .unwrap_or(DEFAULT_NAME_LENGTH);
    Some(Caps {
        pan_tilt: xml::find(root, "ContinuousPanTiltSpace").is_some(),
        zoom: xml::find(root, "ContinuousZoomSpace").is_some(),
        max_presets: xml::text(root, "maxPresetNum")
            .and_then(|t| t.parse().ok())
            .unwrap_or(DEFAULT_MAX_PRESETS),
        name_length,
    })
}

/// Pan and tilt (-100…100) for a direction at the hub's `speed` (1-64):
/// right and up are positive.
pub fn velocity(direction: PtzDirection, speed: Option<u8>) -> (i32, i32) {
    let v = (i32::from(speed.unwrap_or(DEFAULT_SPEED).clamp(1, 64)) * 100).div_euclid(64).max(1);
    match direction {
        PtzDirection::Left => (-v, 0),
        PtzDirection::Right => (v, 0),
        PtzDirection::Up => (0, v),
        PtzDirection::Down => (0, -v),
        PtzDirection::LeftUp => (-v, v),
        PtzDirection::LeftDown => (-v, -v),
        PtzDirection::RightUp => (v, v),
        PtzDirection::RightDown => (v, -v),
    }
}

pub fn continuous_body((pan, tilt): (i32, i32)) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><PTZData version=\"2.0\" xmlns=\"{}\"><pan>{pan}</pan><tilt>{tilt}</tilt></PTZData>",
        xml::NS
    )
}

pub fn preset_body(id: u32, name: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><PTZPreset version=\"2.0\" xmlns=\"{}\"><enabled>true</enabled><id>{id}</id><presetName>{}</presetName></PTZPreset>",
        xml::NS,
        xml::escape(name)
    )
}

/// The presets a person saved (`PTZPresetList`), in the camera's order.
pub fn parse_presets(text: &str, caps: &Caps) -> Result<PtzPresets, String> {
    let doc = xml::parse(text.trim())?;
    let presets = xml::find_all(doc.root_element(), "PTZPreset")
        .filter(|p| xml::child_bool(*p, "enabled") != Some(false))
        .filter_map(|p| {
            let id = xml::child_u32(p, "id")?;
            (!special(id) && id <= caps.max_presets).then(|| PtzPreset {
                id,
                name: xml::child_text(p, "presetName").map_or_else(|| format!("Preset {id}"), str::to_string),
            })
        })
        .collect();
    Ok(PtzPresets {
        presets,
        max_presets: u16::try_from(usable(caps.max_presets)).unwrap_or(u16::MAX),
        max_name_length: caps.name_length,
    })
}

/// How many presets a person can save among `max` numbers.
fn usable(max: u32) -> u32 {
    (1..=max).filter(|id| !special(*id)).count() as u32
}

/// The lowest free number for a new preset.
pub fn free_id(presets: &PtzPresets, caps: &Caps) -> Option<u32> {
    (1..=caps.max_presets).find(|id| !special(*id) && presets.get(*id).is_none())
}

/// Pan and tilt (tenths of a degree) from `PTZStatus`.
pub fn parse_position(text: &str) -> Option<(i64, i64)> {
    let doc = xml::parse(text.trim()).ok()?;
    let high = xml::find(doc.root_element(), "AbsoluteHigh")?;
    Some((
        xml::child_text(high, "azimuth")?.parse().ok()?,
        xml::child_text(high, "elevation")?.parse().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPS: &str = include_str!("../tests/fixtures/ptz_capabilities.xml");
    const PRESETS: &str = include_str!("../tests/fixtures/ptz_presets.xml");

    #[test]
    fn reads_what_the_channel_can_do() {
        let caps = parse_caps(CAPS).unwrap();
        assert_eq!(
            caps,
            Caps {
                pan_tilt: true,
                zoom: true,
                max_presets: 300,
                name_length: 32
            }
        );
        let hub = caps.hub().unwrap();
        assert!(hub.pan && hub.tilt && hub.zoom && hub.presets && !hub.guard);
        let zoom_only = Caps { pan_tilt: false, ..caps };
        assert_eq!(zoom_only.hub(), None);
        assert_eq!(parse_caps("<ResponseStatus/>"), None);
    }

    #[test]
    fn presets_leave_out_the_domes_own_numbers() {
        let caps = parse_caps(CAPS).unwrap();
        let p = parse_presets(PRESETS, &caps).unwrap();
        assert_eq!(
            p.presets,
            vec![
                PtzPreset {
                    id: 1,
                    name: "Gate".into()
                },
                PtzPreset {
                    id: 3,
                    name: "Garden & Shed".into()
                }
            ]
        );
        assert_eq!(p.max_presets, 272, "300 less the 28 special numbers");
        assert_eq!(free_id(&p, &caps), Some(2));
        assert!(special(94) && special(33) && !special(32) && !special(47));
    }

    #[test]
    fn moves_and_bodies() {
        assert_eq!(velocity(PtzDirection::Left, Some(64)), (-100, 0));
        assert_eq!(velocity(PtzDirection::RightUp, None), (50, 50));
        assert_eq!(velocity(PtzDirection::Down, Some(1)), (0, -1));
        assert!(continuous_body((0, 0)).contains("<pan>0</pan><tilt>0</tilt>"));
        assert!(preset_body(4, "Porch <1>").contains("<id>4</id><presetName>Porch &lt;1&gt;</presetName>"));
        assert_eq!(parse_position(include_str!("../tests/fixtures/ptz_status.xml")), Some((1800, 120)));
    }
}
