//! The camera types the Camstead driver protocol carries
//! (`contracts/driver-protocol.md`): capabilities, streams, PTZ and light
//! requests, detection kinds, and the errors a driver returns.
//!
//! The hub's `camstead-core` re-exports them where they always were
//! (`camstead_core::api`, `camstead_core::admin`, `camstead_core::driver`),
//! and the driver SDK (`camstead-driver-sdk`) re-exports them to drivers.
//! Apache-2.0 whatever the hub's licence, so a driver built on the SDK
//! links only permissive code (`camstead-driver-kit/tests/licences.rs`).
//! Keep it to plain types: nothing of the hub's own logic goes here.

pub mod api;
pub mod driver;

pub use api::{
    AdminCaps, Capabilities, Detection, DeviceChannel, DeviceChannels, DeviceKind, LightRequest, LightState, PtzCaps, PtzDirection,
    PtzRequest, StreamId, StreamInfo,
};
pub use driver::{Discovered, DriverError, MakerCloudError, StreamSource};

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn capabilities_keep_the_hub_api_shape() {
        assert_eq!(
            serde_json::to_value(Capabilities::default()).unwrap(),
            json!({ "ptz": null, "siren": false, "light": false, "talk": false, "snapshot": false, "detections": [] })
        );
        let caps = Capabilities {
            ptz: Some(PtzCaps {
                pan: true,
                ..PtzCaps::default()
            }),
            detections: vec![Detection::Person, Detection::Cry],
            admin: AdminCaps {
                wifi: true,
                ..AdminCaps::default()
            },
            cloud_video: Some("ring".into()),
            ..Capabilities::default()
        };
        let v = serde_json::to_value(&caps).unwrap();
        assert_eq!(
            v,
            json!({
                "ptz": { "pan": true, "tilt": false, "zoom": false, "presets": false },
                "siren": false, "light": false, "talk": false, "snapshot": false,
                "detections": ["person", "cry"],
                "admin": { "wifi": true },
                "cloudVideo": "ring"
            })
        );
        assert_eq!(serde_json::from_value::<Capabilities>(v).unwrap(), caps);
    }

    #[test]
    fn requests_and_ids_read_as_on_the_wire() {
        assert_eq!(
            serde_json::to_value(PtzRequest::Move {
                direction: PtzDirection::LeftUp,
                speed: Some(5)
            })
            .unwrap(),
            json!({ "action": "move", "direction": "leftUp", "speed": 5 })
        );
        assert_eq!(serde_json::to_value(PtzRequest::Stop).unwrap(), json!({ "action": "stop" }));
        assert_eq!(
            serde_json::to_value(LightState {
                on: true,
                brightness: None
            })
            .unwrap(),
            json!({ "on": true })
        );
        assert_eq!(serde_json::to_value(StreamId::Sub).unwrap(), json!("sub"));
        for d in Detection::ALL {
            assert_eq!(Detection::parse(d.as_str()), Some(d));
            assert_eq!(serde_json::to_value(d).unwrap(), json!(d.as_str()));
        }
        assert_eq!(Detection::parse("package"), None);
    }

    #[test]
    fn errors_say_what_happened_without_secrets() {
        assert_eq!(
            DriverError::LockedOut(Some(61)).to_string(),
            "camera locked out the hub's address after wrong passwords (about 2 min left)"
        );
        assert_eq!(
            DriverError::maker("ring", MakerCloudError::CodeWrong).to_string(),
            "ring: the maker refused that code"
        );
        let source = StreamSource {
            url: "rtsp://10.0.0.2/live".into(),
            username: "admin".into(),
            password: "hunter2".into(),
        };
        assert!(!format!("{source:?}").contains("hunter2"));
    }
}
