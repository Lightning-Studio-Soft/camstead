//! A driver's [`FeedOpener`] as the media engine's frame source (ADR 0059's
//! `camstead_core::frames`, ADR 0060): the driver hands it to the hub
//! (`CameraDriver::frame_source`), and the engine opens one feed per
//! connection of a stream, when it starts that stream. What the feed gives
//! goes to the engine as it came: access units, G.711 or AAC-LC, the
//! camera's millisecond clock on the engine's 90 kHz one.
//!
//! Its errors become the engine's: the maker refusing the account is a
//! refused login (held 30 minutes), a camera the driver doesn't speak waits
//! as long, and the maker's servers or the camera not answering is tried
//! again on the usual backoff.

use std::sync::Arc;

use async_trait::async_trait;
use camstead_core::api::StreamId;
use camstead_core::driver::StreamSource;
use camstead_core::frames::{FrameCodec, FrameError, FrameSource, MediaUnit, SoundCodec, SoundFormat};
use futures::stream::BoxStream;

use crate::feed::{AudioCodec, FeedError, FeedOpener, Unit, UnitSource, VideoCodec};

/// One camera's streams, opened through its driver's [`FeedOpener`].
pub struct FeedFrames {
    name: String,
    opener: Arc<dyn FeedOpener>,
}

impl FeedFrames {
    /// `name`: the driver's (`xiaomi`), for the log and the links.
    pub fn new(name: &str, opener: Arc<dyn FeedOpener>) -> Arc<Self> {
        Arc::new(Self {
            name: name.to_string(),
            opener,
        })
    }

    /// What `CameraDriver::stream_source` gives for `stream` of the camera
    /// at `host`: a link the log and the app can show (`xiaomi://host/sub`),
    /// with no login (the driver holds the account).
    pub fn link(&self, host: &str, stream: StreamId) -> StreamSource {
        StreamSource {
            url: format!("{}://{host}/{}", self.name, stream.as_str()),
            username: String::new(),
            password: String::new(),
        }
    }
}

#[async_trait]
impl FrameSource for FeedFrames {
    fn scheme(&self) -> &str {
        &self.name
    }

    async fn open(
        &self,
        stream: StreamId,
        _source: &StreamSource,
    ) -> Result<BoxStream<'static, Result<MediaUnit, FrameError>>, FrameError> {
        let feed = self.opener.open(stream).await.map_err(frame_error)?;
        Ok(Box::pin(futures::stream::unfold(
            Some(feed),
            |feed: Option<Box<dyn UnitSource>>| async move {
                let mut feed = feed?;
                match feed.next().await {
                    Ok(unit) => Some((Ok(media_unit(unit)), Some(feed))),
                    // The connection ends with its error; the engine connects again.
                    Err(e) => Some((Err(frame_error(e)), None)),
                }
            },
        )))
    }
}

/// A feed's error as the engine's.
pub fn frame_error(e: FeedError) -> FrameError {
    match e {
        FeedError::Refused => FrameError::Refused(e.to_string()),
        FeedError::Unsupported(m) => FrameError::Unsupported(m),
        e @ (FeedError::CloudDown(_) | FeedError::Camera(_)) => FrameError::Failed(e.to_string()),
    }
}

/// A feed's unit as the engine's.
pub fn media_unit(unit: Unit) -> MediaUnit {
    match unit {
        Unit::Video { codec, data, ts_ms, .. } => MediaUnit::Video {
            codec: match codec {
                VideoCodec::H264 => FrameCodec::H264,
                VideoCodec::H265 => FrameCodec::H265,
            },
            data,
            ts90k: MediaUnit::ms_to_90k(ts_ms),
        },
        Unit::Audio { format, data, ts_ms } => MediaUnit::Audio {
            format: SoundFormat {
                codec: match format.codec {
                    AudioCodec::Pcma => SoundCodec::Pcma,
                    AudioCodec::Pcmu => SoundCodec::Pcmu,
                    AudioCodec::Aac => SoundCodec::Aac,
                },
                rate: format.sample_rate,
                channels: format.channels,
                asc: format.asc,
            },
            data,
            ts90k: MediaUnit::ms_to_90k(ts_ms),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::AudioFormat;
    use bytes::Bytes;

    #[test]
    fn units_and_errors_for_the_engine() {
        let v = media_unit(Unit::Video {
            codec: VideoCodec::H265,
            data: Bytes::from_static(&[0, 0, 0, 1, 0x26, 1]),
            keyframe: true,
            ts_ms: 40,
        });
        assert!(matches!(
            v,
            MediaUnit::Video {
                codec: FrameCodec::H265,
                ts90k: 3600,
                ..
            }
        ));
        let a = media_unit(Unit::Audio {
            format: AudioFormat::aac_lc(16000, 1).unwrap(),
            data: Bytes::from_static(&[1, 2, 3]),
            ts_ms: 1000,
        });
        let MediaUnit::Audio { format, ts90k, .. } = a else { panic!() };
        assert_eq!(
            (format.codec, format.rate, format.channels, ts90k),
            (SoundCodec::Aac, 16000, 1, 90_000)
        );
        assert_eq!(format.asc, vec![0x14, 0x08]);
        assert!(matches!(frame_error(FeedError::Refused), FrameError::Refused(_)));
        assert_eq!(
            frame_error(FeedError::Unsupported("TUTK".into())),
            FrameError::Unsupported("TUTK".into())
        );
        assert!(matches!(frame_error(FeedError::CloudDown("timeout".into())), FrameError::Failed(m) if m.contains("timeout")));
    }
}
