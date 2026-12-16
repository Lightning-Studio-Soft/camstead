//! One fragmented-MP4 segment being written from a stream's frames, shared
//! by cloud recording's spool (`crate::cloud_recording`) and recording to
//! the hub (`crate::local_recording`, ADR 0036).
//!
//! The init segment comes from the first keyframe; each GOP is written as a
//! fragment when the next keyframe arrives, with its frame durations evened
//! out (`recorder::smooth_durations`) and its real length kept. A
//! continuous segment ends at the first keyframe past a minute, and the
//! next one starts with that keyframe: no frame is lost or repeated.
//!
//! With a sound track (recording to the hub; cloud segments stay video
//! only) the camera's AAC frames go in each GOP's fragment by their
//! timestamps ([`ClipAudio`]). The sound for the last moments before a cut
//! can arrive after the keyframe that cut it: [`Segment::cut`] ends the
//! video there and the segment still takes that sound
//! ([`Segment::wants_audio`]) until it's closed.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use camstead_media::VideoFrame;
use camstead_media::audio::AacFrame;
use camstead_media::mp4::{AudioTrack, ClipAudio, Fmp4Writer, Sample, VideoConfig};
use chrono::{DateTime, Utc};

/// Frame duration when timestamps can't be trusted (10 fps).
pub(crate) const DEFAULT_TICKS: u32 = 9000;

/// A continuous segment ends at the first keyframe past 60 s (the next one
/// starts with it: no gap). `so_far` must count the GOP still pending
/// ([`Segment::length_at`]).
pub(crate) fn cut_here(keyframe: bool, so_far: Duration) -> bool {
    keyframe && so_far >= Duration::from_secs(u64::from(camstead_core::recording::SEGMENT_SECONDS))
}

/// A picture's size from its SPS (H.264 or H.265), else `fallback` (what the
/// camera's encoder said).
pub(crate) fn picture_size(config: &VideoConfig, fallback: (u16, u16)) -> (u16, u16) {
    config
        .dimensions()
        .and_then(|(w, h)| Some((u16::try_from(w).ok()?, u16::try_from(h).ok()?)))
        .unwrap_or(fallback)
}

/// A segment being written.
pub(crate) struct Segment {
    pub id: String,
    file: std::fs::File,
    pub path: PathBuf,
    writer: Fmp4Writer,
    audio: Option<ClipAudio>,
    init_written: bool,
    pending: Vec<Arc<VideoFrame>>,
    pub started_at: DateTime<Utc>,
    /// Without a pre-roll the segment really starts at its first keyframe:
    /// `started_at` moves on by the wait.
    opened: Option<Instant>,
    /// 90 kHz ticks written (complete fragments).
    pub ticks: u64,
    pub frames: u64,
    pub bytes: u64,
    failed: bool,
    /// Where its video was cut: the next segment's first keyframe
    /// (session, camera time).
    cut: Option<(u32, u64)>,
    /// The parameter sets its init segment was made from.
    avcc: Option<VideoConfig>,
}

/// A finished segment that holds video.
#[derive(Debug, Clone)]
pub(crate) struct Closed {
    pub id: String,
    pub path: PathBuf,
    pub started_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub bytes: u64,
}

impl Segment {
    /// A new file at `path`. `restamp`: move `started_at` by the wait for
    /// the first keyframe (measured from now).
    pub fn create(path: PathBuf, id: String, started_at: DateTime<Utc>, restamp: bool) -> Option<Self> {
        let file = std::fs::File::create(&path).ok()?;
        Some(Self {
            id,
            file,
            path,
            writer: Fmp4Writer::new(),
            audio: None,
            init_written: false,
            pending: Vec::new(),
            started_at,
            opened: restamp.then(Instant::now),
            ticks: 0,
            frames: 0,
            bytes: 0,
            failed: false,
            cut: None,
            avcc: None,
        })
    }

    /// With the camera's sound as a second track (before any frame).
    pub fn with_audio(mut self, track: Option<AudioTrack>) -> Self {
        if !self.init_written {
            self.writer = Fmp4Writer::with_audio(track.clone());
            self.audio = track.map(ClipAudio::new);
        }
        self
    }

    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.ticks / 90)
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    /// `frame` is a keyframe of another picture than this file's (new
    /// parameter sets: a new resolution or encoder settings, 2026-10-17).
    /// A file holds one picture, so it ends there and the next one starts
    /// with this keyframe.
    pub fn other_picture(&self, frame: &VideoFrame) -> bool {
        frame.keyframe
            && self
                .avcc
                .as_ref()
                .is_some_and(|mine| VideoConfig::of(frame).is_some_and(|theirs| &theirs != mine))
    }

    /// How long it would be if it ended just before `next` (the GOP still
    /// pending included).
    pub fn length_at(&self, next: &VideoFrame) -> Duration {
        let pending = match (self.pending.first(), next.discontinuity) {
            (Some(first), false) if next.ts90k > first.ts90k => next.ts90k - first.ts90k,
            _ => self.pending.len() as u64 * u64::from(DEFAULT_TICKS),
        };
        Duration::from_millis((self.ticks + pending) / 90)
    }

    /// Adds a frame; the init segment comes from the first keyframe, and
    /// each GOP is written when the next keyframe arrives. True when a
    /// fragment was written.
    pub fn push(&mut self, frame: Arc<VideoFrame>, size: (u16, u16)) -> bool {
        if self.failed || self.cut.is_some() {
            return false;
        }
        if !self.init_written {
            if !frame.keyframe {
                return false;
            }
            let Some(avcc) = VideoConfig::of(&frame) else {
                return false;
            };
            // The picture's own size (a camera's new resolution shows here
            // before the hub reads its encoder again), else what it was told.
            let (w, h) = picture_size(&avcc, size);
            let init = self.writer.init_segment(&avcc, w, h);
            if self.file.write_all(&init).is_err() {
                self.failed = true;
                return false;
            }
            self.bytes += init.len() as u64;
            self.init_written = true;
            self.avcc = Some(avcc);
            if let Some(opened) = self.opened.take() {
                let waited = frame.received.saturating_duration_since(opened);
                self.started_at += chrono::Duration::from_std(waited).unwrap_or_default();
            }
        }
        let mut wrote = false;
        if frame.keyframe && !self.pending.is_empty() {
            let next = (!frame.discontinuity).then_some(frame.ts90k);
            self.flush(next);
            wrote = true;
        }
        self.pending.push(frame);
        wrote
    }

    /// The camera's sound (the followed stream's): kept until the video it
    /// goes with is written.
    pub fn push_audio(&mut self, f: Arc<AacFrame>) {
        if let Some(a) = self.audio.as_mut() {
            a.push(f);
        }
    }

    /// After [`Self::cut`]: whether a sound frame still belongs here
    /// (before the keyframe the next segment starts with).
    pub fn wants_audio(&self, f: &AacFrame) -> bool {
        self.audio.is_some() && self.cut.is_some_and(|(session, ts)| ClipAudio::before(f, session, ts))
    }

    /// After [`Self::cut`]: the sound it was given that belongs after the
    /// cut (it can come before the keyframe that cuts), for the next segment.
    pub fn audio_after_cut(&mut self) -> Vec<Arc<AacFrame>> {
        match (self.audio.as_mut(), self.cut) {
            (Some(a), Some((session, ts))) => a.split_off(session, ts),
            _ => Vec::new(),
        }
    }

    /// Writes the pending GOP; `next_ts` is the next keyframe's timestamp
    /// (its real length), or None to estimate it from its frames.
    pub fn flush(&mut self, next_ts: Option<u64>) {
        if self.pending.is_empty() {
            return;
        }
        let durations = crate::recorder::smooth_durations(&self.pending, next_ts);
        let samples: Vec<Sample> = self
            .pending
            .iter()
            .zip(durations)
            .map(|(f, duration)| Sample {
                annexb: f.data.to_vec(),
                keyframe: f.keyframe,
                duration: if duration == 0 { DEFAULT_TICKS } else { duration },
            })
            .collect();
        let start = self.writer.decode_time();
        let ticks: u64 = samples.iter().map(|s| u64::from(s.duration)).sum();
        let first = &self.pending[0];
        let audio = match self.audio.as_mut() {
            Some(a) => a.take(first.session, first.ts90k, start, start + ticks),
            None => Vec::new(),
        };
        let at = self.audio.as_mut().and_then(ClipAudio::run_start);
        let fragment = self.writer.fragment_av_at(&samples, &audio, at);
        if self.file.write_all(&fragment).is_err() {
            self.failed = true;
        }
        self.bytes += fragment.len() as u64;
        self.ticks += ticks;
        self.frames += samples.len() as u64;
        self.pending.clear();
    }

    /// Ends the pending GOP where `next` (the keyframe the next segment
    /// starts with) begins, so this segment ends exactly where that one
    /// starts. Closing without it estimates the last GOP from its own
    /// frames, which the E1 Pro's jittery timestamps put ±20 ms off.
    pub fn end_before(&mut self, next: &VideoFrame) {
        if !next.discontinuity {
            self.flush(Some(next.ts90k));
        }
    }

    /// The video ends where `next` begins ([`Self::end_before`]); sound up
    /// to there is still taken until [`Self::close`].
    pub fn cut(&mut self, next: &VideoFrame) {
        self.end_before(next);
        if !next.discontinuity {
            self.cut = Some((next.session, next.ts90k));
        }
    }

    /// Drops the GOP being collected (frames were lost: it can't decode).
    pub fn drop_pending(&mut self) {
        self.pending.clear();
    }

    /// Writes the rest: the pending GOP, the sound that came after the
    /// video, and silence up to the video's end. A segment with video
    /// comes back; one without (or that failed) is deleted.
    pub fn close(mut self) -> Option<Closed> {
        self.flush(None);
        if let Some(a) = self.audio.as_mut()
            && self.frames > 0
            && !self.failed
        {
            let mut tail = a.take_tail(self.ticks);
            tail.extend(a.pad(self.ticks));
            let at = a.run_start();
            let fragment = self.writer.fragment_av_at(&[], &tail, at);
            if !fragment.is_empty() {
                if self.file.write_all(&fragment).is_err() {
                    self.failed = true;
                }
                self.bytes += fragment.len() as u64;
            }
        }
        let ok = !self.failed && self.frames > 0 && self.file.flush().is_ok();
        drop(self.file);
        if !ok {
            let _ = std::fs::remove_file(&self.path);
            return None;
        }
        Some(Closed {
            id: self.id,
            path: self.path,
            started_at: self.started_at,
            duration_ms: self.ticks / 90,
            bytes: self.bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyframe(sps: &str, seq: u64) -> Arc<VideoFrame> {
        let mut data = vec![0, 0, 0, 1];
        data.extend((0..sps.len()).step_by(2).map(|i| u8::from_str_radix(&sps[i..i + 2], 16).unwrap()));
        data.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80, 0, 0, 0, 1, 0x65, 0x88, 0x84]);
        Arc::new(VideoFrame {
            seq,
            data: Arc::from(data),
            keyframe: true,
            ts90k: seq * 9000,
            received: Instant::now(),
            discontinuity: false,
            session: 0,
            codec: camstead_media::VideoCodec::H264,
        })
    }

    /// The E1 Pro's sub stream (896×512) and ffmpeg's 640×360.
    const SPS_896: &str = "67640033ac1514a0e010684000013d800018ce";
    const SPS_640: &str = "67640016acd940a02ff97011000003000100000300140f162d96";

    #[test]
    fn a_file_holds_one_picture_made_from_its_own_sps() {
        let dir = std::env::temp_dir().join(format!("camstead-segment-{}", camstead_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut seg = Segment::create(dir.join("a.mp4"), "a".into(), Utc::now(), false).unwrap();
        // Nothing written yet: no picture to differ from.
        assert!(!seg.other_picture(&keyframe(SPS_640, 0)));
        seg.push(keyframe(SPS_896, 0), (1, 1));
        assert!(!seg.other_picture(&keyframe(SPS_896, 10)), "the same picture");
        assert!(seg.other_picture(&keyframe(SPS_640, 10)), "a new resolution");
        let closed = seg.close().unwrap();
        let (_, init) = camstead_media::mp4::parse_init(&std::fs::read(&closed.path).unwrap()).unwrap();
        assert_eq!((init.width, init.height), (896, 512), "from the SPS, not the size it was given");
        // An SPS this can't read: the size it was given.
        assert_eq!(picture_size(&VideoConfig::Avc(vec![1, 0x42, 0, 0x1e]), (320, 240)), (320, 240));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
