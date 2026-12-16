//! FLV, as SimpliSafe's media servers send a camera's live view over HTTPS
//! (`…/v1/{uuid}/flv`, ADR 0068). Written from Adobe's FLV and F4V file
//! format specification (version 10.1, §E): a 9-byte header, then tags
//! (`[type u8][size u24][timestamp u24][timestamp's high byte u8][stream
//! u24]`, the data, then the tag's whole size as `u32`), every number
//! big-endian.
//!
//! - Video tags with codec 7 carry AVC (H.264): packet type 0 is the
//!   `AVCDecoderConfigurationRecord` (the SPS and PPS, and how many bytes
//!   a NAL unit's length takes), 1 the NAL units of one picture, each
//!   behind its length.
//! - Audio tags with format 10 carry AAC: packet type 0 is the
//!   AudioSpecificConfig, 1 one raw AAC frame. Formats 7 and 8 are G.711
//!   A-law and µ-law (8 kHz).
//!
//! The [`Demuxer`] turns them into the feed's [`Unit`]s: access units in
//! Annex B with the parameter sets in band before every keyframe, sound as
//! the media engine takes it. The [`Muxer`] writes the same, for the fake
//! media server.

use bytes::Bytes;
use camstead_cloudkeys::{AudioCodec, AudioFormat, Unit, VideoCodec};

const TAG_AUDIO: u8 = 8;
const TAG_VIDEO: u8 = 9;
const CODEC_AVC: u8 = 7;
const SOUND_AAC: u8 = 10;
const SOUND_ALAW: u8 = 7;
const SOUND_ULAW: u8 = 8;
/// A tag larger than this isn't a camera's (a 4K keyframe is under 1 MiB):
/// the stream is refused rather than buffered without end.
pub const MAX_TAG: usize = 8 << 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FlvError {
    #[error("not an FLV stream")]
    NotFlv,
    #[error("an FLV tag of {0} bytes")]
    TooLarge(usize),
    #[error("an FLV tag didn't read: {0}")]
    Bad(&'static str),
}

/// What an `AVCDecoderConfigurationRecord` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvcConfig {
    /// How many bytes come before each NAL unit (1, 2 or 4).
    pub length_size: usize,
    pub sps: Vec<Vec<u8>>,
    pub pps: Vec<Vec<u8>>,
}

impl AvcConfig {
    /// Reads the record (ISO/IEC 14496-15 §5.2.4.1).
    pub fn parse(b: &[u8]) -> Result<Self, FlvError> {
        if b.len() < 7 || b[0] != 1 {
            return Err(FlvError::Bad("the AVC configuration"));
        }
        let length_size = usize::from(b[4] & 3) + 1;
        if length_size == 3 {
            return Err(FlvError::Bad("a three-byte NAL length"));
        }
        let mut at = 5;
        let sets = |count: usize, at: &mut usize| -> Result<Vec<Vec<u8>>, FlvError> {
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                let len = usize::from(u16::from_be_bytes([
                    *b.get(*at).ok_or(FlvError::Bad("a parameter set's length"))?,
                    *b.get(*at + 1).ok_or(FlvError::Bad("a parameter set's length"))?,
                ]));
                let start = *at + 2;
                let end = start
                    .checked_add(len)
                    .filter(|e| *e <= b.len())
                    .ok_or(FlvError::Bad("a parameter set"))?;
                out.push(b[start..end].to_vec());
                *at = end;
            }
            Ok(out)
        };
        let n_sps = usize::from(b[at] & 0x1f);
        at += 1;
        let sps = sets(n_sps, &mut at)?;
        let n_pps = usize::from(*b.get(at).ok_or(FlvError::Bad("the PPS count"))?);
        at += 1;
        let pps = sets(n_pps, &mut at)?;
        if sps.is_empty() || pps.is_empty() {
            return Err(FlvError::Bad("no SPS or PPS"));
        }
        Ok(Self { length_size, sps, pps })
    }

    /// The record for `sps` and `pps`, with four-byte lengths.
    pub fn record(sps: &[u8], pps: &[u8]) -> Vec<u8> {
        let mut r = vec![
            1,
            sps.get(1).copied().unwrap_or(0x42),
            sps.get(2).copied().unwrap_or(0),
            sps.get(3).copied().unwrap_or(0x1f),
            0xff,
            0xe1,
        ];
        r.extend_from_slice(&(sps.len() as u16).to_be_bytes());
        r.extend_from_slice(sps);
        r.push(1);
        r.extend_from_slice(&(pps.len() as u16).to_be_bytes());
        r.extend_from_slice(pps);
        r
    }
}

/// AAC's AudioSpecificConfig as the engine takes it: AAC-LC only (object
/// type 2), at a rate MPEG-4 has an index for, one or two channels.
pub fn aac_format(asc: &[u8]) -> Option<AudioFormat> {
    if asc.len() < 2 {
        return None;
    }
    let object = asc[0] >> 3;
    let index = ((asc[0] & 7) << 1) | (asc[1] >> 7);
    let channels = (asc[1] >> 3) & 0x0f;
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    if object != 2 {
        return None;
    }
    AudioFormat::aac_lc(*RATES.get(usize::from(index))?, channels)
}

/// Reads an FLV stream as it arrives.
#[derive(Debug, Default)]
pub struct Demuxer {
    buf: Vec<u8>,
    header: bool,
    avc: Option<AvcConfig>,
    aac: Option<AudioFormat>,
    /// Tags whose kind or codec the hub doesn't take (counted for the log).
    pub skipped: u64,
}

impl Demuxer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The video's parameter sets, once the configuration came.
    pub fn avc(&self) -> Option<&AvcConfig> {
        self.avc.as_ref()
    }

    /// The sound's format, once known.
    pub fn audio(&self) -> Option<&AudioFormat> {
        self.aac.as_ref()
    }

    /// Takes `data`, gives the units its whole tags hold.
    pub fn push(&mut self, data: &[u8]) -> Result<Vec<Unit>, FlvError> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        if !self.header {
            if self.buf.len() < 9 {
                return Ok(out);
            }
            if &self.buf[..3] != b"FLV" {
                return Err(FlvError::NotFlv);
            }
            let offset = u32::from_be_bytes([self.buf[5], self.buf[6], self.buf[7], self.buf[8]]) as usize;
            // The header, then PreviousTagSize0.
            let skip = offset.checked_add(4).filter(|s| *s >= 13 && *s <= 64).ok_or(FlvError::NotFlv)?;
            if self.buf.len() < skip {
                return Ok(out);
            }
            self.buf.drain(..skip);
            self.header = true;
        }
        let mut at = 0;
        while self.buf.len() >= at + 11 {
            let b = &self.buf[at..];
            let kind = b[0] & 0x1f;
            let size = (usize::from(b[1]) << 16) | (usize::from(b[2]) << 8) | usize::from(b[3]);
            if size > MAX_TAG {
                return Err(FlvError::TooLarge(size));
            }
            let whole = 11 + size + 4;
            if b.len() < whole {
                break;
            }
            let ts = (u32::from(b[7]) << 24) | (u32::from(b[4]) << 16) | (u32::from(b[5]) << 8) | u32::from(b[6]);
            let body = b[11..11 + size].to_vec();
            at += whole;
            match kind {
                TAG_VIDEO => self.video(&body, u64::from(ts), &mut out)?,
                TAG_AUDIO => self.sound(&body, u64::from(ts), &mut out),
                _ => self.skipped += 1,
            }
        }
        self.buf.drain(..at);
        Ok(out)
    }

    fn video(&mut self, body: &[u8], ts: u64, out: &mut Vec<Unit>) -> Result<(), FlvError> {
        if body.len() < 5 || body[0] & 0x80 != 0 || body[0] & 0x0f != CODEC_AVC {
            // Enhanced FLV (HEVC and others) and older codecs aren't taken.
            self.skipped += 1;
            return Ok(());
        }
        let frame_type = body[0] >> 4;
        match body[1] {
            0 => self.avc = Some(AvcConfig::parse(&body[5..])?),
            1 => {
                let Some(cfg) = &self.avc else {
                    self.skipped += 1;
                    return Ok(());
                };
                let mut au = Vec::with_capacity(body.len() + 64);
                let mut idr = false;
                let mut has_sps = false;
                let mut nals: Vec<&[u8]> = Vec::new();
                let mut at = 5;
                while at + cfg.length_size <= body.len() {
                    let mut len = 0usize;
                    for i in 0..cfg.length_size {
                        len = (len << 8) | usize::from(body[at + i]);
                    }
                    let start = at + cfg.length_size;
                    let end = start
                        .checked_add(len)
                        .filter(|e| *e <= body.len())
                        .ok_or(FlvError::Bad("a NAL unit"))?;
                    if len > 0 {
                        let nal = &body[start..end];
                        match nal[0] & 0x1f {
                            5 => idr = true,
                            7 => has_sps = true,
                            _ => {}
                        }
                        nals.push(nal);
                    }
                    at = end;
                }
                if nals.is_empty() {
                    return Ok(());
                }
                let keyframe = idr || (frame_type == 1 && has_sps);
                if keyframe && !has_sps {
                    for p in cfg.sps.iter().chain(cfg.pps.iter()) {
                        au.extend_from_slice(&[0, 0, 0, 1]);
                        au.extend_from_slice(p);
                    }
                }
                for n in nals {
                    au.extend_from_slice(&[0, 0, 0, 1]);
                    au.extend_from_slice(n);
                }
                out.push(Unit::Video {
                    codec: VideoCodec::H264,
                    data: Bytes::from(au),
                    keyframe,
                    ts_ms: ts,
                });
            }
            _ => {}
        }
        Ok(())
    }

    fn sound(&mut self, body: &[u8], ts: u64, out: &mut Vec<Unit>) {
        let Some(&first) = body.first() else { return };
        match first >> 4 {
            SOUND_AAC if body.len() >= 2 => match body[1] {
                0 => {
                    self.aac = aac_format(&body[2..]);
                    if self.aac.is_none() {
                        self.skipped += 1;
                    }
                }
                1 => {
                    if let Some(format) = &self.aac
                        && body.len() > 2
                    {
                        out.push(Unit::Audio {
                            format: format.clone(),
                            data: Bytes::copy_from_slice(&body[2..]),
                            ts_ms: ts,
                        });
                    }
                }
                _ => {}
            },
            f @ (SOUND_ALAW | SOUND_ULAW) if body.len() > 1 => {
                let codec = if f == SOUND_ALAW { AudioCodec::Pcma } else { AudioCodec::Pcmu };
                // FLV's G.711 is 8 kHz mono, whatever the rate bits say.
                out.push(Unit::Audio {
                    format: AudioFormat::g711(codec, 8000, 1),
                    data: Bytes::copy_from_slice(&body[1..]),
                    ts_ms: ts,
                });
            }
            _ => self.skipped += 1,
        }
    }
}

/// Writes an FLV stream (the fake media server's).
#[derive(Debug, Default)]
pub struct Muxer {
    config_sent: bool,
    aac_sent: bool,
}

fn tag(kind: u8, ts_ms: u64, body: &[u8]) -> Vec<u8> {
    let ts = (ts_ms & 0xffff_ffff) as u32;
    let size = body.len() as u32;
    let mut t = Vec::with_capacity(body.len() + 15);
    t.push(kind);
    t.extend_from_slice(&size.to_be_bytes()[1..]);
    t.extend_from_slice(&ts.to_be_bytes()[1..]);
    t.push((ts >> 24) as u8);
    t.extend_from_slice(&[0, 0, 0]);
    t.extend_from_slice(body);
    t.extend_from_slice(&(size + 11).to_be_bytes());
    t
}

impl Muxer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The file header and PreviousTagSize0.
    pub fn header(audio: bool, video: bool) -> Vec<u8> {
        let flags = (u8::from(audio) << 2) | u8::from(video);
        vec![b'F', b'L', b'V', 1, flags, 0, 0, 0, 9, 0, 0, 0, 0]
    }

    /// One access unit (Annex B): the configuration first (from the
    /// keyframe's SPS and PPS), then its NAL units with four-byte lengths;
    /// parameter sets stay out of the picture's tag, as cameras send them.
    pub fn video(&mut self, ts_ms: u64, au: &[u8], keyframe: bool) -> Vec<u8> {
        let nals = camstead_cloudkeys::feed::nals(au);
        let mut out = Vec::new();
        if keyframe && !self.config_sent {
            let sps = nals.iter().find(|n| n[0] & 0x1f == 7);
            let pps = nals.iter().find(|n| n[0] & 0x1f == 8);
            if let (Some(sps), Some(pps)) = (sps, pps) {
                let mut body = vec![0x17, 0, 0, 0, 0];
                body.extend(AvcConfig::record(sps, pps));
                out.extend(tag(TAG_VIDEO, ts_ms, &body));
                self.config_sent = true;
            }
        }
        if !self.config_sent {
            return out;
        }
        let mut body = vec![if keyframe { 0x17 } else { 0x27 }, 1, 0, 0, 0];
        for n in nals.iter().filter(|n| !matches!(n[0] & 0x1f, 7..=9)) {
            body.extend_from_slice(&(n.len() as u32).to_be_bytes());
            body.extend_from_slice(n);
        }
        out.extend(tag(TAG_VIDEO, ts_ms, &body));
        out
    }

    /// One raw AAC frame (no ADTS header), its AudioSpecificConfig first.
    pub fn aac(&mut self, ts_ms: u64, asc: &[u8], frame: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        // AAC, 44 kHz flag, 16-bit, stereo flag: what FLV writers always set for AAC.
        let first = (SOUND_AAC << 4) | 0x0f;
        if !self.aac_sent {
            let mut body = vec![first, 0];
            body.extend_from_slice(asc);
            out.extend(tag(TAG_AUDIO, ts_ms, &body));
            self.aac_sent = true;
        }
        let mut body = vec![first, 1];
        body.extend_from_slice(frame);
        out.extend(tag(TAG_AUDIO, ts_ms, &body));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_cloudkeys::feed::{is_keyframe, parameter_sets};

    #[test]
    fn the_test_pattern_and_a_tone_round_trip_in_pieces() {
        let aus = camstead_cloudkeys::testing::pattern(VideoCodec::H264);
        let asc = AudioFormat::aac_lc(16000, 1).unwrap().asc;
        let mut mux = Muxer::new();
        let mut stream = Muxer::header(true, true);
        for (i, au) in aus.iter().enumerate() {
            let ts = i as u64 * 100;
            stream.extend(mux.video(ts, au, is_keyframe(VideoCodec::H264, au)));
            stream.extend(mux.aac(ts + 10, &asc, &[0x21, 0x10, 0x05]));
        }
        // Fed in odd pieces, as a network gives it.
        let mut d = Demuxer::new();
        let mut units = Vec::new();
        for piece in stream.chunks(777) {
            units.extend(d.push(piece).unwrap());
        }
        let video: Vec<&Unit> = units.iter().filter(|u| matches!(u, Unit::Video { .. })).collect();
        assert_eq!(video.len(), aus.len());
        let Unit::Video { data, keyframe, ts_ms, .. } = video[0] else {
            panic!()
        };
        assert!(*keyframe && *ts_ms == 0);
        assert_eq!(parameter_sets(VideoCodec::H264, data).len(), 2, "SPS and PPS before the keyframe");
        assert_eq!(parameter_sets(VideoCodec::H264, data), parameter_sets(VideoCodec::H264, &aus[0]));
        let keys: Vec<bool> = video.iter().map(|u| matches!(u, Unit::Video { keyframe: true, .. })).collect();
        assert_eq!(keys.iter().filter(|k| **k).count(), 2, "one a second");
        let Unit::Video { ts_ms, .. } = video[10] else { panic!() };
        assert_eq!(*ts_ms, 1000);
        let sound: Vec<&Unit> = units.iter().filter(|u| matches!(u, Unit::Audio { .. })).collect();
        assert_eq!(sound.len(), aus.len());
        let Unit::Audio { format, data, ts_ms } = sound[1] else { panic!() };
        assert_eq!(
            (format.codec, format.sample_rate, format.channels, *ts_ms),
            (AudioCodec::Aac, 16000, 1, 110)
        );
        assert_eq!(&data[..], &[0x21, 0x10, 0x05]);
        assert_eq!(d.avc().unwrap().length_size, 4);
    }

    #[test]
    fn what_isnt_flv_or_is_too_large() {
        assert_eq!(Demuxer::new().push(b"HTTP/1.1 200 OK\r\n").unwrap_err(), FlvError::NotFlv);
        let mut d = Demuxer::new();
        let mut s = Muxer::header(false, true);
        s.extend_from_slice(&[TAG_VIDEO, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(d.push(&s).unwrap_err(), FlvError::TooLarge(0xff_ffff));
        // A partial header waits for more.
        assert!(Demuxer::new().push(b"FLV").unwrap().is_empty());
    }

    #[test]
    fn g711_and_other_codecs() {
        let mut d = Demuxer::new();
        let mut s = Muxer::header(true, false);
        s.extend(tag(TAG_AUDIO, 40, &[(SOUND_ULAW << 4) | 0x02, 0xff, 0x7f, 0x00]));
        // MP3 and an HEVC (enhanced) video tag: left out.
        s.extend(tag(TAG_AUDIO, 60, &[0x2f, 1, 2, 3]));
        s.extend(tag(TAG_VIDEO, 60, &[0x90, b'h', b'v', b'c', b'1', 0]));
        let units = d.push(&s).unwrap();
        assert_eq!(units.len(), 1);
        let Unit::Audio { format, data, ts_ms } = &units[0] else { panic!() };
        assert_eq!(
            (format.codec, format.sample_rate, data.len(), *ts_ms),
            (AudioCodec::Pcmu, 8000, 3, 40)
        );
        assert_eq!(d.skipped, 2);
    }

    #[test]
    fn only_aac_lc_is_taken() {
        assert_eq!(aac_format(&[0x14, 0x08]).unwrap().sample_rate, 16000);
        assert_eq!(aac_format(&[0x12, 0x10]).unwrap().sample_rate, 44100);
        // HE-AAC (object type 5).
        assert!(aac_format(&[0x2b, 0x92]).is_none());
        assert!(aac_format(&[0x14]).is_none());
    }
}
