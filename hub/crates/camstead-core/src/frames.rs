//! Streams that aren't RTSP (ADR 0059). A driver whose cameras stream over a
//! protocol of their maker's gives the media engine a [`FrameSource`], in
//! one of two ways:
//!
//! - **By link scheme**, for a whole brand: its factory lists it
//!   ([`DriverFactory::frame_sources`](crate::driver::DriverFactory::frame_sources)),
//!   and every link of that scheme goes through it (Tapo's encrypted
//!   stream on TCP 8800, `tapo://…`). The link and the login the driver
//!   gives ([`StreamSource`]) carry all a connection needs.
//! - **By camera**: the driver hands its own
//!   ([`CameraDriver::frame_source`](crate::driver::CameraDriver::frame_source)),
//!   which may hold that camera's state (a maker account, keys fetched
//!   on each connect: Xiaomi and eufy, ADR 0060). It wins over the
//!   link's scheme.
//!
//! The engine then asks it for pictures and sound instead of dialling RTSP,
//! one [`FrameSource::open`] per connection of one stream; everything after
//! that is the same: the GOP cache, parameter sets read from the SPS, the
//! 8 s stall, the retry loop (its backoff, `retry_now`, its 30-minute hold
//! on a refused login), privacy, single-stream mode, viewers, recording,
//! exports and time lapse.
//!
//! A source hands over what a camera's own encoder made, never transcoded:
//! H.264 or H.265 access units in Annex B (parameter sets in band), and
//! G.711 (8 to 48 kHz, mono or stereo) or AAC-LC as the camera sent it.

use std::fmt;

use async_trait::async_trait;
use bytes::Bytes;
use futures::stream::BoxStream;

use crate::api::StreamId;
use crate::driver::StreamSource;

/// A picture's codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameCodec {
    H264,
    H265,
}

/// Sound's codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundCodec {
    /// G.711 A-law.
    Pcma,
    /// G.711 µ-law.
    Pcmu,
    /// AAC-LC, one raw access unit per [`MediaUnit::Audio`] (no ADTS header).
    Aac,
}

/// What a source's sound is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SoundFormat {
    pub codec: SoundCodec,
    /// Samples per second (8000 for most G.711; Tapo's newer firmware sends
    /// µ-law at 16000).
    pub rate: u32,
    pub channels: u8,
    /// AAC's AudioSpecificConfig; empty for G.711.
    pub asc: Vec<u8>,
}

impl SoundFormat {
    /// G.711, mono.
    pub fn g711(codec: SoundCodec, rate: u32) -> Self {
        Self {
            codec,
            rate,
            channels: 1,
            asc: Vec::new(),
        }
    }
}

impl MediaUnit {
    /// A unit stamped in milliseconds on the camera's clock (a protocol that
    /// counts so), on the engine's 90 kHz one.
    pub fn ms_to_90k(ms: u64) -> u64 {
        ms.saturating_mul(90)
    }
}

/// One unit of a stream, in the order it came.
#[derive(Clone, PartialEq)]
pub enum MediaUnit {
    /// One picture: an access unit in Annex B (start codes before each NAL
    /// unit), the parameter sets in band before keyframes.
    Video {
        codec: FrameCodec,
        data: Bytes,
        /// When it's decoded, on a 90 kHz clock that only goes forward within
        /// one [`FrameSource::open`] (the source unwraps its protocol's
        /// own clock). Sound counts on the same clock.
        ts90k: u64,
    },
    /// Sound as the camera sent it: G.711 bytes, or one AAC access unit.
    Audio { format: SoundFormat, data: Bytes, ts90k: u64 },
}

impl fmt::Debug for MediaUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Video { codec, data, ts90k } => f
                .debug_struct("Video")
                .field("codec", codec)
                .field("bytes", &data.len())
                .field("ts90k", ts90k)
                .finish(),
            Self::Audio { format, data, ts90k } => f
                .debug_struct("Audio")
                .field("codec", &format.codec)
                .field("bytes", &data.len())
                .field("ts90k", ts90k)
                .finish(),
        }
    }
}

/// Why a source's connection failed or ended. Never carries a password.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// The camera refused the login: the engine waits 30 minutes before the
    /// next try, as after an RTSP 401 (cameras lock the client out after a
    /// few).
    #[error("login refused: {0}")]
    Refused(String),
    /// The camera locks every login out for a while (Tapo's "device
    /// blocked"): the seconds it said, when it did. Held like a refusal.
    #[error("the camera locked out logins{}", locked_for(*.0))]
    LockedOut(Option<u32>),
    /// This camera, or this stream, isn't one the source speaks (its model,
    /// its transport): another try won't help soon, so the engine waits 30
    /// minutes, as after a refusal (new settings start over at once).
    #[error("not supported: {0}")]
    Unsupported(String),
    /// Anything else (the camera or the maker's servers didn't answer, the
    /// connection broke): tried again after the usual backoff.
    #[error("{0}")]
    Failed(String),
}

fn locked_for(secs: Option<u32>) -> String {
    match secs {
        Some(s) => format!(" for {s} s"),
        None => String::new(),
    }
}

/// A protocol the engine can pull a stream through, other than RTSP.
#[async_trait]
pub trait FrameSource: Send + Sync {
    /// The link scheme it serves when a factory lists it (`tapo` for
    /// `tapo://…`). A camera's own source is called this in the log.
    fn scheme(&self) -> &str;

    /// One connection to `stream`, at the link and with the login the
    /// driver gave for it (`source`, from
    /// [`CameraDriver::stream_source`](crate::driver::CameraDriver::stream_source)):
    /// units until it ends (`None`, or an error). Logging in is part of it,
    /// so a refusal comes back here as [`FrameError::Refused`]. The engine
    /// gives it 20 s to return; it reconnects after an error or the end, and
    /// drops the stream when nobody needs it.
    async fn open(&self, stream: StreamId, source: &StreamSource) -> Result<BoxStream<'static, Result<MediaUnit, FrameError>>, FrameError>;
}

/// The scheme of `url` (`tapo` for `tapo://h/…`), lower case.
pub fn scheme_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    (!scheme.is_empty() && !rest.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
        .then(|| scheme.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes_are_read_from_links() {
        assert_eq!(scheme_of("tapo://192.168.1.20:8800/stream?channel=0").as_deref(), Some("tapo"));
        assert_eq!(scheme_of(" RTSP://h/x").as_deref(), Some("rtsp"));
        assert_eq!(scheme_of("no scheme"), None);
        assert_eq!(scheme_of("://h"), None);
        assert_eq!(
            FrameError::LockedOut(Some(1700)).to_string(),
            "the camera locked out logins for 1700 s"
        );
        assert_eq!(MediaUnit::ms_to_90k(40), 3600);
        let unit = MediaUnit::Audio {
            format: SoundFormat::g711(SoundCodec::Pcma, 8000),
            data: Bytes::from_static(&[0xd5; 320]),
            ts90k: 3600,
        };
        assert!(format!("{unit:?}").contains("bytes: 320"));
    }
}
