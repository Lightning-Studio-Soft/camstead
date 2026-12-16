//! A live stream's frames: `CMD_VIDEO_FRAME` (1300) and `CMD_AUDIO_FRAME`
//! (1301) bodies to access units and sound, ported from eufy-sdk's
//! `transport/p2p/video.ts`, `live-stream.ts` and `p2p-session.ts`
//! (`decodeVideoFrame`), Apache-2.0; see `NOTICE`.
//!
//! A video body starts with a 22-byte header: `[0:4]` the length this
//! frame carries (LE), `[4]` flags (bit 0: keyframe), `[6:8]` a sequence,
//! `[10:12]`/`[12:14]` width and height, `[14:18]` a timestamp. Then:
//! - **plaintext** (sign code 0, HomeBase cameras): Annex B;
//! - **RSA** (sign code > 0, 128 bytes or more): the AES media key wrapped
//!   with our RSA-1024 key in `[22:150]`, the video from 151 with its
//!   first 128 bytes AES-ECB;
//! - **E2E** (a camera's ECC key): keyframes carry the media key in a
//!   129-byte ECIES envelope at 22, then a GCM tag, nonce and the body.
//!
//! A unit bigger than 64000 bytes comes in several frames that repeat its
//! header; it's only handed on whole.

use bytes::Bytes;
use camstead_cloudkeys::feed::{VideoCodec, is_keyframe, nal_type, nals};
use camstead_cloudkeys::{AudioCodec, AudioFormat};
use p256::SecretKey;

use crate::crypto::{self, MediaKey};

const HEADER: usize = 22;
/// What a station fills a frame to before splitting a unit across several.
pub const STATION_CHUNK: u32 = 64_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoHeader {
    pub length: u32,
    pub keyframe: bool,
    pub sequence: u16,
    pub width: i16,
    pub height: i16,
    pub timestamp: u32,
}

impl VideoHeader {
    pub fn parse(p: &[u8]) -> Option<Self> {
        if p.len() < HEADER {
            return None;
        }
        Some(Self {
            length: u32::from_le_bytes([p[0], p[1], p[2], p[3]]),
            keyframe: p[4] & 1 == 1,
            sequence: u16::from_le_bytes([p[6], p[7]]),
            width: i16::from_le_bytes([p[10], p[11]]),
            height: i16::from_le_bytes([p[12], p[13]]),
            timestamp: u32::from_le_bytes([p[14], p[15], p[16], p[17]]),
        })
    }

    /// The fakes: a header for `length` bytes.
    pub fn write(&self) -> [u8; HEADER] {
        let mut h = [0u8; HEADER];
        h[0..4].copy_from_slice(&self.length.to_le_bytes());
        h[4] = u8::from(self.keyframe);
        h[6..8].copy_from_slice(&self.sequence.to_le_bytes());
        h[10..12].copy_from_slice(&self.width.to_le_bytes());
        h[12..14].copy_from_slice(&self.height.to_le_bytes());
        h[14..18].copy_from_slice(&self.timestamp.to_le_bytes());
        h
    }
}

/// The keys a stream's video may need.
pub struct VideoKeys<'a> {
    pub rsa: &'a MediaKey,
    /// The station's ECC key, for cameras whose video is end-to-end.
    pub ecc: Option<&'a SecretKey>,
}

/// Decodes one stream's video frames.
#[derive(Default)]
pub struct VideoDecoder {
    /// The E2E media key from the last keyframe.
    e2e_key: Option<[u8; 32]>,
}

fn starts_annexb(b: &[u8]) -> bool {
    b.len() >= 4 && b[0] == 0 && b[1] == 0 && (b[2] == 1 || (b[2] == 0 && b[3] == 1))
}

impl VideoDecoder {
    /// A frame's Annex B payload, or `None` when it can't be read.
    pub fn decode(&mut self, p: &[u8], sign_code: u8, keys: &VideoKeys<'_>) -> Option<Vec<u8>> {
        let h = VideoHeader::parse(p)?;
        let len = h.length as usize;
        if sign_code > 0 && len >= 128 && p.len() >= 150 {
            if let Some(aes) = keys.rsa.unwrap(&p[22..150]) {
                let start = 151.min(p.len());
                let end = (start + len).min(p.len());
                let head_end = (start + 128).min(end);
                let mut head = p[start..head_end].to_vec();
                let key = if aes.len() >= 32 { &aes[..32] } else { aes.get(..16)? };
                if head.len() == 128 {
                    crypto::ecb_decrypt(key, &mut head).ok()?;
                }
                head.extend_from_slice(&p[head_end..end]);
                return Some(head);
            }
        } else if sign_code == 0 || len < 128 {
            let end = (HEADER + len).min(p.len());
            return Some(p[HEADER..end].to_vec());
        }
        if starts_annexb(&p[HEADER..]) {
            return Some(p[HEADER..].to_vec());
        }
        self.decode_e2e(&h, p, keys.ecc?)
    }

    fn decode_e2e(&mut self, h: &VideoHeader, p: &[u8], ecc: &SecretKey) -> Option<Vec<u8>> {
        if h.keyframe {
            let env = p.get(HEADER..HEADER + 129)?;
            let key = crypto::ecies_unwrap(env, ecc, true, true)?;
            self.e2e_key = Some(key.get(..32)?.try_into().ok()?);
        }
        let key = self.e2e_key?;
        let tag = p.get(0x97..0xa7)?;
        let nonce: [u8; 12] = p.get(0xa7..0xb3)?.try_into().ok()?;
        crypto::gcm_open(&key, &nonce, p.get(0xb3..)?, tag)
    }
}

/// One whole access unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessUnit {
    pub keyframe: bool,
    pub width: i16,
    pub height: i16,
    pub data: Vec<u8>,
}

/// Rejoins a unit split across frames (each full one 64000 bytes, the
/// last shorter; all repeat the unit's header; only the first starts with
/// a start code). An incomplete unit is dropped, never handed on short.
#[derive(Default)]
pub struct Assembler {
    open: Option<(VideoHeader, Vec<u8>)>,
    pub dropped: u64,
}

impl Assembler {
    /// One frame's header and decoded body; the units it completed.
    pub fn push(&mut self, h: VideoHeader, body: Vec<u8>) -> Option<AccessUnit> {
        if body.is_empty() {
            self.discard();
            return None;
        }
        let full = h.length == STATION_CHUNK;
        if let Some((open, data)) = &mut self.open
            && open.timestamp == h.timestamp
            && open.sequence == h.sequence
            && !starts_annexb(&body)
        {
            data.extend_from_slice(&body);
            if full {
                return None;
            }
            let (open, data) = self.open.take().expect("open");
            return Some(unit(open, data));
        }
        self.discard();
        if full {
            self.open = Some((h, body));
            return None;
        }
        Some(unit(h, body))
    }

    fn discard(&mut self) {
        if self.open.take().is_some() {
            self.dropped += 1;
        }
    }
}

fn unit(h: VideoHeader, data: Vec<u8>) -> AccessUnit {
    AccessUnit {
        keyframe: h.keyframe,
        width: h.width,
        height: h.height,
        data,
    }
}

/// The codec a keyframe's parameter sets say: H.264 for an SPS, H.265 for
/// a VPS (its two-byte header, layer 0); `None` without either. Only
/// keyframes are read: an H.264 slice (0x41) looks like an H.265 VPS's type.
pub fn sniff_codec(au: &[u8]) -> Option<VideoCodec> {
    let all = nals(au);
    if all.iter().any(|n| n[0] & 0x80 == 0 && nal_type(VideoCodec::H264, n) == 7) {
        return Some(VideoCodec::H264);
    }
    if all
        .iter()
        .any(|n| n.len() >= 2 && nal_type(VideoCodec::H265, n) == 32 && n[0] & 1 == 0 && n[1] == 0x01)
    {
        return Some(VideoCodec::H265);
    }
    None
}

/// Whether decoding can start at `au` in `codec`.
pub fn keyframe(codec: VideoCodec, au: &[u8]) -> bool {
    is_keyframe(codec, au)
}

/// One audio frame's sound units: AAC-LC (ADTS frames, headers off) or
/// G.711 A-law (16 kHz mono, as the eufy app assumes). AAC-ELD and
/// anything else give nothing.
pub fn audio_units(body: &[u8]) -> Vec<(AudioFormat, Bytes)> {
    const AUDIO_HEADER: usize = 16;
    if body.len() <= AUDIO_HEADER {
        return Vec::new();
    }
    let data = &body[AUDIO_HEADER..];
    match body[5] {
        0 => {
            let mut out = Vec::new();
            let mut rest = data;
            while rest.len() >= 7 {
                let Some((format, header)) = AudioFormat::from_adts(rest) else {
                    break;
                };
                let frame_len = (usize::from(rest[3] & 3) << 11) | (usize::from(rest[4]) << 3) | usize::from(rest[5] >> 5);
                if frame_len <= header || frame_len > rest.len() {
                    break;
                }
                out.push((format, Bytes::copy_from_slice(&rest[header..frame_len])));
                rest = &rest[frame_len..];
            }
            out
        }
        2 => vec![(AudioFormat::g711(AudioCodec::Pcma, 16_000, 1), Bytes::copy_from_slice(data))],
        _ => Vec::new(),
    }
}

/// The fakes: an audio frame's body around one ADTS AAC frame.
pub fn audio_body(adts: &[u8], channel: u8) -> Vec<u8> {
    let mut b = vec![0u8; 16];
    b[0..4].copy_from_slice(&(adts.len() as u32).to_le_bytes());
    b[4] = channel;
    b[5] = 0;
    b.extend_from_slice(adts);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(length: u32, seq: u16, ts: u32) -> VideoHeader {
        VideoHeader {
            length,
            keyframe: false,
            sequence: seq,
            width: 320,
            height: 180,
            timestamp: ts,
        }
    }

    #[test]
    fn headers_round_trip() {
        let x = VideoHeader {
            keyframe: true,
            ..h(1234, 7, 99)
        };
        assert_eq!(VideoHeader::parse(&x.write()), Some(x));
    }

    #[test]
    fn split_units_are_rejoined_and_short_ones_dropped() {
        let mut a = Assembler::default();
        let mut first = vec![0, 0, 0, 1, 0x65];
        first.resize(64_000, 7);
        assert!(a.push(h(STATION_CHUNK, 1, 10), first.clone()).is_none());
        let unit = a.push(h(500, 1, 10), vec![8u8; 500]).unwrap();
        assert_eq!(unit.data.len(), 64_500);
        // A unit whose tail never comes is dropped when the next begins.
        assert!(a.push(h(STATION_CHUNK, 2, 20), first).is_none());
        let next = a.push(h(10, 3, 30), vec![0, 0, 0, 1, 0x41, 1, 2, 3, 4, 5]).unwrap();
        assert_eq!(next.data.len(), 10);
        assert_eq!(a.dropped, 1);
    }

    #[test]
    fn plaintext_and_rsa_frames_decode() {
        let rsa = MediaKey::generate().unwrap();
        let keys = VideoKeys { rsa: &rsa, ecc: None };
        let mut d = VideoDecoder::default();
        let au: Vec<u8> = [0, 0, 0, 1, 0x65].into_iter().chain((0..300u32).map(|i| i as u8)).collect();
        let header = VideoHeader {
            keyframe: true,
            ..h(au.len() as u32, 0, 0)
        };
        let mut plain = header.write().to_vec();
        plain.extend_from_slice(&au);
        assert_eq!(d.decode(&plain, 0, &keys).unwrap(), au);
        // RSA: the media key wrapped, a byte, the first 128 bytes AES-ECB.
        let aes = [6u8; 16];
        let mut frame = header.write().to_vec();
        frame.extend_from_slice(&crypto::rsa_wrap(&rsa.modulus_hex(), &aes).unwrap());
        frame.push(0);
        let mut head = au[..128].to_vec();
        crypto::ecb_encrypt(&aes, &mut head).unwrap();
        frame.extend_from_slice(&head);
        frame.extend_from_slice(&au[128..]);
        assert_eq!(d.decode(&frame, 1, &keys).unwrap(), au);
        assert_eq!(sniff_codec(&au), None);
        assert_eq!(sniff_codec(&[0, 0, 0, 1, 0x40, 1]), Some(VideoCodec::H265));
        assert_eq!(sniff_codec(&[0, 0, 0, 1, 0x41, 0x9a]), None, "an H.264 slice isn't a VPS");
        assert_eq!(sniff_codec(&[0, 0, 0, 1, 0x67, 1]), Some(VideoCodec::H264));
    }

    #[test]
    fn e2e_frames_decode_with_the_station_key() {
        let rsa = MediaKey::generate().unwrap();
        let station = crypto::new_ec_key();
        let keys = VideoKeys {
            rsa: &rsa,
            ecc: Some(&station),
        };
        let media = [3u8; 32];
        let au: Vec<u8> = [0, 0, 0, 1, 0x65].into_iter().chain(std::iter::repeat_n(9u8, 200)).collect();
        let header = VideoHeader {
            keyframe: true,
            ..h(au.len() as u32, 0, 0)
        };
        let nonce = [4u8; 12];
        let (ct, tag) = crypto::gcm_seal(&media, &nonce, &au).unwrap();
        let mut frame = header.write().to_vec();
        frame.extend_from_slice(&crypto::ecies_wrap(&media, &station.public_key(), true, true));
        frame.extend_from_slice(&tag);
        frame.extend_from_slice(&nonce);
        frame.extend_from_slice(&ct);
        let mut d = VideoDecoder::default();
        // The RSA unwrap fails on the envelope, no start code follows the
        // header: the E2E path reads it.
        assert_eq!(d.decode(&frame, 2, &keys), Some(au));
    }

    #[test]
    fn sound_frames() {
        let adts = include_bytes!("../../camstead-media/tests/fixtures/tone.aac");
        let frame_len = (usize::from(adts[3] & 3) << 11) | (usize::from(adts[4]) << 3) | usize::from(adts[5] >> 5);
        let body = audio_body(&adts[..frame_len], 0);
        let units = audio_units(&body);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].0.sample_rate, 16_000);
        assert_eq!(units[0].1.len(), frame_len - 7);
        let mut g711 = vec![0u8; 16];
        g711[5] = 2;
        g711.extend_from_slice(&[0xd5; 320]);
        assert_eq!(audio_units(&g711)[0].0.codec, AudioCodec::Pcma);
        let mut eld = vec![0u8; 16];
        eld[5] = 7;
        eld.extend_from_slice(&[1; 20]);
        assert!(audio_units(&eld).is_empty());
    }
}
