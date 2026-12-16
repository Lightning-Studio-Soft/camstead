//! Arlo's live stream as it arrives: RTSP over TLS from Arlo's media
//! server (`rtsps://…:443/…?egressToken=…`, the link `startStream`
//! answers with), its certificate checked against the web's roots and the
//! name in Arlo's domains (`camstead_cloudkeys::tls`, `camstead_rtsps::
//! open_trusted`; never turned off), read with
//! retina on the loopback bridge: H.264 access units in Annex B with the
//! parameter sets before each keyframe, and AAC-LC sound as raw access
//! units, as the media engine takes them (ADR 0059).

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_cloudkeys::{AudioFormat, FeedError, Unit, VideoCodec};
use futures::StreamExt;
use retina::client::{Demuxed, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport};
use retina::codec::{CodecItem, FrameFormat, ParameterSetInsertion, ParametersRef};
use tracing::debug;

/// DESCRIBE, SETUP and PLAY each.
const STEP: Duration = Duration::from_secs(10);
/// No picture for this long: the stream is gone.
const STALL: Duration = Duration::from_secs(8);

/// A playing stream.
pub struct RtspsStream {
    demuxed: Demuxed,
    video: usize,
    audio: Option<(usize, AudioFormat)>,
    /// Keeps the TLS bridge's task tied to this stream's life.
    _bridge: camstead_rtsps::Bridge,
}

fn failed(what: &str, e: impl std::fmt::Display) -> FeedError {
    FeedError::Camera(format!("Arlo's stream: {what}: {e}"))
}

/// Strips anything secret (the link's token) from retina's messages: they
/// can quote the URL.
fn scrubbed(e: &retina::Error, token: &str) -> String {
    let text = e.to_string();
    if token.len() >= 3 { text.replace(token, "***") } else { text }
}

impl RtspsStream {
    /// Connects to `url` and starts playing: video (H.264 or H.265) and,
    /// when the stream has it, AAC sound.
    pub async fn open(url: &url::Url, tls: Arc<rustls::ClientConfig>) -> Result<Self, FeedError> {
        let token = url
            .query_pairs()
            .find(|(k, _)| k.eq_ignore_ascii_case("egressToken"))
            .map(|(_, v)| v.to_string())
            .unwrap_or_default();
        let bridge = camstead_rtsps::open_trusted(url, tls).await.map_err(|e| match e {
            camstead_rtsps::Error::Unreachable(m) => FeedError::CloudDown(m),
            e => failed("TLS", e),
        })?;
        let opts = SessionOptions::default()
            .user_agent("camstead-hub".to_string())
            .session_group(Arc::new(SessionGroup::default()));
        let mut session = tokio::time::timeout(STEP, Session::describe(bridge.url().clone(), opts))
            .await
            .map_err(|_| failed("describe", "no answer in time"))?
            .map_err(|e| failed("describe", scrubbed(&e, &token)))?;
        let video = session
            .streams()
            .iter()
            .position(|s| s.media() == "video" && matches!(s.encoding_name(), "h264" | "h265"))
            .ok_or_else(|| FeedError::Unsupported("Arlo's stream has no H.264 or H.265 video".into()))?;
        let audio = session
            .streams()
            .iter()
            .position(|s| s.media() == "audio" && s.encoding_name() == "mpeg4-generic");
        let format = FrameFormat {
            h26x_framing: retina::codec::h26x::Framing::AnnexB,
            parameter_set_insertion: ParameterSetInsertion::EachKeyFrame,
            aac_framing: retina::codec::aac::Framing::Raw,
        };
        let setup = || {
            SetupOptions::default()
                .transport(Transport::Tcp(TcpTransportOptions::default()))
                .frame_format(format)
        };
        tokio::time::timeout(STEP, session.setup(video, setup()))
            .await
            .map_err(|_| failed("setup", "no answer in time"))?
            .map_err(|e| failed("setup", scrubbed(&e, &token)))?;
        let audio = match audio {
            Some(i) => match tokio::time::timeout(STEP, session.setup(i, setup())).await {
                Ok(Ok(())) => Some(i),
                _ => {
                    debug!("Arlo's sound didn't set up; video goes on");
                    None
                }
            },
            None => None,
        };
        let playing = tokio::time::timeout(STEP, session.play(PlayOptions::default()))
            .await
            .map_err(|_| failed("play", "no answer in time"))?
            .map_err(|e| failed("play", scrubbed(&e, &token)))?;
        let demuxed = playing.demuxed().map_err(|e| failed("demux", scrubbed(&e, &token)))?;
        // The sound's format from the SDP (AAC-LC's AudioSpecificConfig).
        let audio = audio.and_then(|i| match demuxed.streams()[i].parameters() {
            Some(ParametersRef::Audio(a)) => aac_format(a.extra_data(), a.clock_rate(), a.channels().get()).map(|f| (i, f)),
            _ => None,
        });
        let codec = match demuxed.streams()[video].encoding_name() {
            "h265" => VideoCodec::H265,
            _ => VideoCodec::H264,
        };
        debug!(codec = codec.as_str(), sound = audio.is_some(), "Arlo's stream plays");
        Ok(Self {
            demuxed,
            video,
            audio,
            _bridge: bridge,
        })
    }

    fn codec(&self) -> VideoCodec {
        match self.demuxed.streams()[self.video].encoding_name() {
            "h265" => VideoCodec::H265,
            _ => VideoCodec::H264,
        }
    }

    /// The next picture or piece of sound.
    pub async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            let item = tokio::time::timeout(STALL, self.demuxed.next())
                .await
                .map_err(|_| FeedError::Camera(format!("no frames from Arlo for {} s", STALL.as_secs())))?;
            match item {
                None => return Err(FeedError::Camera("Arlo's stream ended".into())),
                Some(Err(e)) => return Err(failed("stream", e.to_string())),
                Some(Ok(CodecItem::VideoFrame(f))) if f.stream_id() == self.video => {
                    let keyframe = f.is_random_access_point();
                    let ts_ms = ms(f.timestamp());
                    return Ok(Unit::Video {
                        codec: self.codec(),
                        data: Bytes::from(f.into_data()),
                        keyframe,
                        ts_ms,
                    });
                }
                Some(Ok(CodecItem::AudioFrame(f))) => {
                    if let Some((i, format)) = &self.audio
                        && f.stream_id() == *i
                    {
                        return Ok(Unit::Audio {
                            format: format.clone(),
                            data: Bytes::copy_from_slice(f.data()),
                            ts_ms: ms(f.timestamp()),
                        });
                    }
                }
                Some(Ok(_)) => {}
            }
        }
    }
}

/// A timestamp in milliseconds from the stream's start (never negative).
fn ms(t: retina::Timestamp) -> u64 {
    let rate = i64::from(t.clock_rate().get());
    (t.elapsed().max(0) * 1000 / rate.max(1)) as u64
}

/// AAC-LC from its AudioSpecificConfig (the SDP's `config=`).
fn aac_format(asc: &[u8], rate: u32, channels: u16) -> Option<AudioFormat> {
    if asc.len() < 2 || asc[0] >> 3 != 2 {
        return None;
    }
    let channels = u8::try_from(channels).ok()?;
    AudioFormat::aac_lc(rate, channels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aac_lc_only() {
        let f = aac_format(&[0x14, 0x08], 16000, 1).unwrap();
        assert_eq!((f.sample_rate, f.channels), (16000, 1));
        // AAC-ELD (object type 39 escapes as 31): not taken.
        assert!(aac_format(&[0xf8, 0xe0], 16000, 1).is_none());
        assert!(aac_format(&[], 16000, 1).is_none());
    }
}
