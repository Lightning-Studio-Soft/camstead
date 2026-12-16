//! PTZ over `ptz.cgi` (HTTP API §8.1): moves and their stop, presets, the
//! position, what the channel's protocol can do. Channels are 1-based here.
//!
//! A move runs until its stop, which names the same code. Diagonals carry
//! the speed in both `arg1` (vertical) and `arg2` (horizontal), straight
//! moves in `arg2` alone; speeds are 1–8.

use camstead_core::api::{PtzCaps, PtzDirection};

use crate::kv::{Table, enc};

/// What the channel's PTZ protocol says (`getCurrentProtocolCaps`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caps {
    pub pan: bool,
    pub tilt: bool,
    pub zoom: bool,
    pub preset_min: u32,
    pub preset_max: u32,
}

impl Caps {
    pub fn parse(t: &Table) -> Self {
        let b = |k: &str| t.bool(&format!("caps.{k}")).unwrap_or(false);
        let n = |k: &str| t.int(&format!("caps.{k}")).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
        Self {
            pan: b("Pan"),
            // Sic: the HTTP API spells tilt `Tile`.
            tilt: b("Tile") || b("Tilt"),
            zoom: b("Zoom"),
            preset_min: n("PresetMin").max(1),
            preset_max: n("PresetMax"),
        }
    }

    pub fn moves(&self) -> bool {
        self.pan || self.tilt || self.zoom
    }

    pub fn to_caps(self) -> Option<PtzCaps> {
        self.moves().then_some(PtzCaps {
            pan: self.pan,
            tilt: self.tilt,
            zoom: self.zoom,
            presets: self.preset_max >= self.preset_min,
            ..Default::default()
        })
    }
}

/// The hub's speed (1–64) as Dahua's (1–8).
pub fn speed(speed: Option<u8>) -> u8 {
    let s = speed.unwrap_or(32).clamp(1, 64);
    (s - 1) / 8 + 1
}

/// A move: its code and `(arg1, arg2)`.
pub fn move_args(direction: PtzDirection, speed: u8) -> (&'static str, u8, u8) {
    match direction {
        PtzDirection::Up => ("Up", 0, speed),
        PtzDirection::Down => ("Down", 0, speed),
        PtzDirection::Left => ("Left", 0, speed),
        PtzDirection::Right => ("Right", 0, speed),
        PtzDirection::LeftUp => ("LeftUp", speed, speed),
        PtzDirection::RightUp => ("RightUp", speed, speed),
        PtzDirection::LeftDown => ("LeftDown", speed, speed),
        PtzDirection::RightDown => ("RightDown", speed, speed),
    }
}

pub fn start_query(channel: u32, code: &str, arg1: u32, arg2: u32) -> String {
    format!("/cgi-bin/ptz.cgi?action=start&channel={channel}&code={code}&arg1={arg1}&arg2={arg2}&arg3=0")
}

pub fn stop_query(channel: u32, code: &str) -> String {
    format!("/cgi-bin/ptz.cgi?action=stop&channel={channel}&code={code}&arg1=0&arg2=0&arg3=0")
}

pub fn goto_query(channel: u32, preset: u32) -> String {
    start_query(channel, "GotoPreset", 0, preset)
}

/// Saves where the camera points now as preset `preset`.
pub fn save_query(channel: u32, preset: u32) -> String {
    start_query(channel, "SetPreset", 0, preset)
}

pub fn clear_query(channel: u32, preset: u32) -> String {
    start_query(channel, "ClearPreset", 0, preset)
}

/// A preset's name (§8.1.6 "Configuring Preset Name"; its position stays).
pub fn name_query(channel: u32, preset: u32, name: &str) -> String {
    format!(
        "/cgi-bin/ptz.cgi?action=SetPreset&channel={channel}&arg1={preset}&arg2={}",
        enc(name)
    )
}

/// `getPresets`: `(number, name)` in the camera's order.
pub fn presets(t: &Table) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = t
        .indexes("presets")
        .into_iter()
        .filter_map(|i| {
            let n = t
                .int(&format!("presets[{i}].Index"))
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| *v > 0)?;
            let name = t.get(&format!("presets[{i}].Name")).map(str::trim).filter(|s| !s.is_empty());
            Some((n, name.map_or_else(|| format!("Preset {n}"), str::to_string)))
        })
        .collect();
    out.dedup_by_key(|(n, _)| *n);
    out
}

/// `getStatus`'s pan and tilt in tenths of a degree: `status.Postion[0]=91.6`
/// (sic, rroller/dahua's capture) or `status.Position=120,12,2`.
pub fn position(t: &Table) -> Option<(i64, i64)> {
    let tenths = |s: &str| {
        s.trim()
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(|f| (f * 10.0).round() as i64)
    };
    for key in ["status.Position", "status.Postion"] {
        if let (Some(p), Some(q)) = (t.get(&format!("{key}[0]")), t.get(&format!("{key}[1]"))) {
            return Some((tenths(p)?, tenths(q)?));
        }
        if let Some(v) = t.get(key) {
            let mut parts = v.trim_matches(['[', ']']).split(',');
            let p = tenths(parts.next()?)?;
            let q = tenths(parts.next()?)?;
            return Some((p, q));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_and_speeds() {
        let c = Caps::parse(&Table::parse(
            "caps.Pan=true\ncaps.Tile=true\ncaps.Zoom=false\ncaps.PresetMax=255\ncaps.PresetMin=1\n",
        ));
        assert_eq!(
            c.to_caps().unwrap(),
            PtzCaps {
                pan: true,
                tilt: true,
                zoom: false,
                presets: true,
                ..Default::default()
            }
        );
        assert!(
            Caps::parse(&Table::parse("caps.Pan=false\ncaps.Tile=false\ncaps.Zoom=false\n"))
                .to_caps()
                .is_none()
        );
        assert_eq!(
            (speed(Some(1)), speed(Some(8)), speed(Some(9)), speed(Some(64)), speed(None)),
            (1, 1, 2, 8, 4)
        );
        assert_eq!(move_args(PtzDirection::Left, 4), ("Left", 0, 4));
        assert_eq!(move_args(PtzDirection::RightUp, 3), ("RightUp", 3, 3));
        assert_eq!(
            stop_query(1, "Left"),
            "/cgi-bin/ptz.cgi?action=stop&channel=1&code=Left&arg1=0&arg2=0&arg3=0"
        );
        assert_eq!(
            goto_query(2, 5),
            "/cgi-bin/ptz.cgi?action=start&channel=2&code=GotoPreset&arg1=0&arg2=5&arg3=0"
        );
        assert_eq!(
            name_query(1, 3, "Front door"),
            "/cgi-bin/ptz.cgi?action=SetPreset&channel=1&arg1=3&arg2=Front%20door"
        );
    }

    #[test]
    fn presets_and_position() {
        let t = Table::parse("presets[0].Index=1\npresets[0].Name=Gate\npresets[0].Type=0\npresets[1].Index=4\npresets[1].Name=\n");
        assert_eq!(presets(&t), vec![(1, "Gate".to_string()), (4, "Preset 4".to_string())]);
        assert_eq!(
            position(&Table::parse("status.Postion[0]=91.600000\nstatus.Postion[1]=-2.600000\n")),
            Some((916, -26))
        );
        assert_eq!(position(&Table::parse("status.Position=120,12,2\n")), Some((1200, 120)));
        assert_eq!(position(&Table::parse("status.MoveStatus=Idle\n")), None);
    }
}
