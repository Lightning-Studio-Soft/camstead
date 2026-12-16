//! Fragmented MP4 (ISO/IEC 14496-12, CMAF) into a feed's units: HLS's
//! fMP4 segments (Verkada's, ADR 0073). The init segment names the tracks
//! (`moov`: each `trak`'s id, timescale and sample entry, `avc1`/`avc3`
//! with its `avcC`, `hvc1`/`hev1` with its `hvcC`, `mp4a` with its `esds`;
//! `mvex`'s `trex` defaults); each media segment is `moof` + `mdat`
//! fragments, read with `tfhd`, `tfdt` and `trun` as written by any muxer
//! (defaults, data offsets, the base at the `moof` or the first byte).
//!
//! Pictures come out in Annex B with their parameter sets before each
//! keyframe (fMP4 keeps them in the sample entry only), AAC-LC one raw
//! access unit each, every stamp in milliseconds from the first picture's
//! decode time (composition offsets aren't read: units go in decode order,
//! as the media engine takes them).

use std::collections::VecDeque;

use bytes::Bytes;

use crate::feed::{AudioFormat, FeedError, Unit, VideoCodec, is_keyframe};

fn rd16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn rd32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn rd64(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(d.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

/// Child boxes of `d[start..end]`: (type, box start, payload start, box end).
fn boxes(d: &[u8], start: usize, end: usize) -> Vec<([u8; 4], usize, usize, usize)> {
    let mut out = Vec::new();
    let mut at = start;
    while at.checked_add(8).is_some_and(|h| h <= end) {
        let Some(size32) = rd32(d, at) else { break };
        let (size, header) = match size32 {
            // 64-bit size.
            1 => match rd64(d, at + 8).and_then(|s| usize::try_from(s).ok()) {
                Some(s) => (s, 16),
                None => break,
            },
            // To the end.
            0 => (end - at, 8),
            s => (s as usize, 8),
        };
        if size < header || at.checked_add(size).is_none_or(|e| e > end) {
            break;
        }
        let kind: [u8; 4] = d[at + 4..at + 8].try_into().expect("4 bytes");
        out.push((kind, at, at + header, at + size));
        at += size;
    }
    out
}

fn child(d: &[u8], start: usize, end: usize, kind: &[u8; 4]) -> Option<(usize, usize)> {
    boxes(d, start, end).into_iter().find(|b| &b.0 == kind).map(|b| (b.2, b.3))
}

/// What a track carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackKind {
    Video {
        codec: VideoCodec,
        /// NAL unit length field's size (1, 2 or 4).
        length_size: usize,
        /// VPS, SPS, PPS (H.265) or SPS, PPS (H.264), without start codes.
        parameter_sets: Vec<Vec<u8>>,
    },
    Audio(AudioFormat),
}

/// One track of the init segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: u32,
    pub timescale: u32,
    pub kind: TrackKind,
    /// `trex`'s defaults: sample duration, size, flags.
    pub defaults: (u32, u32, u32),
}

/// What an init segment says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Init {
    pub tracks: Vec<Track>,
}

impl Init {
    pub fn video(&self) -> Option<&Track> {
        self.tracks.iter().find(|t| matches!(t.kind, TrackKind::Video { .. }))
    }

    pub fn audio(&self) -> Option<&Track> {
        self.tracks.iter().find(|t| matches!(t.kind, TrackKind::Audio(_)))
    }
}

/// `avcC`: its NAL length size and SPS, PPS.
fn avcc(d: &[u8]) -> Option<(usize, Vec<Vec<u8>>)> {
    let length_size = usize::from(*d.get(4)? & 3) + 1;
    let mut at = 5;
    let mut sets = Vec::new();
    for _ in 0..2 {
        let n = usize::from(*d.get(at)? & if sets.is_empty() { 0x1f } else { 0xff });
        at += 1;
        for _ in 0..n {
            let len = usize::from(rd16(d, at)?);
            sets.push(d.get(at + 2..at + 2 + len)?.to_vec());
            at += 2 + len;
        }
    }
    Some((length_size, sets))
}

/// `hvcC`: its NAL length size and VPS, SPS, PPS (in that order).
fn hvcc(d: &[u8]) -> Option<(usize, Vec<Vec<u8>>)> {
    let length_size = usize::from(*d.get(21)? & 3) + 1;
    let arrays = usize::from(*d.get(22)?);
    let mut at = 23;
    let mut by_type: Vec<(u8, Vec<u8>)> = Vec::new();
    for _ in 0..arrays {
        let kind = *d.get(at)? & 0x3f;
        let n = usize::from(rd16(d, at + 1)?);
        at += 3;
        for _ in 0..n {
            let len = usize::from(rd16(d, at)?);
            by_type.push((kind, d.get(at + 2..at + 2 + len)?.to_vec()));
            at += 2 + len;
        }
    }
    let sets = [32u8, 33, 34]
        .iter()
        .filter_map(|t| by_type.iter().find(|(k, _)| k == t).map(|(_, v)| v.clone()))
        .collect();
    Some((length_size, sets))
}

/// An MPEG-4 descriptor at `at`: (tag, body start, body end).
fn descriptor(d: &[u8], at: usize, end: usize) -> Option<(u8, usize, usize)> {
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

/// The AudioSpecificConfig in an `esds` (after its version and flags).
fn esds_asc(d: &[u8], start: usize, end: usize) -> Option<Vec<u8>> {
    let (tag, body, body_end) = descriptor(d, start, end)?;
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
    let (tag, dcd, dcd_end) = descriptor(d, at, body_end)?;
    if tag != 0x04 {
        return None;
    }
    let (tag, dsi, dsi_end) = descriptor(d, dcd + 13, dcd_end)?;
    (tag == 0x05).then(|| d[dsi..dsi_end].to_vec())
}

/// AAC-LC from an AudioSpecificConfig.
fn aac_format(asc: &[u8]) -> Option<AudioFormat> {
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    if asc.len() < 2 || asc[0] >> 3 != 2 {
        return None;
    }
    let index = usize::from(((asc[0] & 7) << 1) | (asc[1] >> 7));
    let channels = (asc[1] >> 3) & 0x0f;
    AudioFormat::aac_lc(*RATES.get(index)?, channels)
}

/// Reads an init segment (`ftyp` + `moov`).
pub fn parse_init(d: &[u8]) -> Result<Init, FeedError> {
    let bad = || FeedError::Camera("the maker's fMP4 init segment didn't read".into());
    let (mp, me) = child(d, 0, d.len(), b"moov").ok_or_else(bad)?;
    let mut defaults = std::collections::HashMap::new();
    if let Some((xp, xe)) = child(d, mp, me, b"mvex") {
        for (kind, _, tp, _) in boxes(d, xp, xe) {
            if &kind == b"trex"
                && let (Some(id), Some(dur), Some(size), Some(flags)) =
                    (rd32(d, tp + 4), rd32(d, tp + 12), rd32(d, tp + 16), rd32(d, tp + 20))
            {
                defaults.insert(id, (dur, size, flags));
            }
        }
    }
    let mut init = Init::default();
    for (kind, _, tp, te) in boxes(d, mp, me) {
        if &kind != b"trak" {
            continue;
        }
        let Some((hp, _)) = child(d, tp, te, b"tkhd") else { continue };
        let id = if d.get(hp) == Some(&1) {
            rd32(d, hp + 20)
        } else {
            rd32(d, hp + 12)
        };
        let Some(id) = id else { continue };
        let Some((mdp, mde)) = child(d, tp, te, b"mdia") else { continue };
        let Some((mhp, _)) = child(d, mdp, mde, b"mdhd") else { continue };
        let timescale = if d.get(mhp) == Some(&1) {
            rd32(d, mhp + 20)
        } else {
            rd32(d, mhp + 12)
        };
        let Some(timescale) = timescale.filter(|t| *t > 0) else { continue };
        let Some((sp, se)) = child(d, mdp, mde, b"minf")
            .and_then(|(ip, ie)| child(d, ip, ie, b"stbl"))
            .and_then(|(bp, be)| child(d, bp, be, b"stsd"))
        else {
            continue;
        };
        let Some(&(entry, _, ep, ee)) = boxes(d, sp + 8, se).first() else {
            continue;
        };
        let track_kind = match &entry {
            b"avc1" | b"avc3" => child(d, ep + 78, ee, b"avcC")
                .and_then(|(cp, ce)| avcc(&d[cp..ce]))
                .map(|(length_size, sets)| TrackKind::Video {
                    codec: VideoCodec::H264,
                    length_size,
                    parameter_sets: sets,
                }),
            b"hvc1" | b"hev1" => child(d, ep + 78, ee, b"hvcC")
                .and_then(|(cp, ce)| hvcc(&d[cp..ce]))
                .map(|(length_size, sets)| TrackKind::Video {
                    codec: VideoCodec::H265,
                    length_size,
                    parameter_sets: sets,
                }),
            b"mp4a" => child(d, ep + 28, ee, b"esds")
                .and_then(|(xp, xe)| esds_asc(d, xp + 4, xe))
                .and_then(|asc| aac_format(&asc))
                .map(TrackKind::Audio),
            _ => None,
        };
        if let Some(kind) = track_kind {
            init.tracks.push(Track {
                id,
                timescale,
                kind,
                defaults: defaults.get(&id).copied().unwrap_or((0, 0, 0)),
            });
        }
    }
    if init.video().is_none() {
        return Err(FeedError::Unsupported("the maker's fMP4 has no H.264 or H.265 picture".into()));
    }
    Ok(init)
}

/// One sample: its track, decode time (the track's units), bytes, and
/// whether it's a sync sample.
struct Sample<'a> {
    track: u32,
    time: u64,
    data: &'a [u8],
    sync: bool,
}

/// The samples of every `moof` + `mdat` in `d`.
fn samples<'a>(d: &'a [u8], init: &Init) -> Vec<Sample<'a>> {
    let mut out = Vec::new();
    for (kind, start, payload, end) in boxes(d, 0, d.len()) {
        if &kind != b"moof" {
            continue;
        }
        let mut next_data: Option<usize> = None;
        for (tk, _, tp, te) in boxes(d, payload, end) {
            if &tk != b"traf" {
                continue;
            }
            let (mut track, mut base, mut time) = (0u32, None::<usize>, 0u64);
            let (mut def_dur, mut def_size, mut def_flags) = (0u32, 0u32, 0u32);
            for (bk, _, bp, _) in boxes(d, tp, te) {
                match &bk {
                    b"tfhd" => {
                        let Some(flags) = rd32(d, bp).map(|f| f & 0x00ff_ffff) else {
                            continue;
                        };
                        track = rd32(d, bp + 4).unwrap_or(0);
                        if let Some(t) = init.tracks.iter().find(|t| t.id == track) {
                            (def_dur, def_size, def_flags) = t.defaults;
                        }
                        let mut at = bp + 8;
                        if flags & 0x01 != 0 {
                            base = rd64(d, at).and_then(|b| usize::try_from(b).ok());
                            at += 8;
                        } else if flags & 0x02_0000 != 0 {
                            base = Some(start);
                        }
                        if flags & 0x02 != 0 {
                            at += 4;
                        }
                        if flags & 0x08 != 0 {
                            def_dur = rd32(d, at).unwrap_or(def_dur);
                            at += 4;
                        }
                        if flags & 0x10 != 0 {
                            def_size = rd32(d, at).unwrap_or(def_size);
                            at += 4;
                        }
                        if flags & 0x20 != 0 {
                            def_flags = rd32(d, at).unwrap_or(def_flags);
                        }
                    }
                    b"tfdt" => {
                        time = if d.get(bp) == Some(&1) {
                            rd64(d, bp + 4).unwrap_or(0)
                        } else {
                            u64::from(rd32(d, bp + 4).unwrap_or(0))
                        };
                    }
                    b"trun" => {
                        let Some(flags) = rd32(d, bp).map(|f| f & 0x00ff_ffff) else {
                            continue;
                        };
                        let Some(count) = rd32(d, bp + 4) else { continue };
                        let mut at = bp + 8;
                        // ISO/IEC 14496-12: without a base, the moof's start.
                        let mut data = base.or(next_data).unwrap_or(start);
                        if flags & 0x01 != 0 {
                            let Some(off) = rd32(d, at) else { continue };
                            let Some(off) = base.unwrap_or(start).checked_add_signed(off as i32 as isize) else {
                                continue;
                            };
                            data = off;
                            at += 4;
                        }
                        let first = if flags & 0x04 != 0 {
                            let f = rd32(d, at);
                            at += 4;
                            f
                        } else {
                            None
                        };
                        for i in 0..count {
                            let mut field = |bit: u32, default: u32| -> Option<u32> {
                                if flags & bit != 0 {
                                    let v = rd32(d, at)?;
                                    at += 4;
                                    Some(v)
                                } else {
                                    Some(default)
                                }
                            };
                            let (Some(dur), Some(size), Some(mut sflags), Some(_cto)) = (
                                field(0x100, def_dur),
                                field(0x200, def_size),
                                field(0x400, def_flags),
                                field(0x800, 0),
                            ) else {
                                break;
                            };
                            if i == 0
                                && let Some(f) = first
                            {
                                sflags = f;
                            }
                            let Some(bytes) = data.checked_add(size as usize).and_then(|e| d.get(data..e)) else {
                                break;
                            };
                            out.push(Sample {
                                track,
                                time,
                                data: bytes,
                                // sample_is_non_sync_sample, bit 16.
                                sync: sflags & 0x0001_0000 == 0,
                            });
                            data += size as usize;
                            time += u64::from(dur);
                        }
                        next_data = Some(data);
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// An fMP4 stream's segments in, units out.
#[derive(Debug)]
pub struct Fmp4Units {
    init: Init,
    /// The first picture's decode time, in milliseconds: the stream's zero.
    base_ms: Option<u64>,
    queue: VecDeque<Unit>,
}

impl Fmp4Units {
    pub fn new(init: Init) -> Self {
        Self {
            init,
            base_ms: None,
            queue: VecDeque::new(),
        }
    }

    pub fn init(&self) -> &Init {
        &self.init
    }

    /// One media segment (or fragment): its units queue up.
    pub fn push(&mut self, d: &[u8]) {
        let mut all = samples(d, &self.init);
        let ms_of = |s: &Sample, init: &Init| {
            let ts = init
                .tracks
                .iter()
                .find(|t| t.id == s.track)
                .map_or(90_000, |t| u64::from(t.timescale));
            s.time.saturating_mul(1000) / ts.max(1)
        };
        // Decode order across tracks; the first picture is the zero.
        all.sort_by_key(|s| ms_of(s, &self.init));
        if self.base_ms.is_none() {
            let video = self.init.video().map(|t| t.id);
            self.base_ms = all.iter().find(|s| Some(s.track) == video).map(|s| ms_of(s, &self.init));
        }
        for s in all {
            let ms = ms_of(&s, &self.init);
            let Some(track) = self.init.tracks.iter().find(|t| t.id == s.track) else {
                continue;
            };
            match &track.kind {
                TrackKind::Video {
                    codec,
                    length_size,
                    parameter_sets,
                } => {
                    let base = *self.base_ms.get_or_insert(ms);
                    let Some(at) = ms.checked_sub(base) else { continue };
                    let mut annexb = Vec::with_capacity(s.data.len() + 64);
                    let mut nals = Vec::new();
                    let mut i = 0;
                    while i + length_size <= s.data.len() {
                        let len = s.data[i..i + length_size].iter().fold(0usize, |a, b| (a << 8) | usize::from(*b));
                        i += length_size;
                        let Some(nal) = i.checked_add(len).and_then(|e| s.data.get(i..e)) else {
                            break;
                        };
                        nals.push(nal);
                        i += len;
                    }
                    let keyframe = s.sync || {
                        let mut probe = Vec::new();
                        for n in &nals {
                            probe.extend_from_slice(&[0, 0, 0, 1]);
                            probe.extend_from_slice(n);
                        }
                        is_keyframe(*codec, &probe)
                    };
                    let has_sets = nals.iter().any(|n| {
                        !n.is_empty()
                            && matches!(
                                (codec, crate::feed::nal_type(*codec, n)),
                                (VideoCodec::H264, 7) | (VideoCodec::H265, 32 | 33)
                            )
                    });
                    if keyframe && !has_sets {
                        for p in parameter_sets {
                            annexb.extend_from_slice(&[0, 0, 0, 1]);
                            annexb.extend_from_slice(p);
                        }
                    }
                    for n in nals {
                        annexb.extend_from_slice(&[0, 0, 0, 1]);
                        annexb.extend_from_slice(n);
                    }
                    self.queue.push_back(Unit::Video {
                        codec: *codec,
                        data: Bytes::from(annexb),
                        keyframe,
                        ts_ms: at,
                    });
                }
                TrackKind::Audio(format) => {
                    // Sound before the first picture has nothing to go with.
                    let Some(base) = self.base_ms else { continue };
                    let Some(at) = ms.checked_sub(base) else { continue };
                    self.queue.push_back(Unit::Audio {
                        format: format.clone(),
                        data: Bytes::copy_from_slice(s.data),
                        ts_ms: at,
                    });
                }
            }
        }
    }

    pub fn pop(&mut self) -> Option<Unit> {
        self.queue.pop_front()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_media::mp4::{AudioSample, AudioTrack, Fmp4Writer, Sample as WSample, VideoConfig};

    fn pattern_segments(codec: VideoCodec, audio: bool) -> (Vec<u8>, Vec<Vec<u8>>) {
        let aus = crate::testing::pattern(codec);
        let media_codec = match codec {
            VideoCodec::H264 => camstead_media::VideoCodec::H264,
            VideoCodec::H265 => camstead_media::VideoCodec::H265,
        };
        let cfg = VideoConfig::from_keyframe(media_codec, &aus[0]).unwrap();
        let track = audio.then(|| AudioTrack {
            codec: camstead_media::audio::AudioCodec::Aac,
            asc: vec![0x14, 0x08],
            sample_rate: 16_000,
            channels: 1,
        });
        let mut w = Fmp4Writer::with_audio(track);
        let init = w.init_segment(&cfg, 320, 180);
        let mut segs = Vec::new();
        for chunk in aus.chunks(10) {
            let samples: Vec<WSample> = chunk
                .iter()
                .map(|a| WSample {
                    annexb: a.to_vec(),
                    keyframe: is_keyframe(codec, a),
                    duration: 9000,
                })
                .collect();
            let sound: Vec<AudioSample> = if audio {
                (0..15)
                    .map(|_| AudioSample {
                        data: std::sync::Arc::from(&[0x21u8, 0x10, 0x04][..]),
                        duration: 1024,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            segs.push(w.fragment_av(&samples, &sound));
        }
        (init, segs)
    }

    #[test]
    fn our_own_fmp4_comes_back_as_the_pattern_with_its_parameter_sets() {
        for codec in [VideoCodec::H264, VideoCodec::H265] {
            let (init, segs) = pattern_segments(codec, true);
            let parsed = parse_init(&init).unwrap();
            assert_eq!(parsed.tracks.len(), 2, "{codec:?}");
            let TrackKind::Video { parameter_sets, .. } = &parsed.video().unwrap().kind else {
                panic!()
            };
            assert_eq!(parameter_sets.len(), if codec == VideoCodec::H264 { 2 } else { 3 });
            assert!(matches!(parsed.audio().unwrap().kind, TrackKind::Audio(ref f) if f.sample_rate == 16_000));
            let mut u = Fmp4Units::new(parsed);
            for s in &segs {
                u.push(s);
            }
            let mut pictures = Vec::new();
            let mut sounds = 0;
            while let Some(unit) = u.pop() {
                match unit {
                    Unit::Video { data, keyframe, ts_ms, .. } => {
                        if keyframe {
                            assert_eq!(
                                crate::feed::parameter_sets(codec, &data).len(),
                                if codec == VideoCodec::H264 { 2 } else { 3 },
                                "a keyframe carries its parameter sets"
                            );
                        }
                        pictures.push((ts_ms, keyframe));
                    }
                    Unit::Audio { format, data, .. } => {
                        assert_eq!((format.sample_rate, data.len()), (16_000, 3));
                        sounds += 1;
                    }
                }
            }
            assert_eq!(pictures.len(), 20, "{codec:?}");
            assert_eq!(pictures[0], (0, true));
            assert_eq!(pictures[10], (1000, true));
            assert_eq!(pictures[19].0, 1900);
            assert_eq!(sounds, 30);
        }
    }

    #[test]
    fn what_isnt_fmp4_is_said() {
        assert!(parse_init(b"not an mp4").is_err());
        let (init, _) = pattern_segments(VideoCodec::H264, false);
        let mut u = Fmp4Units::new(parse_init(&init).unwrap());
        u.push(b"garbage");
        assert!(u.is_empty());
    }
}
