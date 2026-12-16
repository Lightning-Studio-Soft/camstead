//! Pan, tilt and presets over the local API (pytapo, MIT). Tapo turns by
//! steps (`motorMove` with relative `x_coord`/`y_coord` in degrees; x to
//! the right, y up), not until told to stop, so a held move is a step every
//! [`STEP_EVERY`] until the hub's stop. Presets are two lists, ids and
//! names (`getPresetConfig`); a new one is saved where the camera points
//! (`addMotorPostion`, the firmware's spelling) and gets the next id.

use std::time::Duration;

use camstead_core::api::PtzDirection;
use serde_json::{Value, json};

/// How often a held move takes a step.
pub const STEP_EVERY: Duration = Duration::from_millis(400);
/// What Tapo keeps (the app's limit).
pub const MAX_PRESETS: u16 = 8;
pub const MAX_NAME: u8 = 32;

/// Degrees a step turns at `speed` (1 slow … 8 fast; none: middling).
pub fn step(speed: Option<u8>) -> i32 {
    match speed.unwrap_or(4).clamp(1, 8) {
        1 => 3,
        2 => 5,
        3 => 8,
        4 => 10,
        5 => 15,
        6 => 20,
        7 => 25,
        _ => 30,
    }
}

/// One step's `motorMove` body.
pub fn move_body(direction: PtzDirection, degrees: i32) -> Value {
    let (x, y) = match direction {
        PtzDirection::Left => (-degrees, 0),
        PtzDirection::Right => (degrees, 0),
        PtzDirection::Up => (0, degrees),
        PtzDirection::Down => (0, -degrees),
        PtzDirection::LeftUp => (-degrees, degrees),
        PtzDirection::RightUp => (degrees, degrees),
        PtzDirection::LeftDown => (-degrees, -degrees),
        PtzDirection::RightDown => (degrees, -degrees),
    };
    json!({ "motor": { "move": { "x_coord": x.to_string(), "y_coord": y.to_string() } } })
}

/// `getPresetConfig`'s presets as (id, name), in the camera's order.
pub fn presets(v: &Value) -> Option<Vec<(u32, String)>> {
    let p = &v["preset"]["preset"];
    let ids = p["id"].as_array()?;
    let names = p["name"].as_array();
    Some(
        ids.iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let id = id
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| id.as_u64().and_then(|n| u32::try_from(n).ok()))?;
                let name = names.and_then(|n| n.get(i)).and_then(Value::as_str).unwrap_or("").to_string();
                Some((id, name))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_and_presets() {
        assert_eq!(
            move_body(PtzDirection::Left, 10),
            json!({ "motor": { "move": { "x_coord": "-10", "y_coord": "0" } } })
        );
        assert_eq!(move_body(PtzDirection::Up, 5)["motor"]["move"]["y_coord"], "5");
        assert_eq!((step(None), step(Some(1)), step(Some(99))), (10, 3, 30));
        let v = json!({ "preset": { "preset": { "id": ["1", "3"], "name": ["Door", "Garden"], "read_only": ["0", "0"] } } });
        assert_eq!(presets(&v), Some(vec![(1, "Door".into()), (3, "Garden".into())]));
        assert_eq!(presets(&json!({})), None);
    }
}
