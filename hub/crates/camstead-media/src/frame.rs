use std::sync::Arc;
use std::time::Instant;

/// The video codec a stream sends (ADR 0049). Frames are passed through as
/// the camera encoded them, never transcoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VideoCodec {
    #[default]
    H264,
    H265,
}

impl VideoCodec {
    /// As the API's `StreamInfo.codec` says it: `h264`, `h265`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::H265 => "h265",
        }
    }

    /// For people: `H.264`, `H.265`.
    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::H265 => "H.265",
        }
    }

    /// From an RTSP encoding name or an API codec (`h264`, `H265`, `hevc`,
    /// `avc`…); `None` for anything else (MJPEG, MPEG-4).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().replace(['.', '-', ' '], "").as_str() {
            "h264" | "avc" | "avc1" => Some(Self::H264),
            "h265" | "hevc" | "hvc1" | "hev1" => Some(Self::H265),
            _ => None,
        }
    }
}

impl std::fmt::Display for VideoCodec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// One video access unit, ready for WebRTC (Annex B, parameter sets before
/// keyframes: SPS/PPS for H.264, VPS/SPS/PPS for H.265).
#[derive(Debug, Clone)]
pub struct VideoFrame {
    /// Increasing per source, across reconnects.
    pub seq: u64,
    pub data: Arc<[u8]>,
    /// An IDR (H.264) or an IRAP picture (H.265): decoding can start here.
    pub keyframe: bool,
    /// Camera timestamp, 90 kHz. Restarts after a reconnect (see `discontinuity`).
    pub ts90k: u64,
    pub received: Instant,
    /// First frame after the source reconnected: timestamps don't follow on.
    pub discontinuity: bool,
    /// The RTSP session it came in (one per connection, counted per
    /// source): audio of the same session shares its clock.
    pub session: u32,
    pub codec: VideoCodec,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec_names() {
        assert_eq!(VideoCodec::from_name("h264"), Some(VideoCodec::H264));
        assert_eq!(VideoCodec::from_name("H.265"), Some(VideoCodec::H265));
        assert_eq!(VideoCodec::from_name("HEVC"), Some(VideoCodec::H265));
        assert_eq!(VideoCodec::from_name("jpeg"), None);
        assert_eq!(VideoCodec::H265.as_str(), "h265");
        assert_eq!(VideoCodec::H265.to_string(), "H.265");
    }
}
