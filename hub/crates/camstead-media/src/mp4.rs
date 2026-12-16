//! A minimal fragmented-MP4 writer for the camera's video, H.264 or (since
//! ADR 0049) H.265, and, since 2026-10-17, the camera's AAC-LC sound (ISO
//! 14496-12/-14/-15): an init segment (`ftyp` + `moov` with `avc1`/`avcC`
//! or `hvc1`/`hvcC`, and `mp4a`/`esds` when there's sound) followed by one
//! `moof` + `mdat` fragment per call to [`Fmp4Writer::fragment`] /
//! [`Fmp4Writer::fragment_av`]. No transcoding: samples are the camera's
//! own access units, video converted from Annex B to length-prefixed form
//! (parameter sets only in the sample entry, as `hvc1` requires and iOS's
//! player wants), sound as it came. G.711 sound (ADR 0050) goes in an
//! `alaw`/`ulaw` sample entry (the QuickTime codes AVFoundation and media3
//! read), each sample a frame of 1024 G.711 samples per channel.
//!
//! Track 1 is always the video (90 kHz); track 2 the sound (its sample
//! rate as timescale). Both start at 0: [`ClipAudio`] places the camera's
//! sound frames against the video by their timestamps, fills holes with
//! silent frames and never runs past the video. [`Joiner`] rebuilds files
//! fragment by fragment (trims, exports) and keeps both tracks in step.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::Arc;

use crate::audio::{AAC_FRAME_SAMPLES, AacFrame, AudioCodec, silent_frame};
use crate::frame::{VideoCodec, VideoFrame};
use crate::h264::{NAL_PPS, NAL_SPS, nal_type};

/// 90 kHz, like RTP video.
pub const TIMESCALE: u32 = 90_000;

const VIDEO_TRACK: u32 = 1;
const AUDIO_TRACK: u32 = 2;

/// One video sample (access unit) for a fragment.
#[derive(Debug, Clone)]
pub struct Sample {
    /// Annex B access unit (start codes), as the media engine carries it.
    pub annexb: Vec<u8>,
    pub keyframe: bool,
    /// Duration in 90 kHz ticks.
    pub duration: u32,
}

/// The sound track: the camera's codec and, for AAC, its
/// AudioSpecificConfig, as its SDP gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioTrack {
    pub codec: AudioCodec,
    /// Empty for G.711.
    pub asc: Vec<u8>,
    pub sample_rate: u32,
    pub channels: u8,
}

impl AudioTrack {
    pub fn from_config(c: &crate::audio::AudioConfig) -> Self {
        Self {
            codec: c.codec,
            asc: c.asc.clone(),
            sample_rate: c.sample_rate,
            channels: c.channels,
        }
    }

    /// G.711 at `sample_rate` (tests and tools).
    pub fn g711(codec: AudioCodec, sample_rate: u32, channels: u8) -> Self {
        Self {
            codec,
            asc: Vec::new(),
            sample_rate,
            channels,
        }
    }

    /// Audio samples (this track's units) at `ticks` of video (90 kHz), rounded.
    fn samples_at(&self, ticks: i64) -> i64 {
        let sr = i128::from(self.sample_rate);
        let t = i128::from(ticks) * sr;
        (if t >= 0 { (t + 45_000) / 90_000 } else { (t - 45_000) / 90_000 }) as i64
    }
}

/// One sound frame for a fragment (`duration` in the track's units): an AAC
/// access unit, or a run of G.711 samples.
#[derive(Debug, Clone)]
pub struct AudioSample {
    pub data: Arc<[u8]>,
    pub duration: u32,
}

pub struct Fmp4Writer {
    sequence: u32,
    decode_time: u64,
    audio: Option<AudioTrack>,
    audio_time: u64,
    /// The video's codec: which NAL units stay out of the samples (set by
    /// [`Self::init_segment`], or given to [`Self::resume`]).
    codec: VideoCodec,
}

/// A video track's decoder configuration: the `avcC` (H.264) or `hvcC`
/// (H.265) record, made from a keyframe's parameter sets. Two keyframes
/// with different ones are two pictures (a new resolution, new encoder
/// settings) that can't share a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoConfig {
    Avc(Vec<u8>),
    Hevc(Vec<u8>),
}

impl VideoConfig {
    /// From the parameter sets in an Annex B keyframe of `codec`.
    pub fn from_keyframe(codec: VideoCodec, annexb: &[u8]) -> Option<Self> {
        match codec {
            VideoCodec::H264 => avcc_from_keyframe(annexb).map(Self::Avc),
            VideoCodec::H265 => crate::h265::hvcc_from_keyframe(annexb).map(Self::Hevc),
        }
    }

    /// From a frame of the media engine (its own codec).
    pub fn of(frame: &VideoFrame) -> Option<Self> {
        Self::from_keyframe(frame.codec, &frame.data)
    }

    pub fn codec(&self) -> VideoCodec {
        match self {
            Self::Avc(_) => VideoCodec::H264,
            Self::Hevc(_) => VideoCodec::H265,
        }
    }

    /// The record's bytes (what the `avcC` / `hvcC` box holds).
    pub fn record(&self) -> &[u8] {
        match self {
            Self::Avc(r) | Self::Hevc(r) => r,
        }
    }

    /// The picture size its SPS describes, cropping applied.
    pub fn dimensions(&self) -> Option<(u32, u32)> {
        match self {
            Self::Avc(r) => crate::h264::AvcConfig::parse(r)?
                .sps
                .first()
                .and_then(|s| crate::sps::dimensions(s)),
            Self::Hevc(r) => crate::h265::hvcc_nals(r)?
                .iter()
                .find(|n| crate::h265::nal_type(n) == crate::h265::NAL_SPS)
                .and_then(|s| crate::h265::parse_sps(s))
                .map(|s| (s.width, s.height)),
        }
    }

    /// The sample entry's and the record box's types.
    fn boxes(&self) -> (&'static [u8; 4], &'static [u8; 4]) {
        match self {
            Self::Avc(_) => (b"avc1", b"avcC"),
            Self::Hevc(_) => (b"hvc1", b"hvcC"),
        }
    }
}

fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn full_box(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(payload.len() + 4);
    p.push(version);
    p.extend_from_slice(&flags.to_be_bytes()[1..]);
    p.extend_from_slice(payload);
    boxed(kind, &p)
}

/// An MPEG-4 descriptor (ISO 14496-1): tag, size, body.
fn descriptor(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    // The 4-byte size form every muxer reads.
    let n = body.len() as u32;
    out.extend_from_slice(&[
        0x80 | ((n >> 21) & 0x7f) as u8,
        0x80 | ((n >> 14) & 0x7f) as u8,
        0x80 | ((n >> 7) & 0x7f) as u8,
        (n & 0x7f) as u8,
    ]);
    out.extend_from_slice(body);
    out
}

/// Split Annex B into NAL units.
pub fn annexb_nals(data: &[u8]) -> Vec<&[u8]> {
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
    let mut nals = Vec::with_capacity(starts.len());
    for (k, &s) in starts.iter().enumerate() {
        let mut end = starts.get(k + 1).map_or(data.len(), |&n| n - 3);
        // A 4-byte start code leaves a trailing zero on the previous NAL.
        while end > s && data[end - 1] == 0 && k + 1 < starts.len() {
            end -= 1;
        }
        if end > s {
            nals.push(&data[s..end]);
        }
    }
    nals
}

/// avcC from the first SPS/PPS found in an Annex B keyframe.
pub fn avcc_from_keyframe(annexb: &[u8]) -> Option<Vec<u8>> {
    let nals = annexb_nals(annexb);
    let sps = nals.iter().find(|n| nal_type(n) == NAL_SPS)?;
    let pps = nals.iter().find(|n| nal_type(n) == NAL_PPS)?;
    if sps.len() < 4 {
        return None;
    }
    let mut v = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    v.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    v.extend_from_slice(sps);
    v.push(1);
    v.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    v.extend_from_slice(pps);
    Some(v)
}

/// Annex B → length-prefixed, without parameter sets (they live in the
/// avcC / hvcC record) or access unit delimiters.
fn length_prefixed(annexb: &[u8], codec: VideoCodec) -> Vec<u8> {
    let mut out = Vec::with_capacity(annexb.len() + 8);
    for nal in annexb_nals(annexb) {
        let left_out = match codec {
            VideoCodec::H264 => matches!(nal_type(nal), NAL_SPS | NAL_PPS | 9),
            VideoCodec::H265 => {
                let t = crate::h265::nal_type(nal);
                crate::h265::is_parameter_set(t) || t == crate::h265::NAL_AUD
            }
        };
        if left_out {
            continue;
        }
        out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        out.extend_from_slice(nal);
    }
    out
}

/// sample_depends_on: 2 = independent (I), 1 = dependent; non-sync flag for P.
fn video_flags(keyframe: bool) -> u32 {
    if keyframe { 0x0200_0000 } else { 0x0101_0000 }
}

/// A video sample ready for a fragment: length-prefixed data.
struct RawVideo<'a> {
    data: std::borrow::Cow<'a, [u8]>,
    duration: u32,
    flags: u32,
}

impl Default for Fmp4Writer {
    fn default() -> Self {
        Self::new()
    }
}

impl Fmp4Writer {
    /// Video only.
    pub fn new() -> Self {
        Self::with_audio(None)
    }

    /// Video, and the camera's sound when `audio` is set.
    pub fn with_audio(audio: Option<AudioTrack>) -> Self {
        Self {
            sequence: 0,
            decode_time: 0,
            audio,
            audio_time: 0,
            codec: VideoCodec::H264,
        }
    }

    /// Goes on after `fragments` fragments that end at `decode_time` (a
    /// time lapse a restart left open, ADR 0039), in a file of `codec`.
    pub fn resume(fragments: u32, decode_time: u64, codec: VideoCodec) -> Self {
        Self {
            sequence: fragments,
            decode_time,
            // A time lapse is pictures only.
            audio: None,
            audio_time: 0,
            codec,
        }
    }

    pub fn codec(&self) -> VideoCodec {
        self.codec
    }

    pub fn audio(&self) -> Option<&AudioTrack> {
        self.audio.as_ref()
    }

    /// Video ticks written so far (where the next fragment starts).
    pub fn decode_time(&self) -> u64 {
        self.decode_time
    }

    /// Audio samples written so far.
    pub fn audio_time(&self) -> u64 {
        self.audio_time
    }

    /// `ftyp` + `moov` for the video track (and the sound's, if any). The
    /// writer takes the video's codec from `video`.
    pub fn init_segment(&mut self, video: &VideoConfig, width: u16, height: u16) -> Vec<u8> {
        self.codec = video.codec();
        let (entry, record) = video.boxes();
        let ftyp = boxed(
            b"ftyp",
            &[b"iso6".as_slice(), &0u32.to_be_bytes(), b"iso6", b"isom", b"mp41", entry].concat(),
        );

        let identity: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];
        let matrix: Vec<u8> = identity.iter().flat_map(|v| v.to_be_bytes()).collect();
        let next_track = if self.audio.is_some() { 3u32 } else { 2 };

        let mut mvhd = Vec::new();
        mvhd.extend_from_slice(&0u32.to_be_bytes()); // creation
        mvhd.extend_from_slice(&0u32.to_be_bytes()); // modification
        mvhd.extend_from_slice(&TIMESCALE.to_be_bytes());
        mvhd.extend_from_slice(&0u32.to_be_bytes()); // duration (fragmented)
        mvhd.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
        mvhd.extend_from_slice(&0x0100u16.to_be_bytes()); // volume
        mvhd.extend_from_slice(&[0; 10]);
        mvhd.extend_from_slice(&matrix);
        mvhd.extend_from_slice(&[0; 24]);
        mvhd.extend_from_slice(&next_track.to_be_bytes());
        let mvhd = full_box(b"mvhd", 0, 0, &mvhd);

        let tkhd = |track: u32, volume: u16, w: u16, h: u16| {
            let mut tkhd = Vec::new();
            tkhd.extend_from_slice(&0u32.to_be_bytes());
            tkhd.extend_from_slice(&0u32.to_be_bytes());
            tkhd.extend_from_slice(&track.to_be_bytes());
            tkhd.extend_from_slice(&0u32.to_be_bytes());
            tkhd.extend_from_slice(&0u32.to_be_bytes()); // duration
            tkhd.extend_from_slice(&[0; 8]);
            tkhd.extend_from_slice(&0u16.to_be_bytes()); // layer
            tkhd.extend_from_slice(&0u16.to_be_bytes()); // alternate group
            tkhd.extend_from_slice(&volume.to_be_bytes());
            tkhd.extend_from_slice(&0u16.to_be_bytes());
            tkhd.extend_from_slice(&matrix);
            tkhd.extend_from_slice(&(u32::from(w) << 16).to_be_bytes());
            tkhd.extend_from_slice(&(u32::from(h) << 16).to_be_bytes());
            full_box(b"tkhd", 0, 0x7, &tkhd) // enabled | in movie | in preview
        };
        let mdhd = |timescale: u32| {
            let mut mdhd = Vec::new();
            mdhd.extend_from_slice(&0u32.to_be_bytes());
            mdhd.extend_from_slice(&0u32.to_be_bytes());
            mdhd.extend_from_slice(&timescale.to_be_bytes());
            mdhd.extend_from_slice(&0u32.to_be_bytes());
            mdhd.extend_from_slice(&0x55c4u16.to_be_bytes()); // language "und"
            mdhd.extend_from_slice(&0u16.to_be_bytes());
            full_box(b"mdhd", 0, 0, &mdhd)
        };
        let url = full_box(b"url ", 0, 1, &[]);
        let dref = full_box(b"dref", 0, 0, &[&1u32.to_be_bytes()[..], &url].concat());
        let dinf = boxed(b"dinf", &dref);
        let empty = 0u32.to_be_bytes();
        let tables = |stsd: Vec<u8>| {
            let stts = full_box(b"stts", 0, 0, &empty);
            let stsc = full_box(b"stsc", 0, 0, &empty);
            let stsz = full_box(b"stsz", 0, 0, &[0u8; 8]);
            let stco = full_box(b"stco", 0, 0, &empty);
            boxed(b"stbl", &[stsd, stts, stsc, stsz, stco].concat())
        };

        let hdlr = full_box(
            b"hdlr",
            0,
            0,
            &[&0u32.to_be_bytes()[..], b"vide", &[0; 12], b"Camstead video\0"].concat(),
        );
        let vmhd = full_box(b"vmhd", 0, 1, &[0; 8]);
        // avc1 or hvc1: the same VisualSampleEntry, then the record.
        let mut sample_entry = Vec::new();
        sample_entry.extend_from_slice(&[0; 6]); // reserved
        sample_entry.extend_from_slice(&1u16.to_be_bytes()); // data reference index
        sample_entry.extend_from_slice(&[0; 16]); // pre-defined / reserved
        sample_entry.extend_from_slice(&width.to_be_bytes());
        sample_entry.extend_from_slice(&height.to_be_bytes());
        sample_entry.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // 72 dpi
        sample_entry.extend_from_slice(&0x0048_0000u32.to_be_bytes());
        sample_entry.extend_from_slice(&0u32.to_be_bytes());
        sample_entry.extend_from_slice(&1u16.to_be_bytes()); // frame count
        sample_entry.extend_from_slice(&[0; 32]); // compressor name
        sample_entry.extend_from_slice(&0x0018u16.to_be_bytes()); // depth
        sample_entry.extend_from_slice(&0xffffu16.to_be_bytes()); // pre-defined -1
        sample_entry.extend_from_slice(&boxed(record, video.record()));
        let sample_entry = boxed(entry, &sample_entry);
        let stsd = full_box(b"stsd", 0, 0, &[&1u32.to_be_bytes()[..], &sample_entry].concat());
        let minf = boxed(b"minf", &[vmhd, dinf.clone(), tables(stsd)].concat());
        let mdia = boxed(b"mdia", &[mdhd(TIMESCALE), hdlr, minf].concat());
        let video = boxed(b"trak", &[tkhd(VIDEO_TRACK, 0, width, height), mdia].concat());

        let trex = |track: u32| {
            let mut trex = Vec::new();
            trex.extend_from_slice(&track.to_be_bytes());
            trex.extend_from_slice(&1u32.to_be_bytes()); // default sample description
            trex.extend_from_slice(&[0; 12]);
            full_box(b"trex", 0, 0, &trex)
        };

        let mut traks = video;
        let mut mvex = trex(VIDEO_TRACK);
        if let Some(a) = &self.audio {
            let hdlr = full_box(
                b"hdlr",
                0,
                0,
                &[&0u32.to_be_bytes()[..], b"soun", &[0; 12], b"Camstead audio\0"].concat(),
            );
            let smhd = full_box(b"smhd", 0, 0, &[0; 4]);
            let mut entry = Vec::new();
            entry.extend_from_slice(&[0; 6]);
            entry.extend_from_slice(&1u16.to_be_bytes()); // data reference index
            entry.extend_from_slice(&[0; 8]);
            entry.extend_from_slice(&u16::from(a.channels).to_be_bytes());
            entry.extend_from_slice(&16u16.to_be_bytes()); // sample size
            entry.extend_from_slice(&[0; 4]);
            entry.extend_from_slice(&(a.sample_rate.min(65_535) << 16).to_be_bytes());
            let entry = match a.codec {
                AudioCodec::Aac => {
                    let dsi = descriptor(0x05, &a.asc);
                    let mut dcd = vec![0x40, 0x15]; // MPEG-4 audio, an audio stream
                    dcd.extend_from_slice(&[0x00, 0x18, 0x00]); // buffer size (6144 bits)
                    dcd.extend_from_slice(&0u32.to_be_bytes()); // max bitrate (unknown)
                    dcd.extend_from_slice(&0u32.to_be_bytes()); // average bitrate
                    dcd.extend_from_slice(&dsi);
                    let dcd = descriptor(0x04, &dcd);
                    let sl = descriptor(0x06, &[0x02]);
                    let es = descriptor(0x03, &[&[0x00, 0x00, 0x00][..], &dcd, &sl].concat());
                    entry.extend_from_slice(&full_box(b"esds", 0, 0, &es));
                    boxed(b"mp4a", &entry)
                }
                // QuickTime's G.711 entries, with the channel layout (`chan`:
                // Core Audio's mono or stereo tag), as ffmpeg's mov muxer
                // writes them (ADR 0050).
                AudioCodec::Pcma | AudioCodec::Pcmu => {
                    let layout: u32 = if a.channels == 2 { (101 << 16) | 2 } else { (100 << 16) | 1 };
                    entry.extend_from_slice(&full_box(b"chan", 0, 0, &[&layout.to_be_bytes()[..], &[0; 8]].concat()));
                    boxed(if a.codec == AudioCodec::Pcma { b"alaw" } else { b"ulaw" }, &entry)
                }
            };
            let stsd = full_box(b"stsd", 0, 0, &[&1u32.to_be_bytes()[..], &entry].concat());
            let minf = boxed(b"minf", &[smhd, dinf, tables(stsd)].concat());
            let mdia = boxed(b"mdia", &[mdhd(a.sample_rate), hdlr, minf].concat());
            traks.extend_from_slice(&boxed(b"trak", &[tkhd(AUDIO_TRACK, 0x0100, 0, 0), mdia].concat()));
            mvex.extend_from_slice(&trex(AUDIO_TRACK));
        }
        let mvex = boxed(b"mvex", &mvex);
        let moov = boxed(b"moov", &[mvhd, traks, mvex].concat());
        [ftyp, moov].concat()
    }

    /// One `moof` + `mdat` with these video samples (the first should be a
    /// keyframe).
    pub fn fragment(&mut self, samples: &[Sample]) -> Vec<u8> {
        self.fragment_av(samples, &[])
    }

    /// One `moof` + `mdat` with video samples and the sound that goes with
    /// them (either may be empty: a sound-only fragment ends a segment).
    /// Sound is dropped when the writer has no sound track.
    pub fn fragment_av(&mut self, samples: &[Sample], audio: &[AudioSample]) -> Vec<u8> {
        self.fragment_av_at(samples, audio, None)
    }

    /// As [`Self::fragment_av`], the sound starting at `audio_at` (its
    /// track's units) when that's later than where it stands: a run of
    /// sound that starts where it was heard ([`ClipAudio::run_start`]).
    pub fn fragment_av_at(&mut self, samples: &[Sample], audio: &[AudioSample], audio_at: Option<u64>) -> Vec<u8> {
        let video: Vec<RawVideo> = samples
            .iter()
            .map(|s| RawVideo {
                data: length_prefixed(&s.annexb, self.codec).into(),
                duration: s.duration,
                flags: video_flags(s.keyframe),
            })
            .collect();
        self.write_fragment(&video, audio, audio_at)
    }

    fn write_fragment(&mut self, video: &[RawVideo], audio: &[AudioSample], audio_at: Option<u64>) -> Vec<u8> {
        let audio = if self.audio.is_some() { audio } else { &[] };
        if video.is_empty() && audio.is_empty() {
            return Vec::new();
        }
        if !audio.is_empty()
            && let Some(at) = audio_at
        {
            self.audio_time = self.audio_time.max(at);
        }
        self.sequence += 1;
        // trun data offsets are filled once the moof's size is known.
        let mut mdat_payload = Vec::new();
        let mut trafs: Vec<(Vec<u8>, usize, usize)> = Vec::new(); // (traf, offset field position in traf, data start in mdat)
        let traf = |track: u32, decode_time: u64, entries: &[(u32, u32, Option<u32>)], data_start: usize| {
            let tfhd = full_box(b"tfhd", 0, 0x02_0000, &track.to_be_bytes()); // default-base-is-moof
            let tfdt = full_box(b"tfdt", 1, 0, &decode_time.to_be_bytes());
            let with_flags = entries.first().is_some_and(|e| e.2.is_some());
            let mut trun = Vec::new();
            trun.extend_from_slice(&(entries.len() as u32).to_be_bytes());
            let offset_at = trun.len();
            trun.extend_from_slice(&0i32.to_be_bytes());
            for (dur, size, flags) in entries {
                trun.extend_from_slice(&dur.to_be_bytes());
                trun.extend_from_slice(&size.to_be_bytes());
                if let Some(f) = flags {
                    trun.extend_from_slice(&f.to_be_bytes());
                }
            }
            // data-offset, sample-duration, sample-size (, sample-flags)
            let trun = full_box(b"trun", 0, if with_flags { 0x0000_0701 } else { 0x0000_0301 }, &trun);
            let offset_in_traf = 8 + tfhd.len() + tfdt.len() + 12 + offset_at;
            (boxed(b"traf", &[tfhd, tfdt, trun].concat()), offset_in_traf, data_start)
        };
        if !video.is_empty() {
            let start = mdat_payload.len();
            let mut entries = Vec::with_capacity(video.len());
            for s in video {
                mdat_payload.extend_from_slice(&s.data);
                entries.push((s.duration, s.data.len() as u32, Some(s.flags)));
            }
            trafs.push(traf(VIDEO_TRACK, self.decode_time, &entries, start));
            self.decode_time += video.iter().map(|s| u64::from(s.duration)).sum::<u64>();
        }
        if !audio.is_empty() {
            let start = mdat_payload.len();
            let mut entries = Vec::with_capacity(audio.len());
            for s in audio {
                mdat_payload.extend_from_slice(&s.data);
                entries.push((s.duration, s.data.len() as u32, None));
            }
            trafs.push(traf(AUDIO_TRACK, self.audio_time, &entries, start));
            self.audio_time += audio.iter().map(|s| u64::from(s.duration)).sum::<u64>();
        }
        let mfhd = full_box(b"mfhd", 0, 0, &self.sequence.to_be_bytes());
        let moof_len = 8 + mfhd.len() + trafs.iter().map(|t| t.0.len()).sum::<usize>();
        let mut moof = Vec::with_capacity(moof_len);
        moof.extend_from_slice(&(moof_len as u32).to_be_bytes());
        moof.extend_from_slice(b"moof");
        moof.extend_from_slice(&mfhd);
        for (mut t, at, data_start) in trafs {
            let data_offset = (moof_len + 8 + data_start) as i32; // past the mdat header
            t[at..at + 4].copy_from_slice(&data_offset.to_be_bytes());
            moof.extend_from_slice(&t);
        }
        let mdat = boxed(b"mdat", &mdat_payload);
        [moof, mdat].concat()
    }
}

// ---------------------------------------------------------------- sound

/// What happened to a frame offered to the sound track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placed {
    Written,
    /// Its time was already written (more than half a frame ago): dropped.
    Late,
    /// It belongs after what may be written now.
    Later,
}

/// Keeps a sound track contiguous: each AAC frame goes where its time is,
/// within half a frame (32 ms at 16 kHz); a hole of a frame or more is
/// filled with silence, a frame that overlaps what's written is dropped,
/// and nothing ends more than half a frame past `limit` (the video's
/// end). That half frame matters at a cut: the frame that straddles it
/// stays with the minute it began in, and the next minute's sound starts
/// in its place instead of half a frame late (2026-10-17: a frame each
/// minute was lost).
#[derive(Debug, Clone)]
struct Placer {
    silent: Option<Arc<[u8]>>,
    written: u64,
    /// The next frame starts a run: it goes exactly where its time is (a
    /// file's first sound, an export part's), not on the last one's heels.
    fresh: bool,
    /// Where the run that just started begins, for the fragment's `tfdt`.
    jump: Option<u64>,
}

const FRAME: u64 = AAC_FRAME_SAMPLES as u64;

impl Placer {
    fn new(track: &AudioTrack) -> Self {
        Self {
            silent: silent_frame(track.codec, track.channels).map(Arc::from),
            written: 0,
            fresh: true,
            jump: None,
        }
    }

    fn place(&mut self, pos: i64, data: &Arc<[u8]>, limit: u64, out: &mut Vec<AudioSample>) -> Placed {
        let half = (FRAME / 2) as i64;
        let written = self.written as i64;
        // A run starts exactly where its first frame was heard (so each
        // file's sound is in step to the sample, not within half a frame);
        // a frame from before the run's start isn't taken.
        if self.fresh && out.is_empty() {
            if pos < written {
                return Placed::Late;
            }
            if pos as u64 + FRAME > limit + FRAME / 2 {
                return Placed::Later;
            }
            self.fresh = false;
            self.written = pos as u64;
            self.jump = Some(self.written);
            out.push(AudioSample {
                data: Arc::clone(data),
                duration: AAC_FRAME_SAMPLES,
            });
            self.written += FRAME;
            return Placed::Written;
        }
        if pos + half < written {
            return Placed::Late;
        }
        // Rounded half down: a frame half a frame ahead goes now, early,
        // rather than after a silent frame, late.
        let holes = if pos > written {
            ((pos - written + half - 1) / FRAME as i64) as u64
        } else {
            0
        };
        // Without a silent frame (an unknown layout) the frame goes on as is.
        let holes = if self.silent.is_some() { holes } else { 0 };
        if self.written + (holes + 1) * FRAME > limit + FRAME / 2 {
            return Placed::Later;
        }
        for _ in 0..holes {
            self.silence(out);
        }
        out.push(AudioSample {
            data: Arc::clone(data),
            duration: AAC_FRAME_SAMPLES,
        });
        self.written += FRAME;
        Placed::Written
    }

    fn silence(&mut self, out: &mut Vec<AudioSample>) {
        if let Some(s) = &self.silent {
            out.push(AudioSample {
                data: Arc::clone(s),
                duration: AAC_FRAME_SAMPLES,
            });
            self.written += FRAME;
        }
    }

    /// Silence up to `limit` (whole frames).
    fn pad(&mut self, limit: u64, out: &mut Vec<AudioSample>) {
        while self.silent.is_some() && self.written + FRAME <= limit {
            self.silence(out);
            self.fresh = false;
        }
    }
}

/// A clip's sound while it's written: the camera's AAC (or G.711) frames
/// wait here until the video they go with is written, and are placed
/// against it by their timestamps (same RTSP session: one clock).
pub struct ClipAudio {
    track: AudioTrack,
    placer: Placer,
    queue: VecDeque<Arc<AacFrame>>,
    /// The last fragment's mapping: (session, its first frame's camera
    /// time, where it starts in the file), 90 kHz.
    map: Option<(u32, u64, u64)>,
}

/// About 30 s of AAC at 16 kHz (more at higher rates is still bounded).
const QUEUE_MAX: usize = 512;

impl ClipAudio {
    pub fn new(track: AudioTrack) -> Self {
        Self {
            placer: Placer::new(&track),
            track,
            queue: VecDeque::new(),
            map: None,
        }
    }

    pub fn track(&self) -> &AudioTrack {
        &self.track
    }

    /// A frame from the camera (others than the track's are left out).
    pub fn push(&mut self, f: Arc<AacFrame>) {
        if f.codec != self.track.codec || f.sample_rate != self.track.sample_rate || f.channels != self.track.channels {
            return;
        }
        self.queue.push_back(f);
        while self.queue.len() > QUEUE_MAX {
            self.queue.pop_front();
        }
    }

    /// The sound for a fragment of video whose first frame (camera time
    /// `first_ts90k`, in `session`) is at `file_start` in the file and
    /// which ends at `file_end` (90 kHz on the file's timeline).
    pub fn take(&mut self, session: u32, first_ts90k: u64, file_start: u64, file_end: u64) -> Vec<AudioSample> {
        self.map = Some((session, first_ts90k, file_start));
        self.drain(file_end)
    }

    /// Frames that came after their fragment, up to `file_end` (the
    /// video's end): placed by the last fragment's mapping.
    pub fn take_tail(&mut self, file_end: u64) -> Vec<AudioSample> {
        self.drain(file_end)
    }

    fn drain(&mut self, file_end: u64) -> Vec<AudioSample> {
        let mut out = Vec::new();
        let Some((session, first_ts90k, file_start)) = self.map else {
            return out;
        };
        let limit = self.track.samples_at(file_end as i64).max(0) as u64;
        while let Some(f) = self.queue.front() {
            if f.session < session {
                self.queue.pop_front();
                continue;
            }
            if f.session > session {
                break;
            }
            let at = file_start as i64 + (f.ts90k as i64 - first_ts90k as i64);
            let pos = self.track.samples_at(at);
            match self.placer.place(pos, &f.data, limit, &mut out) {
                Placed::Written | Placed::Late => {
                    self.queue.pop_front();
                }
                Placed::Later => break,
            }
        }
        out
    }

    /// Whether a frame belongs before camera time `end_ts90k` of `session`
    /// (a segment that ended there still takes it).
    pub fn before(f: &AacFrame, session: u32, end_ts90k: u64) -> bool {
        f.session == session && f.ts90k < end_ts90k
    }

    /// The frames still waiting that belong at or after camera time
    /// `ts90k` of `session` (or to a later session): taken out, for the
    /// segment that starts there.
    pub fn split_off(&mut self, session: u32, ts90k: u64) -> Vec<Arc<AacFrame>> {
        let (keep, later): (VecDeque<_>, VecDeque<_>) = self
            .queue
            .drain(..)
            .partition(|f| Self::before(f, session, ts90k) || f.session < session);
        self.queue = keep;
        later.into()
    }

    /// Silence from what's written up to `file_end` (the clip's end).
    pub fn pad(&mut self, file_end: u64) -> Vec<AudioSample> {
        let mut out = Vec::new();
        let limit = self.track.samples_at(file_end as i64).max(0) as u64;
        self.placer.pad(limit, &mut out);
        out
    }

    /// Where the sound just taken starts, when it opens a run (the file's
    /// first sound): pass it to [`Fmp4Writer::fragment_av_at`].
    pub fn run_start(&mut self) -> Option<u64> {
        self.placer.jump.take()
    }
}

// ---------------------------------------------------------------- reading

/// One `moof` + `mdat` pair in a file written by [`Fmp4Writer`] (the video
/// track's numbers).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    /// Byte offset of the `moof` in the file.
    pub offset: usize,
    /// Length of `moof` + `mdat`.
    pub len: usize,
    /// The video's `tfdt` base media decode time, 90 kHz.
    pub decode_time: u64,
    /// Sum of the video sample durations, 90 kHz.
    pub duration: u64,
}

/// One sample as a fragment lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SampleRef {
    duration: u32,
    size: u32,
    flags: u32,
    /// Absolute offset of its data in the file.
    at: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Traf {
    track: u32,
    decode_time: u64,
    samples: Vec<SampleRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FragRead {
    offset: usize,
    len: usize,
    trafs: Vec<Traf>,
}

impl FragRead {
    fn track(&self, id: u32) -> Option<&Traf> {
        self.trafs.iter().find(|t| t.track == id)
    }
}

/// What a file's init segment says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitInfo {
    /// The video's codec and decoder configuration (avcC or hvcC).
    pub video: VideoConfig,
    pub width: u16,
    pub height: u16,
    /// The sound track, when there is one.
    pub audio: Option<AudioTrack>,
}

fn rd16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn rd32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn rd64(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(d.get(at..at + 8)?.try_into().ok()?))
}

/// Child boxes of `d[start..end]`: (type, box start, payload start, box end).
fn boxes(d: &[u8], start: usize, end: usize) -> Vec<([u8; 4], usize, usize, usize)> {
    let mut out = Vec::new();
    let mut at = start;
    while at + 8 <= end {
        let Some(size) = rd32(d, at).map(|s| s as usize) else { break };
        // Checked: on 32-bit phones (armeabi-v7a) a bogus size wraps `usize`.
        if size < 8 || at.checked_add(size).is_none_or(|e| e > end) {
            break;
        }
        let kind: [u8; 4] = d[at + 4..at + 8].try_into().expect("4 bytes");
        out.push((kind, at, at + 8, at + size));
        at += size;
    }
    out
}

fn child(d: &[u8], start: usize, end: usize, kind: &[u8; 4]) -> Option<(usize, usize)> {
    boxes(d, start, end).into_iter().find(|b| &b.0 == kind).map(|b| (b.2, b.3))
}

/// An MPEG-4 descriptor at `at`: (tag, body start, body end).
fn read_descriptor(d: &[u8], at: usize, end: usize) -> Option<(u8, usize, usize)> {
    let tag = *d.get(at)?;
    let mut len = 0usize;
    let mut i = at + 1;
    for _ in 0..4 {
        let b = *d.get(i)?;
        i += 1;
        len = (len << 7) | usize::from(b & 0x7f);
        if b & 0x80 == 0 {
            break;
        }
    }
    (i + len <= end).then_some((tag, i, i + len))
}

/// The AudioSpecificConfig in an `esds` payload (after version/flags).
fn esds_asc(d: &[u8], start: usize, end: usize) -> Option<Vec<u8>> {
    let (tag, body, body_end) = read_descriptor(d, start, end)?;
    if tag != 0x03 {
        return None;
    }
    let flags = *d.get(body + 2)?;
    let mut at = body + 3;
    if flags & 0x80 != 0 {
        at += 2;
    }
    if flags & 0x40 != 0 {
        at += 1 + usize::from(*d.get(at)?);
    }
    if flags & 0x20 != 0 {
        at += 2;
    }
    let (tag, dcd, dcd_end) = read_descriptor(d, at, body_end)?;
    if tag != 0x04 {
        return None;
    }
    let (tag, dsi, dsi_end) = read_descriptor(d, dcd + 13, dcd_end)?;
    (tag == 0x05).then(|| d[dsi..dsi_end].to_vec())
}

/// The init segment's length and what it says (our own files: one H.264
/// or H.265 track, maybe one AAC track).
pub fn parse_init(d: &[u8]) -> Option<(usize, InitInfo)> {
    let top = boxes(d, 0, d.len());
    let init_len = top.iter().find(|b| &b.0 == b"moof").map_or(d.len(), |b| b.1);
    let moov = top.iter().find(|b| &b.0 == b"moov")?;
    let mut video = None;
    let mut audio = None;
    for (kind, _, tp, te) in boxes(d, moov.2, moov.3) {
        if &kind != b"trak" {
            continue;
        }
        let Some((mp, me)) = child(d, tp, te, b"mdia") else { continue };
        let Some((hp, _)) = child(d, mp, me, b"hdlr") else { continue };
        let handler: &[u8] = d.get(hp + 8..hp + 12)?;
        let Some((ip, ie)) = child(d, mp, me, b"minf") else { continue };
        let Some((sp, se)) = child(d, ip, ie, b"stbl") else { continue };
        let Some((dp, de)) = child(d, sp, se, b"stsd") else { continue };
        // version/flags + entry count, then the first entry.
        let Some(&(ek, _, ep, ee)) = boxes(d, dp + 8, de).first() else {
            continue;
        };
        match (handler, &ek) {
            (b"vide", b"avc1" | b"avc3") => {
                let width = rd16(d, ep + 24)?;
                let height = rd16(d, ep + 26)?;
                let (cp, ce) = child(d, ep + 78, ee, b"avcC")?;
                video = Some((VideoConfig::Avc(d[cp..ce].to_vec()), width, height));
            }
            (b"vide", b"hvc1" | b"hev1") => {
                let width = rd16(d, ep + 24)?;
                let height = rd16(d, ep + 26)?;
                let (cp, ce) = child(d, ep + 78, ee, b"hvcC")?;
                video = Some((VideoConfig::Hevc(d[cp..ce].to_vec()), width, height));
            }
            (b"soun", b"mp4a") => {
                let channels = rd16(d, ep + 16)? as u8;
                let rate = rd32(d, ep + 24)? >> 16;
                if let Some((sp, se)) = child(d, ep + 28, ee, b"esds")
                    && let Some(asc) = esds_asc(d, sp + 4, se)
                {
                    // The ASC's own rate wins (the entry's is 16.16 and caps at 65535).
                    let config = crate::audio::AudioConfig::parse(&asc);
                    audio = Some(AudioTrack {
                        codec: AudioCodec::Aac,
                        sample_rate: config.as_ref().map_or(rate, |c| c.sample_rate),
                        channels: config.as_ref().map_or(channels, |c| c.channels),
                        asc,
                    });
                }
            }
            (b"soun", b"alaw" | b"ulaw") => {
                let codec = if &ek == b"alaw" { AudioCodec::Pcma } else { AudioCodec::Pcmu };
                audio = Some(AudioTrack::g711(codec, rd32(d, ep + 24)? >> 16, rd16(d, ep + 16)? as u8));
            }
            _ => {}
        }
    }
    let (video, width, height) = video?;
    Some((
        init_len,
        InitInfo {
            video,
            width,
            height,
            audio,
        },
    ))
}

/// Every fragment with its track runs.
fn read_fragments(d: &[u8]) -> Option<(usize, Vec<FragRead>)> {
    let top = boxes(d, 0, d.len());
    let init_len = top.iter().find(|b| &b.0 == b"moof").map_or(d.len(), |b| b.1);
    let mut frags = Vec::new();
    let mut i = 0;
    while i < top.len() {
        let (kind, start, payload, end) = top[i];
        if &kind != b"moof" {
            i += 1;
            continue;
        }
        let mdat_end = match top.get(i + 1) {
            Some(next) if &next.0 == b"mdat" => next.3,
            _ => end,
        };
        let mut trafs = Vec::new();
        // Without a base, a traf's data follows the previous one's.
        let mut next_data = None::<usize>;
        for (ck, _cs, cp, ce) in boxes(d, payload, end) {
            if &ck != b"traf" {
                continue;
            }
            let (mut track, mut base, mut decode_time) = (0u32, None::<usize>, 0u64);
            let (mut def_dur, mut def_size, mut def_flags) = (0u32, 0u32, 0u32);
            let mut samples = Vec::new();
            for (tk, _ts, tp, _te) in boxes(d, cp, ce) {
                match &tk {
                    b"tfhd" => {
                        let flags = rd32(d, tp)? & 0x00ff_ffff;
                        track = rd32(d, tp + 4)?;
                        let mut at = tp + 8;
                        if flags & 0x01 != 0 {
                            // Never truncated (32-bit `usize`): one past
                            // the file is no fragment.
                            base = Some(usize::try_from(rd64(d, at)?).ok()?);
                            at += 8;
                        } else if flags & 0x02_0000 != 0 {
                            base = Some(start);
                        }
                        if flags & 0x02 != 0 {
                            at += 4;
                        }
                        if flags & 0x08 != 0 {
                            def_dur = rd32(d, at)?;
                            at += 4;
                        }
                        if flags & 0x10 != 0 {
                            def_size = rd32(d, at)?;
                            at += 4;
                        }
                        if flags & 0x20 != 0 {
                            def_flags = rd32(d, at)?;
                        }
                    }
                    b"tfdt" => {
                        decode_time = if d[tp] == 1 {
                            rd64(d, tp + 4)?
                        } else {
                            u64::from(rd32(d, tp + 4)?)
                        };
                    }
                    b"trun" => {
                        let flags = rd32(d, tp)? & 0x00ff_ffff;
                        let count = rd32(d, tp + 4)? as usize;
                        let mut at = tp + 8;
                        let mut data = base.or(next_data).unwrap_or(start);
                        if flags & 0x1 != 0 {
                            data = data.checked_add_signed(rd32(d, at)? as i32 as isize)?;
                            at += 4;
                        }
                        let first_flags = if flags & 0x4 != 0 {
                            let f = rd32(d, at)?;
                            at += 4;
                            Some(f)
                        } else {
                            None
                        };
                        for s in 0..count {
                            let mut field = |bit: u32, default: u32| -> Option<u32> {
                                if flags & bit != 0 {
                                    let v = rd32(d, at)?;
                                    at += 4;
                                    Some(v)
                                } else {
                                    Some(default)
                                }
                            };
                            let duration = field(0x100, def_dur)?;
                            let size = field(0x200, def_size)?;
                            let mut sflags = field(0x400, def_flags)?;
                            if s == 0
                                && let Some(f) = first_flags
                            {
                                sflags = f;
                            }
                            field(0x800, 0)?; // composition offset (none of ours)
                            let next = data.checked_add(size as usize).filter(|&e| e <= d.len())?;
                            samples.push(SampleRef {
                                duration,
                                size,
                                flags: sflags,
                                at: data,
                            });
                            data = next;
                        }
                        next_data = Some(data);
                    }
                    _ => {}
                }
            }
            trafs.push(Traf {
                track,
                decode_time,
                samples,
            });
        }
        frags.push(FragRead {
            offset: start,
            len: mdat_end - start,
            trafs,
        });
        i += if mdat_end > end { 2 } else { 1 };
    }
    Some((init_len, frags))
}

/// Split a file into its init segment length and fragments (the video's
/// times).
pub fn parse(d: &[u8]) -> Option<(usize, Vec<Fragment>)> {
    let (init_len, frags) = read_fragments(d)?;
    let mut out = Vec::new();
    for f in frags {
        // A sound-only fragment (a segment's tail) has no video time.
        let Some(v) = f.track(VIDEO_TRACK) else { continue };
        out.push(Fragment {
            offset: f.offset,
            len: f.len,
            decode_time: v.decode_time,
            duration: v.samples.iter().map(|s| u64::from(s.duration)).sum(),
        });
    }
    Some((init_len, out))
}

/// Total video duration in 90 kHz ticks.
pub fn duration_ticks(d: &[u8]) -> u64 {
    parse(d).map_or(0, |(_, f)| f.iter().map(|x| x.duration).sum())
}

/// The sound track's samples (its own units), 0 without one.
pub fn audio_samples(d: &[u8]) -> u64 {
    read_fragments(d).map_or(0, |(_, frags)| {
        frags
            .iter()
            .filter_map(|f| f.track(AUDIO_TRACK))
            .flat_map(|t| t.samples.iter())
            .map(|s| u64::from(s.duration))
            .sum()
    })
}

/// Every sound sample: where it starts (the track's units) and its bytes
/// (tests and QA tools check what went where).
pub fn sound_samples(d: &[u8]) -> Vec<(u64, Vec<u8>)> {
    let Some((_, frags)) = read_fragments(d) else { return Vec::new() };
    let mut out = Vec::new();
    for t in frags.iter().filter_map(|f| f.track(AUDIO_TRACK)) {
        let mut at = t.decode_time;
        for s in &t.samples {
            out.push((at, d[s.at..s.at + s.size as usize].to_vec()));
            at += u64::from(s.duration);
        }
    }
    out
}

/// Keep the fragments overlapping `[start, end)` (ticks from the start of the
/// file, rounded outwards to fragment = keyframe boundaries) and renumber
/// them so the result starts at time 0, with its sound. `None` if nothing
/// is selected.
pub fn trim(d: &[u8], start: u64, end: u64) -> Option<Vec<u8>> {
    trim_with_offset(d, start, end).map(|(bytes, _)| bytes)
}

/// Like [`trim`], also returning where the kept part starts in the original (ticks).
pub fn trim_with_offset(d: &[u8], start: u64, end: u64) -> Option<(Vec<u8>, u64)> {
    let (_, init) = parse_init(d)?;
    let audio = init.audio.clone();
    let mut j = Joiner::new(Vec::new(), &init, audio).ok()?;
    let (offset, _) = j.add(d, start, end).ok()??;
    let (bytes, _) = j.finish().ok()?;
    Some((bytes, offset))
}

// ---------------------------------------------------------------- joining

#[derive(Debug, thiserror::Error)]
pub enum JoinError {
    #[error("not one of our MP4 files")]
    Unreadable,
    /// Another picture (another codec, avcC / hvcC or size): it can't share the track.
    #[error("another kind of video")]
    OtherVideo,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// What [`Joiner::finish`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Joined {
    /// Video, 90 kHz.
    pub duration_ticks: u64,
    pub bytes: u64,
    pub audio: bool,
}

/// One MP4 rebuilt from parts of others (a trim, or minutes joined into an
/// export), fragment by fragment, without re-encoding: the video runs on
/// where the last part ended, and each part's sound keeps its place
/// against its own video (silence where a part has none).
pub struct Joiner<W: Write> {
    out: W,
    writer: Fmp4Writer,
    init: InitInfo,
    placer: Option<Placer>,
    bytes: u64,
}

impl<W: Write> Joiner<W> {
    /// Writes the init segment: `init`'s video, and `audio` as the sound
    /// track (none: video only).
    pub fn new(mut out: W, init: &InitInfo, audio: Option<AudioTrack>) -> std::io::Result<Self> {
        let mut writer = Fmp4Writer::with_audio(audio.clone());
        let head = writer.init_segment(&init.video, init.width, init.height);
        out.write_all(&head)?;
        Ok(Self {
            out,
            placer: audio.as_ref().map(Placer::new),
            writer,
            init: init.clone(),
            bytes: head.len() as u64,
        })
    }

    /// Video written so far, 90 kHz.
    pub fn duration_ticks(&self) -> u64 {
        self.writer.decode_time()
    }

    /// Adds the fragments of `data` overlapping `[from, to)` (ticks from the
    /// start of its video, rounded outwards to keyframes). Answers where
    /// the kept part starts in it and how long it is, or `None` when
    /// nothing overlaps.
    pub fn add(&mut self, data: &[u8], from: u64, to: u64) -> Result<Option<(u64, u64)>, JoinError> {
        let (_, init) = parse_init(data).ok_or(JoinError::Unreadable)?;
        if init.video != self.init.video || (init.width, init.height) != (self.init.width, self.init.height) {
            return Err(JoinError::OtherVideo);
        }
        let (_, frags) = read_fragments(data).ok_or(JoinError::Unreadable)?;
        let base = frags
            .iter()
            .find_map(|f| f.track(VIDEO_TRACK).map(|t| t.decode_time))
            .ok_or(JoinError::Unreadable)?;
        let video_span = |f: &FragRead| {
            f.track(VIDEO_TRACK).map(|t| {
                let a = t.decode_time - base;
                (a, a + t.samples.iter().map(|s| u64::from(s.duration)).sum::<u64>().max(1))
            })
        };
        let keep: Vec<&FragRead> = frags
            .iter()
            .filter(|f| video_span(f).is_some_and(|(a, b)| a < to && b > from))
            .collect();
        let Some(first) = keep.first().and_then(|f| f.track(VIDEO_TRACK)) else {
            return Ok(None);
        };
        // The part's sound counts only when it's the same as the track's.
        let same_audio = init.audio.is_some() && init.audio.as_ref() == self.writer.audio();
        let shift = first.decode_time;
        let out_start = self.writer.decode_time();
        let track = self.writer.audio().cloned();
        // A part with sound starts its run where its first frame was heard.
        if same_audio && let Some(p) = self.placer.as_mut() {
            p.fresh = true;
        }
        let mut kept_ticks = 0u64;
        for (n, f) in keep.iter().enumerate() {
            let v = f.track(VIDEO_TRACK).expect("kept fragments have video");
            let video: Vec<RawVideo> = v
                .samples
                .iter()
                .map(|s| RawVideo {
                    data: (&data[s.at..s.at + s.size as usize]).into(),
                    duration: s.duration,
                    flags: s.flags,
                })
                .collect();
            let ticks: u64 = video.iter().map(|s| u64::from(s.duration)).sum();
            kept_ticks += ticks;
            let mut audio = Vec::new();
            if let (Some(t), Some(p), true) = (&track, self.placer.as_mut(), same_audio) {
                // Sound written in this fragment and, after the last one,
                // in the sound-only tail that may follow it.
                let mut sources: Vec<&Traf> = f.track(AUDIO_TRACK).into_iter().collect();
                if n + 1 == keep.len()
                    && let Some(i) = frags.iter().position(|x| std::ptr::eq(x, *f))
                {
                    sources.extend(
                        frags[i + 1..]
                            .iter()
                            .take_while(|x| x.track(VIDEO_TRACK).is_none())
                            .filter_map(|x| x.track(AUDIO_TRACK)),
                    );
                }
                let end = t.samples_at((out_start + (v.decode_time - shift) + ticks) as i64).max(0) as u64;
                for a in sources {
                    let mut at = a.decode_time;
                    for s in &a.samples {
                        // Its time against the part's kept video, then on ours.
                        let in_part = at as i64 - t.samples_at(shift as i64);
                        let pos = t.samples_at(out_start as i64) + in_part;
                        let bytes: Arc<[u8]> = Arc::from(&data[s.at..s.at + s.size as usize]);
                        p.place(pos, &bytes, end, &mut audio);
                        at += u64::from(s.duration);
                    }
                }
            }
            let at = self.placer.as_mut().and_then(|p| p.jump.take());
            let bytes = self.writer.write_fragment(&video, &audio, at);
            self.out.write_all(&bytes)?;
            self.bytes += bytes.len() as u64;
        }
        // A part without sound (or a short one) is silence up to its end.
        if let (Some(t), Some(p)) = (&track, self.placer.as_mut()) {
            let mut pad = Vec::new();
            p.pad(t.samples_at(self.writer.decode_time() as i64).max(0) as u64, &mut pad);
            if !pad.is_empty() {
                let bytes = self.writer.write_fragment(&[], &pad, None);
                self.out.write_all(&bytes)?;
                self.bytes += bytes.len() as u64;
            }
        }
        Ok(Some((shift - base, kept_ticks)))
    }

    pub fn finish(mut self) -> std::io::Result<(W, Joined)> {
        self.out.flush()?;
        let joined = Joined {
            duration_ticks: self.writer.decode_time(),
            bytes: self.bytes,
            audio: self.writer.audio().is_some(),
        };
        Ok((self.out, joined))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS: [u8; 9] = [0x67, 0x42, 0xc0, 0x1e, 0xda, 0x02, 0x80, 0x2d, 0xd0];
    const PPS: [u8; 4] = [0x68, 0xce, 0x3c, 0x80];
    /// 16 kHz mono AAC-LC (the E1 Pro's).
    const ASC: [u8; 2] = [0x14, 0x08];

    fn annexb(nals: &[&[u8]]) -> Vec<u8> {
        nals.iter().flat_map(|n| [&[0u8, 0, 0, 1][..], n].concat()).collect()
    }

    fn track() -> AudioTrack {
        AudioTrack {
            codec: AudioCodec::Aac,
            asc: ASC.to_vec(),
            sample_rate: 16_000,
            channels: 1,
        }
    }

    #[test]
    fn splits_annexb_with_3_and_4_byte_start_codes() {
        let data = [&[0u8, 0, 0, 1, 0x67, 1][..], &[0, 0, 1, 0x68, 2], &[0, 0, 0, 1, 0x65, 3, 0]].concat();
        let nals = annexb_nals(&data);
        assert_eq!(nals, vec![&[0x67, 1][..], &[0x68, 2][..], &[0x65, 3, 0][..]]);
    }

    #[test]
    fn builds_avcc_and_boxes() {
        let key = annexb(&[&SPS, &PPS, &[0x65, 0x88, 0x84]]);
        let avcc = avcc_from_keyframe(&key).unwrap();
        assert_eq!(&avcc[..4], &[1, 0x42, 0xc0, 0x1e]);
        let mut w = Fmp4Writer::new();
        let init = w.init_segment(&VideoConfig::Avc(avcc), 640, 480);
        assert_eq!(&init[4..8], b"ftyp");
        assert!(init.windows(4).any(|x| x == b"avcC"));
        assert!(!init.windows(4).any(|x| x == b"mp4a"), "no sound track without sound");
        let frag = w.fragment(&[
            Sample {
                annexb: key.clone(),
                keyframe: true,
                duration: 9000,
            },
            Sample {
                annexb: annexb(&[&[0x41, 0x9a]]),
                keyframe: false,
                duration: 9000,
            },
        ]);
        assert_eq!(&frag[4..8], b"moof");
        // The mdat holds only the slices (no SPS/PPS), length-prefixed.
        let mdat_at = frag.windows(4).position(|x| x == b"mdat").unwrap();
        let mdat = &frag[mdat_at + 4..];
        assert_eq!(mdat, &[0, 0, 0, 3, 0x65, 0x88, 0x84, 0, 0, 0, 2, 0x41, 0x9a]);
        let frag2 = w.fragment(&[Sample {
            annexb: key,
            keyframe: true,
            duration: 9000,
        }]);
        assert!(frag2.windows(4).any(|x| x == b"tfdt"));
    }

    fn gop(key: &[u8]) -> Vec<Sample> {
        let mut gop = vec![Sample {
            annexb: key.to_vec(),
            keyframe: true,
            duration: 9000,
        }];
        gop.extend((0..9).map(|_| Sample {
            annexb: annexb(&[&[0x41, 0x9a]]),
            keyframe: false,
            duration: 9000,
        }));
        gop
    }

    fn clip(seconds: usize) -> Vec<u8> {
        let key = annexb(&[&SPS, &PPS, &[0x65, 0x88, 0x84]]);
        let mut w = Fmp4Writer::new();
        let mut out = w.init_segment(&VideoConfig::Avc(avcc_from_keyframe(&key).unwrap()), 640, 480);
        for _ in 0..seconds {
            out.extend(w.fragment(&gop(&key)));
        }
        out
    }

    /// `seconds` of 10 fps video, a keyframe each second, with one AAC
    /// frame per 64 ms (its first byte says which) and a sound-only tail.
    fn clip_with_sound(seconds: usize) -> Vec<u8> {
        let key = annexb(&[&SPS, &PPS, &[0x65, 0x88, 0x84]]);
        let mut w = Fmp4Writer::with_audio(Some(track()));
        let mut out = w.init_segment(&VideoConfig::Avc(avcc_from_keyframe(&key).unwrap()), 640, 480);
        let mut n = 0u8;
        for s in 0..seconds {
            // 15.625 frames a second: whole frames up to this second's end.
            let mut audio = Vec::new();
            while (u64::from(n) + 1) * FRAME <= (s as u64 + 1) * 16_000 - 400 {
                audio.push(AudioSample {
                    data: Arc::from(&[n, 0xaa][..]),
                    duration: AAC_FRAME_SAMPLES,
                });
                n += 1;
            }
            out.extend(w.fragment_av(&gop(&key), &audio));
        }
        out.extend(w.fragment_av(
            &[],
            &[AudioSample {
                data: Arc::from(&[n, 0xbb][..]),
                duration: AAC_FRAME_SAMPLES,
            }],
        ));
        out
    }

    #[test]
    fn parses_fragments_and_duration() {
        let c = clip(5);
        let (init, frags) = parse(&c).unwrap();
        assert!(init > 0);
        assert_eq!(frags.len(), 5);
        assert_eq!(frags[2].decode_time, 2 * 90_000);
        assert_eq!(duration_ticks(&c), 5 * 90_000);
        assert_eq!(audio_samples(&c), 0);
    }

    #[test]
    fn a_data_offset_out_of_the_file_is_no_fragment() {
        // Its samples once started at `usize::MAX`, and `data + size`
        // wrapped (a panic in debug, a slice past the file in release); a
        // 32-bit phone's `usize` wraps far sooner.
        let mut c = clip(1);
        let moof = c.windows(4).position(|w| w == b"moof").unwrap() - 4;
        let trun = c.windows(4).position(|w| w == b"trun").unwrap();
        let offset = -i32::try_from(moof).unwrap() - 1;
        c[trun + 12..trun + 16].copy_from_slice(&offset.to_be_bytes());
        assert!(parse(&c).is_none());
        assert!(trim(&c, 0, 90_000).is_none());
        assert!(sound_samples(&c).is_empty());
    }

    #[test]
    fn trims_at_keyframes_and_rebases_time() {
        let c = clip(10);
        // 2.5 s .. 6.2 s → the fragments starting at 2, 3, 4, 5 and 6 s.
        let (t, offset) = trim_with_offset(&c, 225_000, 558_000).unwrap();
        assert_eq!(offset, 2 * 90_000);
        let (_, frags) = parse(&t).unwrap();
        assert_eq!(frags.len(), 5);
        assert_eq!(frags[0].decode_time, 0, "starts at 0");
        assert_eq!(frags[4].decode_time, 4 * 90_000);
        assert_eq!(duration_ticks(&t), 5 * 90_000);
        assert!(trim(&c, 50 * 90_000, 60 * 90_000).is_none(), "nothing selected");
        // The samples survive byte for byte.
        let (_, a) = read_fragments(&c).unwrap();
        let (_, b) = read_fragments(&t).unwrap();
        let bytes = |d: &[u8], f: &FragRead| -> Vec<u8> {
            f.track(VIDEO_TRACK)
                .unwrap()
                .samples
                .iter()
                .flat_map(|s| d[s.at..s.at + s.size as usize].to_vec())
                .collect()
        };
        assert_eq!(bytes(&c, &a[2]), bytes(&t, &b[0]));
    }

    #[test]
    fn writes_and_reads_a_sound_track() {
        let c = clip_with_sound(3);
        let (_, init) = parse_init(&c).unwrap();
        assert_eq!(init.audio, Some(track()));
        assert_eq!((init.width, init.height), (640, 480));
        let (_, frags) = read_fragments(&c).unwrap();
        assert_eq!(frags.len(), 4, "3 fragments and the sound-only tail");
        let a = frags[1].track(AUDIO_TRACK).unwrap();
        assert_eq!(a.decode_time, 15 * FRAME, "the second second's sound starts after the first's");
        assert_eq!(c[a.samples[0].at], 15, "its first frame");
        assert!(frags[3].track(VIDEO_TRACK).is_none());
        // Durations: the video's 3 s, the sound's 47 frames (3.008 s).
        assert_eq!(duration_ticks(&c), 3 * 90_000);
        assert_eq!(audio_samples(&c), 47 * FRAME);
    }

    #[test]
    fn a_trim_keeps_the_sound_in_step() {
        let c = clip_with_sound(6);
        // 2.0 s .. 4.0 s.
        let t = trim(&c, 2 * 90_000, 4 * 90_000 - 1).unwrap();
        assert_eq!(duration_ticks(&t), 2 * 90_000);
        let (_, frags) = read_fragments(&t).unwrap();
        let first = frags[0].track(AUDIO_TRACK).unwrap();
        // The sound at 2.0 s in the original: frame 31 starts at 1.984 s,
        // 16 ms before the cut, and is left out; frame 32 at 2.048 s opens
        // the trimmed sound exactly there, 48 ms in.
        assert_eq!(first.decode_time, 768);
        assert_eq!(t[first.samples[0].at], 32);
        // Up to the video's end: frames 32–61.
        assert_eq!(audio_samples(&t), 30 * FRAME);
    }

    #[test]
    fn joins_parts_end_to_end_with_their_sound() {
        let a = clip_with_sound(3);
        let b = clip(2);
        let (_, init) = parse_init(&a).unwrap();
        let mut j = Joiner::new(Vec::new(), &init, init.audio.clone()).unwrap();
        assert_eq!(j.add(&a, 0, u64::MAX).unwrap(), Some((0, 3 * 90_000)));
        assert_eq!(j.add(&b, 0, u64::MAX).unwrap(), Some((0, 2 * 90_000)), "video without sound");
        let (out, joined) = j.finish().unwrap();
        assert_eq!(joined.duration_ticks, 5 * 90_000);
        assert_eq!(joined.bytes, out.len() as u64);
        assert_eq!(duration_ticks(&out), 5 * 90_000);
        // The second part is silence: 5 s = 78.125 frames.
        assert_eq!(audio_samples(&out), 78 * FRAME);
        let (_, frags) = read_fragments(&out).unwrap();
        let video: Vec<u64> = frags.iter().filter_map(|f| f.track(VIDEO_TRACK)).map(|t| t.decode_time).collect();
        assert_eq!(video, (0..5).map(|s| s * 90_000).collect::<Vec<_>>());
        // The sound runs on without a hole or an overlap.
        let mut next = 0;
        for t in frags.iter().filter_map(|f| f.track(AUDIO_TRACK)) {
            assert_eq!(t.decode_time, next);
            next += t.samples.iter().map(|s| u64::from(s.duration)).sum::<u64>();
        }
        // Another picture can't join.
        let other = {
            let key = annexb(&[&[0x67, 0x64, 0x00, 0x28, 0xac], &PPS, &[0x65, 0x88]]);
            let mut w = Fmp4Writer::new();
            let mut o = w.init_segment(&VideoConfig::Avc(avcc_from_keyframe(&key).unwrap()), 1280, 720);
            o.extend(w.fragment(&gop(&key)));
            o
        };
        let mut j = Joiner::new(Vec::new(), &init, None).unwrap();
        assert!(matches!(j.add(&other, 0, u64::MAX), Err(JoinError::OtherVideo)));
    }

    fn aac(n: u64, session: u32, ts90k: u64) -> Arc<AacFrame> {
        Arc::new(AacFrame {
            data: Arc::from(&[n as u8][..]),
            ts90k,
            ts: ts90k * 16 / 90,
            sample_rate: 16_000,
            channels: 1,
            codec: AudioCodec::Aac,
            received: std::time::Instant::now(),
            session,
        })
    }

    /// AAC frame `n`'s camera time: 64 ms each, from `t0`.
    fn at(n: u64, t0: u64) -> u64 {
        t0 + n * 5760
    }

    #[test]
    fn sound_is_placed_by_its_timestamps_and_holes_are_silence() {
        let mut ca = ClipAudio::new(track());
        let t0 = 1_000_000;
        // Sound from 200 ms before the first keyframe (at t0 + 18000).
        for n in 0..20 {
            ca.push(aac(n, 1, at(n, t0)));
        }
        // A fragment of 1 s from the keyframe at camera time t0 + 18000.
        let first = ca.take(1, t0 + 18_000, 0, 90_000);
        // Frames 0–3 (heard before it) are left out; frame 4, 56 ms in,
        // opens the sound there.
        assert_eq!(first[0].data[0], 4);
        assert_eq!(ca.run_start(), Some(896));
        assert_eq!(ca.run_start(), None, "said once");
        assert_eq!(first.len(), 15, "frames ending within half a frame of the second");
        // Frame 19 belongs to the next second; then a hole of 3 frames.
        for n in 23..40 {
            ca.push(aac(n, 1, at(n, t0)));
        }
        let second = ca.take(1, t0 + 108_000, 90_000, 180_000);
        let ids: Vec<u8> = second.iter().map(|s| s.data[0]).collect();
        let silent = crate::audio::silent_aac(1).unwrap()[0];
        assert_eq!(&ids[..5], &[19, silent, silent, silent, 23], "the hole is silence");
        assert_eq!(ids[5], 24);
        assert_eq!(ca.placer.written, 896 + 30 * FRAME);
        assert_eq!(ca.run_start(), None, "the run goes on");
        // A frame from an older session is dropped; the end is padded.
        ca.push(aac(99, 0, 0));
        let pad = ca.pad(4 * 90_000);
        assert_eq!(pad.len(), 31);
        assert_eq!(ca.placer.written, 896 + 61 * FRAME, "silence up to 4 s, whole frames");
    }

    #[test]
    fn a_reconnect_starts_a_new_mapping() {
        let mut ca = ClipAudio::new(track());
        for n in 0..10 {
            ca.push(aac(n, 1, at(n, 500_000)));
        }
        let a = ca.take(1, 500_000, 0, 45_000);
        assert_eq!(a.len(), 8, "0.5 s: 7.8 frames, the last half a frame over");
        // The camera came back: a new session, its clock from about 0. The
        // old session's frames 8–9 are dropped.
        for n in 0..10 {
            ca.push(aac(100 + n, 2, at(n, 0)));
        }
        let b = ca.take(2, 0, 45_000, 90_000);
        // Frame 100 belongs at 0.5 s, 12 ms before the first session's
        // sound ends: it goes on there, 12 ms late, with no silence first.
        assert_eq!(b[0].data[0], 100);
        assert_eq!(b.len(), 8);
        assert_eq!(ca.placer.written, 16 * FRAME);
    }

    #[test]
    fn a_segment_takes_the_sound_that_comes_after_its_cut() {
        let mut ca = ClipAudio::new(track());
        for n in 0..14 {
            ca.push(aac(n, 1, at(n, 0)));
        }
        // The segment's video ends at 1 s; frames up to 0.896 s have come.
        let v = ca.take(1, 0, 0, 90_000);
        assert_eq!(v.len(), 14);
        // Frame 14 (0.896–0.960 s) comes after the cut and still belongs.
        let late = aac(14, 1, at(14, 0));
        assert!(ClipAudio::before(&late, 1, 90_000));
        ca.push(late);
        let tail = ca.take_tail(90_000);
        assert_eq!(tail.len(), 1);
        assert!(!ClipAudio::before(&aac(16, 1, at(16, 0)), 1, 90_000));
    }

    // ---------------------------------------------------------------- G.711 (ADR 0050)

    /// G.711 frame `n` (1024 samples per channel, every byte `n`) at camera
    /// time `ts90k`, 8 kHz.
    fn g711(n: u8, codec: AudioCodec, channels: u8, session: u32, ts90k: u64) -> Arc<AacFrame> {
        Arc::new(AacFrame {
            data: Arc::from(vec![n; AAC_FRAME_SAMPLES as usize * usize::from(channels)]),
            ts90k,
            ts: ts90k * 8 / 90,
            sample_rate: 8_000,
            channels,
            codec,
            received: std::time::Instant::now(),
            session,
        })
    }

    /// A G.711 frame's length at 8 kHz on the 90 kHz clock: 128 ms.
    const G711_TICKS: u64 = 11_520;

    /// `seconds` of video with G.711 placed by `ClipAudio` as the recorders
    /// do: a frame every 128 ms from the first keyframe, frame 9 lost.
    fn clip_with_g711(seconds: u64, codec: AudioCodec, channels: u8) -> Vec<u8> {
        let key = annexb(&[&SPS, &PPS, &[0x65, 0x88, 0x84]]);
        let track = AudioTrack::g711(codec, 8_000, channels);
        let mut ca = ClipAudio::new(track.clone());
        let mut w = Fmp4Writer::with_audio(Some(track));
        let mut out = w.init_segment(&VideoConfig::Avc(avcc_from_keyframe(&key).unwrap()), 640, 480);
        let t0 = 700_000;
        for n in (0..(seconds * 8)).filter(|n| *n != 9) {
            ca.push(g711(n as u8, codec, channels, 3, t0 + n * G711_TICKS));
        }
        for s in 0..seconds {
            let audio = ca.take(3, t0 + s * 90_000, s * 90_000, (s + 1) * 90_000);
            let at = ca.run_start();
            out.extend(w.fragment_av_at(&gop(&key), &audio, at));
        }
        out
    }

    #[test]
    fn writes_and_reads_g711_tracks() {
        for (codec, channels, entry, layout) in [
            (AudioCodec::Pcma, 1u8, b"alaw", 0x0064_0001u32),
            (AudioCodec::Pcmu, 2, b"ulaw", 0x0065_0002),
        ] {
            let c = clip_with_g711(3, codec, channels);
            let init_len = parse(&c).unwrap().0;
            let init = &c[..init_len];
            assert!(init.windows(4).any(|x| x == entry), "{entry:?} sample entry");
            assert!(!init.windows(4).any(|x| x == b"esds" || x == b"mp4a"));
            let chan = init.windows(4).position(|x| x == b"chan").expect("a channel layout");
            assert_eq!(rd32(init, chan + 8), Some(layout), "Core Audio's mono or stereo tag");
            let (_, info) = parse_init(&c).unwrap();
            assert_eq!(info.audio, Some(AudioTrack::g711(codec, 8_000, channels)));
            // 3 s of video; the sound up to half a frame past it: 23
            // frames of 128 ms, the lost one silent.
            assert_eq!(duration_ticks(&c), 3 * 90_000);
            assert_eq!(audio_samples(&c), 23 * FRAME);
            let sound = sound_samples(&c);
            let bytes = AAC_FRAME_SAMPLES as usize * usize::from(channels);
            assert!(sound.iter().all(|(_, d)| d.len() == bytes), "whole frames");
            let firsts: Vec<u8> = sound.iter().map(|(_, d)| d[0]).collect();
            let silence = codec.silence_byte().unwrap();
            assert_eq!(&firsts[7..11], &[7, 8, silence, 10], "the lost frame is silence");
            assert!(sound[9].1.iter().all(|b| *b == silence));
            assert!(sound.windows(2).all(|w| w[1].0 == w[0].0 + FRAME), "contiguous");
        }
    }

    #[test]
    fn g711_sound_is_trimmed_and_joined_in_step() {
        let a = clip_with_g711(4, AudioCodec::Pcmu, 1);
        // 1.0 s .. 3.0 s: frame 8 starts at 1.024 s, 24 ms in.
        let t = trim(&a, 90_000, 3 * 90_000 - 1).unwrap();
        let sound = sound_samples(&t);
        assert_eq!((sound[0].0, sound[0].1[0]), (192, 8));
        assert_eq!(sound.last().unwrap().1[0], 22, "the kept video's frames, no more");
        // A part without sound is silence; each part's sound starts where
        // it was heard and runs on unbroken.
        let (_, init) = parse_init(&a).unwrap();
        let mut j = Joiner::new(Vec::new(), &init, init.audio.clone()).unwrap();
        j.add(&a, 0, u64::MAX).unwrap();
        j.add(&clip(2), 0, u64::MAX).unwrap();
        j.add(&a, 0, 2 * 90_000).unwrap();
        let (out, joined) = j.finish().unwrap();
        assert!(joined.audio);
        assert_eq!(duration_ticks(&out), 8 * 90_000);
        let sound = sound_samples(&out);
        let starts: Vec<u64> = sound.iter().map(|s| s.0).collect();
        assert_eq!(starts.len(), 31 + 15 + 16);
        assert!(
            starts[..46].windows(2).all(|w| w[1] == w[0] + FRAME),
            "the first part, then silence"
        );
        assert_eq!(starts[46], 48_000, "the last part's sound at 6 s");
        assert!(starts[46..].windows(2).all(|w| w[1] == w[0] + FRAME));
        let firsts: Vec<u8> = sound.iter().map(|(_, d)| d[0]).collect();
        // Seconds 4–6 are the soundless part: silent µ-law frames.
        assert!(firsts[31..46].iter().all(|b| *b == 0xff));
        assert_eq!(*firsts.last().unwrap(), 15, "the last part's sound, to its end");
        // A part with other sound (AAC) is silence too, not mixed in.
        let mut j = Joiner::new(Vec::new(), &init, init.audio.clone()).unwrap();
        j.add(&clip_with_sound(2), 0, u64::MAX).unwrap();
        let (out, _) = j.finish().unwrap();
        assert!(sound_samples(&out).iter().all(|(_, d)| d.iter().all(|b| *b == 0xff)));
    }

    #[test]
    fn a_g711_clip_leaves_out_other_sound() {
        let mut ca = ClipAudio::new(AudioTrack::g711(AudioCodec::Pcma, 8_000, 1));
        ca.push(g711(1, AudioCodec::Pcmu, 1, 1, 0));
        ca.push(g711(2, AudioCodec::Pcma, 2, 1, 0));
        ca.push(aac(3, 1, 0));
        ca.push(g711(4, AudioCodec::Pcma, 1, 1, 0));
        let out = ca.take(1, 0, 0, 90_000);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].data[0], 4);
    }
}
