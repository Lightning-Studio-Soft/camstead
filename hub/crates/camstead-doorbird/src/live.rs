//! A door station's live feed: its RTSP video (no sound on DoorBird's
//! RTSP) and the API's microphone (`audio-receive.cgi`, raw µ-law at
//! 8 kHz) merged into one feed for the hub's frame source (ADR 0059).
//!
//! The sound has no timestamps: its first piece takes the video's latest
//! time, then counts its samples (20 ms a piece); a gap of more than two
//! seconds from the video starts it again at the video's time.

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use camstead_bridge::rtsp::RtspStream;
use camstead_cloudkeys::{AudioCodec, AudioFormat, FeedError, Unit, UnitSource};
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::time::Instant;
use tracing::debug;

/// 20 ms of µ-law at 8 kHz.
pub const PIECE: usize = 160;
/// No picture for this long: the stream is gone.
const STALL: Duration = Duration::from_secs(8);
/// The sound this far from the video starts again at the video's time.
const DRIFT_MS: u64 = 2000;

type Sound = BoxStream<'static, reqwest::Result<Bytes>>;

pub struct Live {
    video: RtspStream,
    audio: Option<Sound>,
    pending: BytesMut,
    last_video_ms: u64,
    last_video_at: Instant,
    audio_base: Option<u64>,
    samples: u64,
}

enum Got {
    Video(Result<Unit, FeedError>),
    Audio(Option<reqwest::Result<Bytes>>),
    Tick,
}

async fn next_sound(audio: &mut Option<Sound>) -> Option<reqwest::Result<Bytes>> {
    match audio {
        Some(a) => a.next().await,
        None => std::future::pending().await,
    }
}

impl Live {
    /// `audio`: `audio-receive.cgi`'s answer, when the door station gave it.
    pub fn new(video: RtspStream, audio: Option<reqwest::Response>) -> Self {
        Self {
            video,
            audio: audio.map(|r| r.bytes_stream().boxed()),
            pending: BytesMut::new(),
            last_video_ms: 0,
            last_video_at: Instant::now(),
            audio_base: None,
            samples: 0,
        }
    }

    fn sound_unit(&mut self) -> Unit {
        let data = self.pending.split_to(PIECE).freeze();
        let base = *self.audio_base.get_or_insert(self.last_video_ms);
        let mut ts_ms = base + self.samples * 1000 / 8000;
        if ts_ms.abs_diff(self.last_video_ms) > DRIFT_MS {
            self.audio_base = Some(self.last_video_ms);
            self.samples = 0;
            ts_ms = self.last_video_ms;
        }
        self.samples += PIECE as u64;
        Unit::Audio {
            format: AudioFormat::g711(AudioCodec::Pcmu, 8000, 1),
            data,
            ts_ms,
        }
    }
}

#[async_trait::async_trait]
impl UnitSource for Live {
    async fn next(&mut self) -> Result<Unit, FeedError> {
        loop {
            if self.pending.len() >= PIECE {
                return Ok(self.sound_unit());
            }
            if self.last_video_at.elapsed() > STALL {
                return Err(FeedError::Camera(format!("no frames for {} s", STALL.as_secs())));
            }
            let got = {
                let (video, audio) = (&mut self.video, &mut self.audio);
                tokio::select! {
                    biased;
                    v = video.next_unit() => Got::Video(v),
                    a = next_sound(audio) => Got::Audio(a),
                    () = tokio::time::sleep(STALL) => Got::Tick,
                }
            };
            match got {
                Got::Video(v) => {
                    let unit = v?;
                    if let Unit::Video { ts_ms, .. } = &unit {
                        self.last_video_ms = *ts_ms;
                        self.last_video_at = Instant::now();
                    }
                    return Ok(unit);
                }
                Got::Audio(Some(Ok(b))) => self.pending.extend_from_slice(&b),
                Got::Audio(_) => {
                    debug!("the door station's sound ended; its video goes on");
                    self.audio = None;
                    self.pending.clear();
                }
                Got::Tick => {}
            }
        }
    }
}
