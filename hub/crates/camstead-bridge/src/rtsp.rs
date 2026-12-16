//! A server's RTSP stream read by a driver itself, for links that are only
//! good for a while (a Synology's live-view path carries a stream key that
//! expires): the driver asks the server for a fresh link at each connect
//! and reads it here with retina, and its feed is the camera's frame
//! source (ADR 0059, `camstead_cloudkeys::FeedFrames`). H.264 or H.265
//! access units in Annex B with their parameter sets before each keyframe,
//! and the sound as it came, AAC-LC or G.711.
//!
//! The link's login goes only to retina's Digest or Basic answer, never to
//! a log: errors say the server's address alone.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, Unit, UnitSource, VideoCodec};
use futures::StreamExt;
use retina::client::{
    Credentials, Demuxed, PlayOptions, Session, SessionGroup, SessionOptions, SetupOptions, TcpTransportOptions, Transport,
};
use retina::codec::{CodecItem, FrameFormat, ParameterSetInsertion, ParametersRef};
use tracing::debug;

/// DESCRIBE, SETUP and PLAY each.
const STEP: Duration = Duration::from_secs(10);
/// No picture for this long: the stream is gone.
const STALL: Duration = Duration::from_secs(8);

/// Why a stream didn't open.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RtspError {
    /// `401`: the login (or the link's key) was refused.
    #[error("the stream refused its login")]
    Refused,
    /// `404`, `400`, `454`: nothing at that path.
    #[error("no stream at that path")]
    NotFound,
    #[error("{0}")]
    Failed(String),
}

/// A playing stream.
pub struct RtspStream {
    demuxed: Demuxed,
    video: usize,
    codec: VideoCodec,
    audio: Option<(usize, AudioFormat)>,
    origin: String,
}

impl RtspStream {
    /// Connects to `url` (`rtsp://host:port/path`, no login in it) with
    /// `username` and `password`, and starts playing its video and, when it
    /// has some, its sound.
    pub async fn open(url: &url::Url, username: &str, password: &str) -> Result<Self, RtspError> {
        let origin = crate::redact::origin(url.as_str());
        let failed = |what: &str, e: &retina::Error| match e.status_code() {
            Some(401) => RtspError::Refused,
            Some(404 | 400 | 454) => RtspError::NotFound,
            _ => {
                let s = e.to_string();
                let s = match s.find("rtsp://") {
                    Some(i) => s[..i].trim_end().to_string(),
                    None => s,
                };
                RtspError::Failed(format!("{origin}: {what}: {}", crate::redact::redact(&s, &[password])))
            }
        };
        let mut opts = SessionOptions::default()
            .user_agent("camstead-hub".to_string())
            .session_group(Arc::new(SessionGroup::default()));
        if !username.is_empty() || !password.is_empty() {
            opts = opts.creds(Some(Credentials {
                username: username.to_string(),
                password: password.to_string(),
            }));
        }
        let mut session = tokio::time::timeout(STEP, Session::describe(url.clone(), opts))
            .await
            .map_err(|_| RtspError::Failed(format!("{origin}: no answer to DESCRIBE in time")))?
            .map_err(|e| failed("describe", &e))?;
        let video = session
            .streams()
            .iter()
            .position(|s| s.media() == "video" && matches!(s.encoding_name(), "h264" | "h265"))
            .ok_or_else(|| RtspError::Failed(format!("{origin}: no H.264 or H.265 video")))?;
        let audio = session
            .streams()
            .iter()
            .position(|s| s.media() == "audio" && matches!(s.encoding_name(), "mpeg4-generic" | "pcma" | "pcmu"));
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
            .map_err(|_| RtspError::Failed(format!("{origin}: no answer to SETUP in time")))?
            .map_err(|e| failed("setup", &e))?;
        let audio = match audio {
            Some(i) => match tokio::time::timeout(STEP, session.setup(i, setup())).await {
                Ok(Ok(())) => Some(i),
                _ => {
                    debug!(server = %origin, "the stream's sound didn't set up; video goes on");
                    None
                }
            },
            None => None,
        };
        let playing = tokio::time::timeout(STEP, session.play(PlayOptions::default()))
            .await
            .map_err(|_| RtspError::Failed(format!("{origin}: no answer to PLAY in time")))?
            .map_err(|e| failed("play", &e))?;
        let demuxed = playing.demuxed().map_err(|e| failed("demux", &e))?;
        let audio = audio.and_then(|i| {
            let s = &demuxed.streams()[i];
            let channels = u8::try_from(s.channels().map(|c| c.get()).unwrap_or(1)).ok()?;
            match s.encoding_name() {
                "pcma" => Some((i, AudioFormat::g711(AudioCodec::Pcma, s.clock_rate_hz(), channels))),
                "pcmu" => Some((i, AudioFormat::g711(AudioCodec::Pcmu, s.clock_rate_hz(), channels))),
                _ => match s.parameters() {
                    Some(ParametersRef::Audio(a)) => aac_format(a.extra_data(), a.clock_rate(), a.channels().get()).map(|f| (i, f)),
                    _ => None,
                },
            }
        });
        let codec = match demuxed.streams()[video].encoding_name() {
            "h265" => VideoCodec::H265,
            _ => VideoCodec::H264,
        };
        debug!(server = %origin, codec = codec.as_str(), sound = ?audio.as_ref().map(|(_, f)| f.codec), "the server's stream plays");
        Ok(Self {
            demuxed,
            video,
            codec,
            audio,
            origin,
        })
    }

    pub fn codec(&self) -> VideoCodec {
        self.codec
    }

    /// The next picture or piece of sound.
    pub async fn next_unit(&mut self) -> Result<Unit, FeedError> {
        loop {
            let item = tokio::time::timeout(STALL, self.demuxed.next())
                .await
                .map_err(|_| FeedError::Camera(format!("no frames from {} for {} s", self.origin, STALL.as_secs())))?;
            match item {
                None => return Err(FeedError::Camera(format!("{}: the stream ended", self.origin))),
                Some(Err(e)) => {
                    let s = e.to_string();
                    let s = s.split("rtsp://").next().unwrap_or_default().trim_end().to_string();
                    return Err(FeedError::Camera(format!("{}: {s}", self.origin)));
                }
                Some(Ok(CodecItem::VideoFrame(f))) if f.stream_id() == self.video => {
                    let keyframe = f.is_random_access_point();
                    let ts_ms = ms(f.timestamp());
                    return Ok(Unit::Video {
                        codec: self.codec,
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

#[async_trait::async_trait]
impl UnitSource for RtspStream {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        self.next_unit().await
    }
}

/// A timestamp in milliseconds from the stream's start (never negative).
fn ms(t: retina::Timestamp) -> u64 {
    let rate = i64::from(t.clock_rate().get());
    u64::try_from(t.elapsed().max(0) * 1000 / rate.max(1)).unwrap_or(0)
}

/// AAC-LC from its AudioSpecificConfig (the SDP's `config=`).
fn aac_format(asc: &[u8], rate: u32, channels: u16) -> Option<AudioFormat> {
    if asc.len() < 2 || asc[0] >> 3 != 2 {
        return None;
    }
    AudioFormat::aac_lc(rate, u8::try_from(channels).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_rtsps::fake::{Codec, FakeCamera, Options};

    #[tokio::test]
    async fn a_stream_plays_and_a_wrong_login_is_told_apart() {
        let cam = FakeCamera::start(Options {
            plain: true,
            username: "viewer".into(),
            password: "stream-key-0001".into(),
            streams: vec![("/Sms=1.unicast".into(), Codec::H264)],
            ..Options::default()
        })
        .await;
        let url = url::Url::parse(&format!("rtsp://127.0.0.1:{}/Sms=1.unicast", cam.port())).unwrap();
        let mut s = RtspStream::open(&url, "viewer", "stream-key-0001").await.unwrap();
        assert_eq!(s.codec(), VideoCodec::H264);
        let mut pictures = 0;
        for _ in 0..30 {
            if let Unit::Video { .. } = s.next_unit().await.unwrap() {
                pictures += 1;
            }
        }
        assert!(pictures >= 10);
        let e = RtspStream::open(&url, "viewer", "an-old-key-0002").await.err().unwrap();
        assert_eq!(e, RtspError::Refused);
        let none = url::Url::parse(&format!("rtsp://127.0.0.1:{}/Sms=9.unicast", cam.port())).unwrap();
        let e = RtspStream::open(&none, "viewer", "stream-key-0001").await.err().unwrap();
        assert!(matches!(e, RtspError::NotFound | RtspError::Failed(_)), "{e:?}");
        assert!(!format!("{e}").contains("stream-key-0001"));
    }
}
