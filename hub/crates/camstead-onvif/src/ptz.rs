//! PTZ (`ver20/ptz`): continuous moves at the hub's speeds, stop, presets
//! (list, go to, save, rename, remove), the home position, and what the
//! camera's PTZ node can do.
//!
//! ONVIF names presets by a token the camera chooses (`1`, `Preset_3`, a
//! GUID); the hub's API names them by a number. A token that is a plain
//! number is that number; any other gets a stable one from its hash with
//! the top bit set ([`preset_id`]), so the two never meet.

use camstead_core::api::{PtzCaps, PtzDirection};

use crate::soap::{self, Client, PTZ, SCHEMA, SoapError};

/// The hub's PTZ speeds run 1–64 (`contracts/hub-api.md`); ONVIF's
/// velocities run to 1.
pub const DEFAULT_SPEED: u8 = 32;

/// The longest preset name the hub sends: ONVIF gives no limit, and 32
/// bytes is what the brands that say keep (Hikvision, Reolink).
pub const MAX_NAME: u8 = 32;

/// What `GetNodes` says the camera can do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    pub caps: PtzCaps,
    /// How many presets it keeps (0: none).
    pub max_presets: u16,
    /// It has a home position (`GotoHomePosition`, `SetHomePosition`).
    pub home: bool,
}

pub fn parse_node(xml: &str) -> Result<Node, SoapError> {
    let doc = soap::parse(xml)?;
    let r = doc.root();
    let has = |name: &str| soap::find(r, name).is_some();
    let pan_tilt = has("ContinuousPanTiltVelocitySpace");
    let max_presets = soap::text(r, "MaximumNumberOfPresets")
        .and_then(|t| t.parse::<u32>().ok())
        .map_or(0, |n| u16::try_from(n).unwrap_or(u16::MAX));
    let home = soap::text(r, "HomeSupported").is_some_and(|t| t == "true" || t == "1");
    Ok(Node {
        caps: PtzCaps {
            pan: pan_tilt,
            tilt: pan_tilt,
            zoom: has("ContinuousZoomVelocitySpace"),
            presets: max_presets > 0,
            guard: home,
            ..Default::default()
        },
        max_presets,
        home,
    })
}

/// What `GetNodes` says the camera can move.
pub fn parse_nodes(xml: &str) -> Result<PtzCaps, SoapError> {
    parse_node(xml).map(|n| PtzCaps { guard: false, ..n.caps })
}

/// `(x, y)` velocities for a direction at `speed` (1–64): right and up are
/// positive.
pub fn velocity(direction: PtzDirection, speed: Option<u8>) -> (f32, f32) {
    let v = f32::from(speed.unwrap_or(DEFAULT_SPEED).clamp(1, 64)) / 64.0;
    match direction {
        PtzDirection::Left => (-v, 0.0),
        PtzDirection::Right => (v, 0.0),
        PtzDirection::Up => (0.0, v),
        PtzDirection::Down => (0.0, -v),
        PtzDirection::LeftUp => (-v, v),
        PtzDirection::LeftDown => (-v, -v),
        PtzDirection::RightUp => (v, v),
        PtzDirection::RightDown => (v, -v),
    }
}

pub fn continuous_move_body(profile: &str, (x, y): (f32, f32)) -> String {
    format!(
        "<ContinuousMove xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken><Velocity>\
         <PanTilt xmlns=\"{SCHEMA}\" x=\"{x:.3}\" y=\"{y:.3}\"/></Velocity></ContinuousMove>",
        soap::escape(profile)
    )
}

pub fn stop_body(profile: &str) -> String {
    format!(
        "<Stop xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken><PanTilt>true</PanTilt><Zoom>true</Zoom></Stop>",
        soap::escape(profile)
    )
}

pub fn goto_preset_body(profile: &str, preset: &str) -> String {
    format!(
        "<GotoPreset xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken><PresetToken>{}</PresetToken></GotoPreset>",
        soap::escape(profile),
        soap::escape(preset)
    )
}

pub fn presets_body(profile: &str) -> String {
    format!(
        "<GetPresets xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken></GetPresets>",
        soap::escape(profile)
    )
}

/// `SetPreset`: a new preset where the camera points (no token), or that
/// preset saved again here under `name`.
pub fn set_preset_body(profile: &str, name: &str, token: Option<&str>) -> String {
    let token = token
        .map(|t| format!("<PresetToken>{}</PresetToken>", soap::escape(t)))
        .unwrap_or_default();
    format!(
        "<SetPreset xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken><PresetName>{}</PresetName>{token}</SetPreset>",
        soap::escape(profile),
        soap::escape(name)
    )
}

pub fn remove_preset_body(profile: &str, token: &str) -> String {
    format!(
        "<RemovePreset xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken><PresetToken>{}</PresetToken></RemovePreset>",
        soap::escape(profile),
        soap::escape(token)
    )
}

pub fn goto_home_body(profile: &str) -> String {
    format!(
        "<GotoHomePosition xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken></GotoHomePosition>",
        soap::escape(profile)
    )
}

pub fn set_home_body(profile: &str) -> String {
    format!(
        "<SetHomePosition xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken></SetHomePosition>",
        soap::escape(profile)
    )
}

pub fn status_body(profile: &str) -> String {
    format!(
        "<GetStatus xmlns=\"{PTZ}\"><ProfileToken>{}</ProfileToken></GetStatus>",
        soap::escape(profile)
    )
}

/// A saved position as the camera lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub token: String,
    pub name: String,
}

/// The presets in a `GetPresetsResponse`, in the camera's order. A preset
/// without a name gets its token as one; Hikvision lists every slot, so
/// those named nothing and placed nowhere are left out.
pub fn parse_presets(xml: &str) -> Result<Vec<Preset>, SoapError> {
    let doc = soap::parse(xml)?;
    Ok(soap::find_all(doc.root(), "Preset")
        .filter_map(|p| {
            let token = p.attribute("token")?.trim();
            let name = p
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "Name")
                .and_then(|n| n.text())
                .map(str::trim)
                .unwrap_or("");
            let placed = soap::find(p, "PTZPosition").is_some();
            (!token.is_empty() && (placed || !name.is_empty())).then(|| Preset {
                token: token.to_string(),
                name: if name.is_empty() { token.to_string() } else { name.to_string() },
            })
        })
        .collect())
}

/// The token in a `SetPresetResponse`.
pub fn parse_preset_token(xml: &str) -> Result<String, SoapError> {
    let doc = soap::parse(xml)?;
    soap::text(doc.root(), "PresetToken")
        .map(str::to_string)
        .ok_or_else(|| SoapError::Invalid("no preset token".into()))
}

/// Whether `GetStatus` says nothing moves (`IDLE` for pan, tilt and zoom;
/// none said: unknown).
pub fn parse_idle(xml: &str) -> Result<Option<bool>, SoapError> {
    let doc = soap::parse(xml)?;
    let Some(status) = soap::find(doc.root(), "MoveStatus") else {
        return Ok(None);
    };
    let states: Vec<&str> = status
        .children()
        .filter(|n| n.is_element())
        .filter_map(|n| n.text())
        .map(str::trim)
        .collect();
    if states.is_empty() {
        return Ok(None);
    }
    Ok(Some(states.iter().all(|s| s.eq_ignore_ascii_case("IDLE"))))
}

/// The hub's number for a preset token: the token itself when it's a plain
/// number below 2³¹ (no leading zero), else a hash of it with the top bit
/// set (FNV-1a, stable across restarts and lists).
pub fn preset_id(token: &str) -> u32 {
    if let Ok(n) = token.parse::<u32>()
        && n < 0x8000_0000
        && n.to_string() == token
    {
        return n;
    }
    let mut h: u32 = 0x811c_9dc5;
    for b in token.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h | 0x8000_0000
}

/// A free number for a camera that wants a token in `SetPreset` (some
/// don't make one): the lowest from 1 that no preset uses.
pub fn free_token(presets: &[Preset], max: u16) -> Option<String> {
    (1..=u32::from(max.max(1)))
        .find(|n| !presets.iter().any(|p| p.token == n.to_string()))
        .map(|n| n.to_string())
}

pub async fn node(client: &Client, ptz: &str) -> Result<Node, SoapError> {
    parse_node(&client.call(ptz, &format!("<GetNodes xmlns=\"{PTZ}\"/>")).await?)
}

pub async fn nodes(client: &Client, ptz: &str) -> Result<PtzCaps, SoapError> {
    node(client, ptz).await.map(|n| PtzCaps { guard: false, ..n.caps })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_become_velocities() {
        assert_eq!(velocity(PtzDirection::Left, None), (-0.5, 0.0));
        assert_eq!(velocity(PtzDirection::RightUp, Some(64)), (1.0, 1.0));
        assert_eq!(velocity(PtzDirection::Down, Some(0)), (0.0, -1.0 / 64.0), "at least the slowest");
        assert_eq!(velocity(PtzDirection::LeftDown, Some(200)), (-1.0, -1.0));
        let body = continuous_move_body("000", velocity(PtzDirection::Up, Some(16)));
        assert!(body.contains(r#"x="0.000" y="0.250""#), "{body}");
        assert!(stop_body("000").contains("<PanTilt>true</PanTilt><Zoom>true</Zoom>"));
        assert!(goto_preset_body("000", "3").contains("<PresetToken>3</PresetToken>"));
    }

    #[test]
    fn what_the_node_can_do() {
        // The shape of the E1 Pro's GetNodes: pan and tilt, 64 presets, no zoom.
        let xml = r#"<Envelope><Body><GetNodesResponse><PTZNode token="000"><SupportedPTZSpaces><ContinuousPanTiltVelocitySpace><URI>http://www.onvif.org/ver10/tptz/PanTiltSpaces/VelocityGenericSpace</URI></ContinuousPanTiltVelocitySpace></SupportedPTZSpaces><MaximumNumberOfPresets>64</MaximumNumberOfPresets><HomeSupported>false</HomeSupported></PTZNode></GetNodesResponse></Body></Envelope>"#;
        assert_eq!(
            parse_nodes(xml).unwrap(),
            PtzCaps {
                pan: true,
                tilt: true,
                zoom: false,
                presets: true,
                ..Default::default()
            }
        );
        let node = parse_node(xml).unwrap();
        assert_eq!((node.max_presets, node.home, node.caps.guard), (64, false, false));
        let home = parse_node(&xml.replace("<HomeSupported>false", "<HomeSupported>true")).unwrap();
        assert!(home.home && home.caps.guard);
        assert_eq!(parse_nodes("<a/>").unwrap(), PtzCaps::default());
    }

    #[test]
    fn presets_as_the_camera_lists_them() {
        // ONVIF PTZ spec's GetPresetsResponse shape; Hikvision-style empty
        // slots (no name, no position) are left out.
        let xml = r#"<env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema"><env:Body><tptz:GetPresetsResponse><tptz:Preset token="1"><tt:Name>Gate</tt:Name><tt:PTZPosition><tt:PanTilt x="0.1" y="-0.2" space="http://www.onvif.org/ver10/tptz/PanTiltSpaces/PositionGenericSpace"/></tt:PTZPosition></tptz:Preset><tptz:Preset token="Preset_7"><tt:Name>Drive</tt:Name><tt:PTZPosition><tt:PanTilt x="0.5" y="0"/></tt:PTZPosition></tptz:Preset><tptz:Preset token="3"><tt:PTZPosition><tt:PanTilt x="0" y="0"/></tt:PTZPosition></tptz:Preset><tptz:Preset token="4"></tptz:Preset></tptz:GetPresetsResponse></env:Body></env:Envelope>"#;
        let presets = parse_presets(xml).unwrap();
        assert_eq!(
            presets,
            vec![
                Preset {
                    token: "1".into(),
                    name: "Gate".into()
                },
                Preset {
                    token: "Preset_7".into(),
                    name: "Drive".into()
                },
                Preset {
                    token: "3".into(),
                    name: "3".into()
                },
            ]
        );
        assert_eq!(free_token(&presets, 255).as_deref(), Some("2"));
        assert_eq!(free_token(&presets[..1], 1), None);
        let set = r#"<Envelope><Body><SetPresetResponse><PresetToken>Preset_8</PresetToken></SetPresetResponse></Body></Envelope>"#;
        assert_eq!(parse_preset_token(set).unwrap(), "Preset_8");
        assert!(set_preset_body("p", "A&B", None).contains("<PresetName>A&amp;B</PresetName></SetPreset>"));
        assert!(set_preset_body("p", "x", Some("7")).contains("<PresetToken>7</PresetToken>"));
        assert!(remove_preset_body("p", "7").contains("<RemovePreset"));
        assert!(goto_home_body("p").contains("<GotoHomePosition"));
        assert!(set_home_body("p").contains("<SetHomePosition"));
    }

    #[test]
    fn tokens_get_numbers_that_stay() {
        assert_eq!(preset_id("1"), 1);
        assert_eq!(preset_id("300"), 300);
        // Not a plain number: hashed, top bit set, the same every time.
        let a = preset_id("Preset_7");
        assert!(a >= 0x8000_0000);
        assert_eq!(a, preset_id("Preset_7"));
        assert_ne!(a, preset_id("Preset_8"));
        assert!(preset_id("007") >= 0x8000_0000, "007 isn't 7");
        assert!(preset_id("4294967295") >= 0x8000_0000);
    }

    #[test]
    fn the_camera_says_when_it_stopped() {
        let idle = r#"<Envelope><Body><GetStatusResponse><PTZStatus><MoveStatus><PanTilt>IDLE</PanTilt><Zoom>IDLE</Zoom></MoveStatus></PTZStatus></GetStatusResponse></Body></Envelope>"#;
        assert_eq!(parse_idle(idle).unwrap(), Some(true));
        assert_eq!(parse_idle(&idle.replacen("IDLE", "MOVING", 1)).unwrap(), Some(false));
        assert_eq!(parse_idle("<a/>").unwrap(), None);
    }
}
