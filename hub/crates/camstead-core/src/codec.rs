//! The camera's video codec (2026-10-18, ADR 0051): what each of its video
//! encoders sends, and a switch from H.265 to H.264 where the camera takes
//! one (`capabilities.codecSwitch`, `contracts/hub-api.md` → "Video
//! codec"). Phones play H.264 everywhere; many cameras ship with H.265.

use serde::{Deserialize, Serialize};

use crate::api::StreamId;
use crate::driver::DriverError;

/// The codec names on the wire.
pub const H264: &str = "h264";
pub const H265: &str = "h265";

/// `GET /v1/cameras/{id}/codec`, and the answer to a switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraCodec {
    /// The camera's video encoders, largest picture first.
    pub encoders: Vec<VideoEncoder>,
    /// An encoder sends H.265 and can send H.264 instead
    /// (`PUT /v1/cameras/{id}/codec`).
    pub can_switch: bool,
}

/// One of the camera's video encoders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoEncoder {
    /// What it sends: `h264`, `h265`, `jpeg`, or `unknown` (a camera that
    /// doesn't say).
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// What it can send, as the camera lists it (empty: it didn't say).
    pub codecs: Vec<String>,
    /// The hub's stream that comes from it, if one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamId>,
}

impl CameraCodec {
    /// An encoder the hub streams from sends H.265.
    pub fn sends_h265(&self) -> bool {
        self.encoders.iter().any(|e| e.codec == H265)
    }
}

/// `PUT /v1/cameras/{id}/codec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodecRequest {
    /// Only `h264`: every H.265 encoder that can switches to it.
    pub codec: String,
}

impl CodecRequest {
    pub fn check(&self) -> Result<(), DriverError> {
        if self.codec == H264 {
            Ok(())
        } else {
            Err(DriverError::InvalidSetting("the hub switches cameras to h264 only".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_switch_to_h264_is_asked_for() {
        assert!(CodecRequest { codec: "h264".into() }.check().is_ok());
        assert!(CodecRequest { codec: "h265".into() }.check().is_err());
        let c = CameraCodec {
            encoders: vec![VideoEncoder {
                codec: H265.into(),
                width: 3840,
                height: 2160,
                fps: 15,
                codecs: vec![H264.into(), H265.into()],
                stream: Some(StreamId::Main),
            }],
            can_switch: true,
        };
        assert!(c.sends_h265());
    }
}
