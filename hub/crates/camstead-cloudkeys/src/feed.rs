//! Frames in (ADR 0060 §6): what a camera connection gives the hub when
//! it isn't RTSP. A driver opens a [`UnitSource`] per stream through its
//! [`FeedOpener`] (the maker's keys fetched, the camera reached); a
//! [`Feed`] probes it (the codec and parameter sets from the first
//! keyframe, the sound's format from its first frame) before anyone is
//! told what it carries.
//!
//! The media engine takes a driver's opener as its frame source
//! ([`crate::FeedFrames`], ADR 0059): it opens a feed per connection and
//! takes its units as they come (it reads the parameter sets itself). A
//! driver probes a [`Feed`] when a camera is added, for what it carries.

use std::collections::VecDeque;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_core::api::StreamId;
use camstead_core::driver::{DriverError, MakerCloudError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
}

impl VideoCodec {
    /// As the hub's API says it: `h264`, `h265`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::H265 => "h265",
        }
    }
}

/// The sound the media engine takes (ADR 0050): G.711 or AAC-LC. Other
/// codecs are converted by the driver ([`crate::sound`]) or left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    Pcma,
    Pcmu,
    Aac,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFormat {
    pub codec: AudioCodec,
    pub sample_rate: u32,
    pub channels: u8,
    /// AAC's AudioSpecificConfig; empty for G.711.
    pub asc: Vec<u8>,
}

impl AudioFormat {
    pub fn g711(codec: AudioCodec, sample_rate: u32, channels: u8) -> Self {
        Self {
            codec,
            sample_rate,
            channels,
            asc: Vec::new(),
        }
    }

    /// AAC-LC at `sample_rate` with `channels`: its two-byte
    /// AudioSpecificConfig. `None` for a rate MPEG-4 has no index for.
    pub fn aac_lc(sample_rate: u32, channels: u8) -> Option<Self> {
        let index = AAC_RATES.iter().position(|r| *r == sample_rate)? as u8;
        if !(1..=2).contains(&channels) {
            return None;
        }
        // object type 2 (LC), 5 bits; frequency index, 4; channels, 4; 3 zero bits.
        let asc = vec![(2 << 3) | (index >> 1), ((index & 1) << 7) | (channels << 3)];
        Some(Self {
            codec: AudioCodec::Aac,
            sample_rate,
            channels,
            asc,
        })
    }

    /// AAC-LC from an ADTS header (eufy sends ADTS frames): the format,
    /// and how long the header is (7, or 9 with a CRC).
    pub fn from_adts(frame: &[u8]) -> Option<(Self, usize)> {
        if frame.len() < 7 || frame[0] != 0xff || frame[1] & 0xf6 != 0xf0 {
            return None;
        }
        let profile = (frame[2] >> 6) + 1;
        let index = (frame[2] >> 2) & 0x0f;
        let channels = ((frame[2] & 1) << 2) | (frame[3] >> 6);
        if profile != 2 {
            return None;
        }
        let rate = *AAC_RATES.get(index as usize)?;
        let header = if frame[1] & 1 == 0 { 9 } else { 7 };
        Some((Self::aac_lc(rate, channels)?, header))
    }

    /// Samples per channel in one unit of `bytes` (G.711), or one AAC frame.
    pub fn samples(&self, bytes: usize) -> u32 {
        match self.codec {
            AudioCodec::Aac => 1024,
            AudioCodec::Pcma | AudioCodec::Pcmu => (bytes / usize::from(self.channels.max(1))) as u32,
        }
    }
}

const AAC_RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];

/// One thing a camera connection gave.
#[derive(Debug, Clone)]
pub enum Unit {
    /// One access unit, Annex B (start codes), parameter sets in band
    /// before keyframes. `ts_ms`: the camera's clock in milliseconds.
    Video {
        codec: VideoCodec,
        data: Bytes,
        keyframe: bool,
        ts_ms: u64,
    },
    /// G.711 samples, or one AAC-LC raw access unit (no ADTS header).
    Audio { format: AudioFormat, data: Bytes, ts_ms: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FeedError {
    /// The maker refused the account's login (held: [`crate::LoginHold`]).
    #[error("the maker refused the account's login")]
    Refused,
    /// The maker's servers didn't answer: no keys, no connection.
    #[error("the maker's servers didn't answer: {0}")]
    CloudDown(String),
    /// This camera (its model, its transport) isn't one the driver speaks.
    #[error("{0}")]
    Unsupported(String),
    /// The camera didn't answer, or the connection broke.
    #[error("the camera: {0}")]
    Camera(String),
}

impl FeedError {
    /// As the hub's driver error, for `maker`.
    pub fn into_driver(self, maker: &str) -> DriverError {
        match self {
            Self::Refused => DriverError::AuthFailed,
            Self::CloudDown(m) => DriverError::maker(maker, MakerCloudError::Unreachable(m)),
            Self::Unsupported(m) => DriverError::Unsupported(m),
            Self::Camera(m) => DriverError::Offline(m),
        }
    }
}

/// One stream of one camera, as the driver's connection gives it. Dropping
/// it closes the connection.
#[async_trait]
pub trait UnitSource: Send {
    async fn next(&mut self) -> Result<Unit, FeedError>;
}

/// How a driver connects a stream: the maker's keys fetched (Xiaomi: on
/// every connect), the camera reached on the LAN.
#[async_trait]
pub trait FeedOpener: Send + Sync {
    async fn open(&self, stream: StreamId) -> Result<Box<dyn UnitSource>, FeedError>;
}

/// What a feed carries, from its first keyframe and sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracks {
    pub video: VideoCodec,
    /// SPS and PPS (H.264), VPS, SPS and PPS (H.265), without start codes.
    pub parameter_sets: Vec<Bytes>,
    pub audio: Option<AudioFormat>,
}

impl Tracks {
    /// The picture's width, height and frame rate as its SPS says them
    /// (0 for what it doesn't).
    pub fn picture(&self) -> (u32, u32, u32) {
        let Some(sps) = self.parameter_sets.get(match self.video {
            VideoCodec::H264 => 0,
            VideoCodec::H265 => 1,
        }) else {
            return (0, 0, 0);
        };
        match self.video {
            VideoCodec::H264 => camstead_media::sps::dimensions(sps).map_or((0, 0, 0), |(w, h)| (w, h, 0)),
            VideoCodec::H265 => {
                camstead_media::h265::parse_sps(sps).map_or((0, 0, 0), |s| (s.width, s.height, s.fps.map_or(0, |f| f.round() as u32)))
            }
        }
    }
}

/// A probed [`UnitSource`]: it starts at a keyframe, and its units match
/// its [`Tracks`] (sound in another format is left out; video in another
/// codec ends it, so the hub connects again and learns the new one).
pub struct Feed {
    source: Box<dyn UnitSource>,
    tracks: Tracks,
    queue: VecDeque<Unit>,
}

impl Feed {
    /// Reads until the first keyframe (at most `keyframe_wait`), then up to
    /// `audio_wait` more for the first sound, keeping what came.
    pub async fn probe(mut source: Box<dyn UnitSource>, keyframe_wait: Duration, audio_wait: Duration) -> Result<Self, FeedError> {
        let first = tokio::time::timeout(keyframe_wait, async {
            loop {
                match source.next().await? {
                    Unit::Video {
                        codec,
                        data,
                        keyframe: true,
                        ts_ms,
                    } => return Ok::<_, FeedError>((codec, data, ts_ms)),
                    _ => continue,
                }
            }
        })
        .await
        .map_err(|_| FeedError::Camera(format!("no picture in {} s", keyframe_wait.as_secs())))??;
        let (codec, data, ts_ms) = first;
        let parameter_sets = parameter_sets(codec, &data);
        let mut queue = VecDeque::from([Unit::Video {
            codec,
            data,
            keyframe: true,
            ts_ms,
        }]);
        let mut audio = None;
        let deadline = tokio::time::Instant::now() + audio_wait;
        while audio.is_none() {
            match tokio::time::timeout_at(deadline, source.next()).await {
                Err(_) => break,
                Ok(Err(e)) => return Err(e),
                Ok(Ok(unit)) => {
                    if let Unit::Audio { format, .. } = &unit {
                        audio = Some(format.clone());
                    }
                    queue.push_back(unit);
                }
            }
        }
        Ok(Self {
            source,
            tracks: Tracks {
                video: codec,
                parameter_sets,
                audio,
            },
            queue,
        })
    }

    pub fn tracks(&self) -> &Tracks {
        &self.tracks
    }

    pub async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            let unit = match self.queue.pop_front() {
                Some(u) => u,
                None => self.source.next().await?,
            };
            match &unit {
                Unit::Video { codec, .. } if *codec != self.tracks.video => {
                    return Err(FeedError::Camera(format!("the camera switched to {}", codec.as_str())));
                }
                Unit::Audio { format, .. } if Some(format) != self.tracks.audio.as_ref() => continue,
                _ => return Ok(unit),
            }
        }
    }
}

/// The NAL units of an Annex B access unit, without their start codes.
pub fn nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(k, &s)| {
            let mut end = starts.get(k + 1).map_or(data.len(), |&n| n - 3);
            // A four-byte start code's leading zero belongs to it, not to the NAL before.
            if k + 1 < starts.len() {
                while end > s && data[end - 1] == 0 {
                    end -= 1;
                }
            }
            &data[s..end]
        })
        .filter(|n| !n.is_empty())
        .collect()
}

/// A NAL unit's type.
pub fn nal_type(codec: VideoCodec, nal: &[u8]) -> u8 {
    match codec {
        VideoCodec::H264 => nal[0] & 0x1f,
        VideoCodec::H265 => (nal[0] >> 1) & 0x3f,
    }
}

/// Whether decoding can start at this access unit: an IDR (H.264), an
/// IRAP picture (H.265).
pub fn is_keyframe(codec: VideoCodec, data: &[u8]) -> bool {
    nals(data).iter().any(|n| match codec {
        VideoCodec::H264 => nal_type(codec, n) == 5,
        VideoCodec::H265 => (16..=21).contains(&nal_type(codec, n)),
    })
}

/// The parameter sets in an access unit, in the order an SDP lists them.
pub fn parameter_sets(codec: VideoCodec, data: &[u8]) -> Vec<Bytes> {
    let types: &[u8] = match codec {
        VideoCodec::H264 => &[7, 8],
        VideoCodec::H265 => &[32, 33, 34],
    };
    let all = nals(data);
    types
        .iter()
        .filter_map(|t| all.iter().find(|n| nal_type(codec, n) == *t))
        .map(|n| Bytes::copy_from_slice(n))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_annex_b() {
        let au = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 9, 9, 0];
        let n = nals(&au);
        assert_eq!(n, vec![&[0x67, 1, 2][..], &[0x68, 3][..], &[0x65, 9, 9, 0][..]]);
        assert!(is_keyframe(VideoCodec::H264, &au));
        assert_eq!(
            parameter_sets(VideoCodec::H264, &au),
            vec![Bytes::from_static(&[0x67, 1, 2]), Bytes::from_static(&[0x68, 3])]
        );
        // H.265: VPS 32 (0x40), SPS 33 (0x42), PPS 34 (0x44), IDR_W_RADL 19 (0x26).
        let hevc = [0, 0, 1, 0x40, 1, 7, 0, 0, 1, 0x42, 1, 8, 0, 0, 1, 0x44, 1, 9, 0, 0, 1, 0x26, 1, 5];
        assert!(is_keyframe(VideoCodec::H265, &hevc));
        assert_eq!(parameter_sets(VideoCodec::H265, &hevc).len(), 3);
        assert!(!is_keyframe(VideoCodec::H265, &[0, 0, 1, 0x02, 1, 5]));
    }

    #[test]
    fn aac_configs() {
        let f = AudioFormat::aac_lc(16000, 1).unwrap();
        assert_eq!(f.asc, vec![0x14, 0x08]);
        let f = AudioFormat::aac_lc(48000, 2).unwrap();
        assert_eq!(f.asc, vec![0x11, 0x90]);
        assert!(AudioFormat::aac_lc(12345, 1).is_none());
        // ADTS: LC, 16 kHz (index 8), mono, no CRC.
        let adts = [0xff, 0xf1, 0x60, 0x40, 0x10, 0x1f, 0xfc];
        let (f, header) = AudioFormat::from_adts(&adts).unwrap();
        assert_eq!((f.sample_rate, f.channels, header), (16000, 1, 7));
        assert_eq!(f.samples(300), 1024);
        assert_eq!(AudioFormat::g711(AudioCodec::Pcma, 8000, 1).samples(320), 320);
    }

    struct Script(VecDeque<Result<Unit, FeedError>>);

    #[async_trait]
    impl UnitSource for Script {
        async fn next(&mut self) -> Result<Unit, FeedError> {
            match self.0.pop_front() {
                Some(u) => u,
                None => std::future::pending().await,
            }
        }
    }

    fn video(keyframe: bool, ts_ms: u64) -> Unit {
        let data: &[u8] = if keyframe {
            &[0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3]
        } else {
            &[0, 0, 0, 1, 0x41, 4]
        };
        Unit::Video {
            codec: VideoCodec::H264,
            data: Bytes::copy_from_slice(data),
            keyframe,
            ts_ms,
        }
    }

    fn sound(ts_ms: u64, rate: u32) -> Unit {
        Unit::Audio {
            format: AudioFormat::g711(AudioCodec::Pcma, rate, 1),
            data: Bytes::from_static(&[0xd5; 160]),
            ts_ms,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn probes_from_the_first_keyframe_and_its_sound() {
        let script = Script(VecDeque::from([
            Ok(video(false, 0)),
            Ok(sound(10, 8000)),
            Ok(video(true, 40)),
            Ok(video(false, 80)),
            Ok(sound(90, 8000)),
            Ok(sound(110, 16000)),
            Ok(video(false, 120)),
        ]));
        let mut feed = Feed::probe(Box::new(script), Duration::from_secs(5), Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(feed.tracks().video, VideoCodec::H264);
        assert_eq!(feed.tracks().parameter_sets.len(), 2);
        assert_eq!(feed.tracks().audio, Some(AudioFormat::g711(AudioCodec::Pcma, 8000, 1)));
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(match feed.next().await.unwrap() {
                Unit::Video { ts_ms, .. } => format!("v{ts_ms}"),
                Unit::Audio { ts_ms, .. } => format!("a{ts_ms}"),
            });
        }
        // The 16 kHz sound isn't the probed format: left out.
        assert_eq!(seen, ["v40", "v80", "a90", "v120"]);
    }

    #[tokio::test(start_paused = true)]
    async fn no_keyframe_is_an_error_and_no_sound_is_fine() {
        let script = Script(VecDeque::from([Ok(video(false, 0))]));
        let r = Feed::probe(Box::new(script), Duration::from_secs(5), Duration::from_secs(2)).await;
        assert!(matches!(r, Err(FeedError::Camera(_))));
        let script = Script(VecDeque::from([Ok(video(true, 0))]));
        let feed = Feed::probe(Box::new(script), Duration::from_secs(5), Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(feed.tracks().audio, None);
        let script = Script(VecDeque::from([Err(FeedError::Refused)]));
        let r = Feed::probe(Box::new(script), Duration::from_secs(5), Duration::from_secs(2)).await;
        assert_eq!(r.err(), Some(FeedError::Refused));
    }

    #[test]
    fn errors_for_the_hub() {
        assert_eq!(FeedError::Refused.into_driver("Xiaomi"), DriverError::AuthFailed);
        assert_eq!(
            FeedError::CloudDown("timeout".into()).into_driver("Xiaomi"),
            DriverError::maker("Xiaomi", MakerCloudError::Unreachable("timeout".into()))
        );
    }
}
