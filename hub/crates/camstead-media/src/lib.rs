//! Camstead media engine: RTSP in (retina), last-GOP cache, WebRTC out (str0m).
//! No transcoding: frames are passed through as the camera encoded them.

pub mod audio;
pub mod engine;
pub mod frame;
pub mod gop;
pub mod h264;
pub mod h265;
pub mod mp4;
mod pacer;
pub mod source;
pub mod sps;
pub mod webrtc;

pub use engine::{EngineConfig, MediaEngine, SourceKey};
pub use frame::{VideoCodec, VideoFrame};
pub use source::{Source, SourceConfig, SourceState, StreamParams};
pub use webrtc::{API_CHANNEL, TunnelEvent, WebRtcError};
