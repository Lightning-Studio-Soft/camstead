//! The AV layer's media packets on the DTLS cameras (ported from go2rtc's
//! `pkg/tutk/frame.go`, MIT): a frame is cut into packets, each with a
//! 28- or 36-byte header; the last carries the 40-byte frame info.
//!
//! Header (28 bytes): channel, frame type, version (u16), sequence (u32),
//! channel, type, previous frame (u16), packets in the frame (u16), this
//! packet's index or `0x0028` on the one with the frame info, the size
//! (u32), the previous frame (u32), the frame's number (u32). The 36-byte
//! form (start and extended end) has 8 more bytes after the first 8 (a
//! time and flags), so its fields sit 8 bytes later.
//!
//! Channels: `0x05` keyframes, `0x07` other pictures, `0x03` sound.
//!
//! Frame info (40 bytes, little-endian): codec (u16), flags (keyframe for
//! video; rate, depth and channels for sound), camera index, viewers, frame
//! rate, resolution tier, bit rate, a timestamp in microseconds that wraps
//! each second, a session marker, the payload's size, the frame number, the
//! device's MAC in ASCII (video), padding.

use std::collections::HashMap;

use crate::codec;

pub const CHANNEL_AUDIO: u8 = 0x03;
pub const CHANNEL_IVIDEO: u8 = 0x05;
pub const CHANNEL_PVIDEO: u8 = 0x07;

pub const TYPE_START: u8 = 0x08;
pub const TYPE_START_ALT: u8 = 0x09;
pub const TYPE_CONT: u8 = 0x00;
pub const TYPE_CONT_ALT: u8 = 0x04;
pub const TYPE_END_SINGLE: u8 = 0x01;
pub const TYPE_END_MULTI: u8 = 0x05;
pub const TYPE_END_EXT: u8 = 0x0d;

pub const FRAME_INFO: usize = 40;
/// The AV layer's protocol version, in its messages and packet headers.
pub const PROTO_VERSION: u16 = 0x000c;
/// The marker in a header's index field on the packet with the frame info.
const FI_MARKER: u16 = 0x0028;
/// The timestamp in the frame info wraps each second (in microseconds).
const TS_WRAP: u32 = 1_000_000;

/// The 40 bytes at the end of a frame's last packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameInfo {
    pub codec: u8,
    pub flags: u8,
    pub cam_index: u8,
    pub online: u8,
    pub fps: u8,
    pub res_tier: u8,
    pub bitrate: u8,
    pub timestamp: u32,
    pub session: u32,
    pub payload_size: u32,
    pub frame_no: u32,
}

impl FrameInfo {
    /// From the last 40 bytes of `data`.
    pub fn parse(data: &[u8]) -> Option<Self> {
        let fi = data.get(data.len().checked_sub(FRAME_INFO)?..)?;
        let u = |i: usize| u32::from_le_bytes([fi[i], fi[i + 1], fi[i + 2], fi[i + 3]]);
        Some(Self {
            codec: fi[0],
            flags: fi[2],
            cam_index: fi[3],
            online: fi[4],
            fps: fi[5],
            res_tier: fi[6],
            bitrate: fi[7],
            timestamp: u(8),
            session: u(12),
            payload_size: u(16),
            frame_no: u(20),
        })
    }

    /// Its 40 bytes, with the device's id (12 ASCII bytes) for video.
    pub fn to_bytes(&self, device: &[u8]) -> [u8; FRAME_INFO] {
        let mut b = [0u8; FRAME_INFO];
        b[0] = self.codec;
        b[2] = self.flags;
        b[3] = self.cam_index;
        b[4] = self.online;
        b[5] = self.fps;
        b[6] = self.res_tier;
        b[7] = self.bitrate;
        b[8..12].copy_from_slice(&self.timestamp.to_le_bytes());
        b[12..16].copy_from_slice(&self.session.to_le_bytes());
        b[16..20].copy_from_slice(&self.payload_size.to_le_bytes());
        b[20..24].copy_from_slice(&self.frame_no.to_le_bytes());
        let n = device.len().min(12);
        b[24..24 + n].copy_from_slice(&device[..n]);
        b
    }

    pub fn keyframe(&self) -> bool {
        self.flags == 0x01
    }
}

/// A packet's header, as read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketHeader {
    pub channel: u8,
    pub frame_type: u8,
    pub header_size: usize,
    pub frame_no: u32,
    pub index: u16,
    pub total: u16,
    pub has_frame_info: bool,
}

fn is_end(t: u8) -> bool {
    matches!(t, TYPE_END_SINGLE | TYPE_END_MULTI | TYPE_END_EXT)
}

fn header_size(t: u8) -> usize {
    match t {
        TYPE_START | TYPE_START_ALT | TYPE_END_EXT => 36,
        _ => 28,
    }
}

impl PacketHeader {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < 28 {
            return None;
        }
        let t = data[1];
        let size = header_size(t);
        if data.len() < size {
            return None;
        }
        let o = size - 28;
        let u16le = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);
        let total = u16le(12 + o);
        let marker = u16le(14 + o);
        let frame_no = u32::from_le_bytes(data[24 + o..28 + o].try_into().expect("4 bytes"));
        let fi = marker == FI_MARKER && (is_end(t) || total == 1);
        Some(Self {
            channel: data[0],
            frame_type: t,
            header_size: size,
            frame_no,
            index: if fi { total.saturating_sub(1) } else { marker },
            total,
            has_frame_info: fi,
        })
    }
}

/// One whole frame of video or sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub channel: u8,
    pub codec: u8,
    /// Microseconds since the first frame of its kind (video or sound).
    pub ts_us: u64,
    pub payload: Vec<u8>,
    pub keyframe: bool,
    pub frame_no: u32,
    /// The frame info's flags (sound: its rate and channels).
    pub flags: u8,
}

#[derive(Default)]
struct Assembly {
    frame_no: u32,
    total: u16,
    next: u16,
    data: Vec<u8>,
    info: Option<FrameInfo>,
}

#[derive(Default)]
struct Clock {
    last: Option<u32>,
    us: u64,
}

impl Clock {
    fn update(&mut self, raw: u32) -> u64 {
        if let Some(last) = self.last {
            let delta = if raw >= last {
                raw - last
            } else {
                (TS_WRAP - last % TS_WRAP) + raw
            };
            self.us += u64::from(delta);
        }
        self.last = Some(raw);
        self.us
    }
}

/// Packets in, whole frames out (go2rtc's `FrameHandler`): a frame whose
/// packets don't come in order, or don't add up to its stated size, is
/// dropped.
#[derive(Default)]
pub struct Reassembler {
    channels: HashMap<u8, Assembly>,
    video: Clock,
    audio: Clock,
    /// Frames dropped as incomplete or out of order.
    pub dropped: u64,
}

impl Reassembler {
    /// The frame info of a packet that carries one, when its codec suits
    /// the channel; the payload without it.
    fn split<'a>(data: &'a [u8], h: &PacketHeader) -> (&'a [u8], Option<FrameInfo>) {
        let fi_size = match h.frame_type {
            TYPE_START_ALT if h.total == 1 => FRAME_INFO,
            TYPE_END_SINGLE | TYPE_END_MULTI | TYPE_END_EXT => FRAME_INFO,
            _ => 0,
        };
        let body = &data[h.header_size..];
        if fi_size == 0 || body.len() < fi_size {
            return (body, None);
        }
        let fi = FrameInfo::parse(data).expect("40 bytes");
        let valid = match h.channel {
            CHANNEL_IVIDEO | CHANNEL_PVIDEO => codec::is_video(fi.codec),
            CHANNEL_AUDIO => codec::is_audio(fi.codec),
            _ => false,
        };
        if valid {
            (&body[..body.len() - fi_size], Some(fi))
        } else {
            (body, None)
        }
    }

    /// One packet; the frame it finishes, if any.
    pub fn push(&mut self, data: &[u8]) -> Option<Packet> {
        let h = PacketHeader::parse(data)?;
        let (payload, fi) = Self::split(data, &h);
        match h.channel {
            CHANNEL_AUDIO => {
                let fi = fi?;
                if payload.is_empty() {
                    return None;
                }
                let ts_us = self.audio.update(fi.timestamp);
                Some(Packet {
                    channel: CHANNEL_AUDIO,
                    codec: fi.codec,
                    ts_us,
                    payload: payload.to_vec(),
                    keyframe: false,
                    frame_no: fi.frame_no,
                    flags: fi.flags,
                })
            }
            CHANNEL_IVIDEO | CHANNEL_PVIDEO => self.video(h, payload, fi),
            _ => None,
        }
    }

    fn video(&mut self, h: PacketHeader, payload: &[u8], fi: Option<FrameInfo>) -> Option<Packet> {
        let a = self.channels.entry(h.channel).or_default();
        if h.frame_no != a.frame_no {
            if a.next > 0 && a.next < a.total {
                self.dropped += 1;
            }
            *a = Assembly {
                frame_no: h.frame_no,
                total: h.total,
                ..Assembly::default()
            };
        }
        if h.index != a.next {
            self.dropped += 1;
            *a = Assembly::default();
            return None;
        }
        a.data.extend_from_slice(payload);
        a.next += 1;
        if fi.is_some() {
            a.info = fi;
        }
        if a.next != a.total {
            return None;
        }
        let info = a.info.take()?;
        let data = std::mem::take(&mut a.data);
        *a = Assembly::default();
        if info.payload_size > 0 && data.len() != info.payload_size as usize {
            self.dropped += 1;
            return None;
        }
        if data.is_empty() {
            return None;
        }
        let ts_us = self.video.update(info.timestamp);
        Some(Packet {
            channel: h.channel,
            codec: info.codec,
            ts_us,
            payload: data,
            keyframe: info.keyframe(),
            frame_no: info.frame_no,
            flags: info.flags,
        })
    }
}

/// What the camera side writes: one frame as its packets (the fakes'
/// cameras; also the hub's own sound to a camera, [`audio_out`]).
pub struct Packetizer {
    seq: u32,
    /// The largest payload in one packet.
    pub chunk: usize,
}

impl Default for Packetizer {
    fn default() -> Self {
        Self { seq: 0, chunk: 1000 }
    }
}

#[allow(clippy::too_many_arguments)]
fn header(buf: &mut Vec<u8>, channel: u8, t: u8, seq: u32, prev: u32, total: u16, index: u16, size: u32, frame_no: u32, ts: u32) {
    let long = header_size(t) == 36;
    buf.push(channel);
    buf.push(t);
    buf.extend_from_slice(&PROTO_VERSION.to_le_bytes());
    buf.extend_from_slice(&seq.to_le_bytes());
    if long {
        buf.extend_from_slice(&ts.to_le_bytes());
        buf.extend_from_slice(&0x0010_0001u32.to_le_bytes());
    }
    buf.push(channel);
    buf.push(t);
    buf.extend_from_slice(&(prev as u16).to_le_bytes());
    buf.extend_from_slice(&total.to_le_bytes());
    buf.extend_from_slice(&index.to_le_bytes());
    buf.extend_from_slice(&size.to_le_bytes());
    buf.extend_from_slice(&prev.to_le_bytes());
    buf.extend_from_slice(&frame_no.to_le_bytes());
}

impl Packetizer {
    /// A frame (video on [`CHANNEL_IVIDEO`] or [`CHANNEL_PVIDEO`], sound on
    /// [`CHANNEL_AUDIO`]) as its packets, the frame info on the last.
    /// Keyframes end with the extended type, other pictures with the plain
    /// one, as cameras mix them.
    pub fn frame(&mut self, channel: u8, data: &[u8], info: &FrameInfo, device: &[u8]) -> Vec<Vec<u8>> {
        let fi = info.to_bytes(device);
        let prev = info.frame_no.saturating_sub(1);
        let parts: Vec<&[u8]> = if data.is_empty() {
            vec![&[][..]]
        } else {
            data.chunks(self.chunk).collect()
        };
        let total = parts.len() as u16;
        let mut out = Vec::with_capacity(parts.len());
        for (i, part) in parts.iter().enumerate() {
            self.seq = self.seq.wrapping_add(1);
            let last = i + 1 == parts.len();
            let t = match (channel, total, i, last) {
                (CHANNEL_AUDIO, _, _, _) => TYPE_START_ALT,
                (_, 1, _, _) => TYPE_END_SINGLE,
                (_, _, 0, _) => TYPE_START,
                (CHANNEL_IVIDEO, _, _, true) => TYPE_END_EXT,
                (_, _, _, true) => TYPE_END_MULTI,
                (CHANNEL_IVIDEO, _, _, false) => TYPE_CONT,
                _ => TYPE_CONT_ALT,
            };
            let index = if last { FI_MARKER } else { i as u16 };
            let size = (part.len() + if last { FRAME_INFO } else { 0 }) as u32;
            let mut p = Vec::with_capacity(36 + part.len() + FRAME_INFO);
            header(
                &mut p,
                channel,
                t,
                self.seq,
                prev,
                total,
                index,
                size,
                info.frame_no,
                info.timestamp,
            );
            p.extend_from_slice(part);
            if last {
                p.extend_from_slice(&fi);
            }
            out.push(p);
        }
        out
    }
}

/// The hub's sound to a camera's speaker, one frame (go2rtc's
/// `msgAudioFrame`): a 36-byte header and a 16-byte frame info.
pub fn audio_out(seq: u32, frame_no: u32, timestamp_us: u32, codec_id: u8, rate: u32, stereo: bool, payload: &[u8]) -> Vec<u8> {
    let prev = frame_no.saturating_sub(1);
    let total = payload.len() + 16;
    let mut b = vec![0u8; 36 + total];
    b[0] = CHANNEL_AUDIO;
    b[1] = TYPE_START_ALT;
    b[2..4].copy_from_slice(&PROTO_VERSION.to_le_bytes());
    b[4..8].copy_from_slice(&seq.to_le_bytes());
    b[8..12].copy_from_slice(&timestamp_us.to_le_bytes());
    let flags: u32 = if frame_no == 1 { 0x0000_0001 } else { 0x0010_0001 };
    b[12..16].copy_from_slice(&flags.to_le_bytes());
    b[16] = CHANNEL_AUDIO;
    b[17] = TYPE_END_SINGLE;
    b[18..20].copy_from_slice(&(prev as u16).to_le_bytes());
    b[20..22].copy_from_slice(&1u16.to_le_bytes());
    b[22..24].copy_from_slice(&0x0010u16.to_le_bytes());
    b[24..28].copy_from_slice(&(total as u32).to_le_bytes());
    b[28..32].copy_from_slice(&prev.to_le_bytes());
    b[32..36].copy_from_slice(&frame_no.to_le_bytes());
    b[36..36 + payload.len()].copy_from_slice(payload);
    let fi = &mut b[36 + payload.len()..];
    fi[0] = codec_id;
    fi[2] = codec::audio_flags(rate, stereo);
    fi[4] = 1;
    let start = u64::from(frame_no.saturating_sub(1)) * u64::from(codec::samples_per_frame(codec_id)) * 1000 / u64::from(rate.max(1));
    fi[12..16].copy_from_slice(&(start as u32).to_le_bytes());
    b
}

/// A sound frame the hub sent ([`audio_out`]): its codec and payload (the
/// fakes' cameras read them).
pub fn parse_audio_out(data: &[u8]) -> Option<(u8, &[u8])> {
    if data.len() < 36 + 16 || data[0] != CHANNEL_AUDIO || data[1] != TYPE_START_ALT {
        return None;
    }
    let body = &data[36..];
    let (payload, fi) = body.split_at(body.len() - 16);
    Some((fi[0], payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(codec: u8, flags: u8, ts: u32, size: usize, n: u32) -> FrameInfo {
        FrameInfo {
            codec,
            flags,
            fps: 20,
            res_tier: 4,
            bitrate: 100,
            timestamp: ts,
            session: 7,
            payload_size: size as u32,
            frame_no: n,
            online: 1,
            ..FrameInfo::default()
        }
    }

    #[test]
    fn frames_round_trip_through_their_packets() {
        let mut p = Packetizer::default();
        let mut r = Reassembler::default();
        let key: Vec<u8> = (0..3500u32).map(|i| i as u8).collect();
        let packets = p.frame(CHANNEL_IVIDEO, &key, &info(codec::H264, 1, 990_000, key.len(), 1), b"AABBCCDDEEFF");
        assert_eq!(packets.len(), 4);
        assert_eq!(packets[0][1], TYPE_START);
        assert_eq!(packets[3][1], TYPE_END_EXT);
        let mut out = None;
        for pk in &packets {
            out = r.push(pk).or(out);
        }
        let f = out.expect("a frame");
        assert_eq!((f.payload, f.keyframe, f.codec, f.ts_us), (key.clone(), true, codec::H264, 0));
        // A small picture: one packet; its clock wrapped the second.
        let small = vec![9u8; 300];
        let packets = p.frame(CHANNEL_PVIDEO, &small, &info(codec::H264, 0, 40_000, 300, 2), b"AABBCCDDEEFF");
        assert_eq!((packets.len(), packets[0][1]), (1, TYPE_END_SINGLE));
        let f = r.push(&packets[0]).expect("a frame");
        assert_eq!((f.keyframe, f.ts_us, f.payload.len()), (false, 50_000, 300));
        // Sound.
        let pcm = vec![0x55u8; 320];
        let packets = p.frame(
            CHANNEL_AUDIO,
            &pcm,
            &info(codec::PCMA, codec::audio_flags(8000, false), 0, 320, 3),
            b"",
        );
        assert_eq!((packets.len(), packets[0][1]), (1, TYPE_START_ALT));
        let f = r.push(&packets[0]).expect("sound");
        assert_eq!(
            (f.codec, f.payload.len(), codec::audio_params(f.flags)),
            (codec::PCMA, 320, (8000, 1))
        );
    }

    #[test]
    fn a_lost_packet_drops_the_frame() {
        let mut p = Packetizer::default();
        let mut r = Reassembler::default();
        let data = vec![1u8; 2500];
        let packets = p.frame(CHANNEL_PVIDEO, &data, &info(codec::H265, 0, 0, data.len(), 5), b"");
        assert!(r.push(&packets[0]).is_none());
        assert!(r.push(&packets[2]).is_none(), "the middle one lost");
        assert_eq!(r.dropped, 1);
        // The next frame plays.
        let packets = p.frame(CHANNEL_PVIDEO, &data, &info(codec::H265, 0, 50_000, data.len(), 6), b"");
        let got: Vec<_> = packets.iter().filter_map(|pk| r.push(pk)).collect();
        assert_eq!(got.len(), 1);
        // A size that doesn't add up is dropped too.
        let packets = p.frame(CHANNEL_PVIDEO, &data, &info(codec::H265, 0, 100_000, data.len() + 1, 7), b"");
        assert!(packets.iter().all(|pk| r.push(pk).is_none()));
    }

    #[test]
    fn the_hubs_sound_frame() {
        let b = audio_out(3, 2, 20_000, codec::PCMU, 8000, false, &[1, 2, 3]);
        assert_eq!(b.len(), 36 + 3 + 16);
        assert_eq!(u32::from_le_bytes(b[12..16].try_into().unwrap()), 0x0010_0001);
        assert_eq!(parse_audio_out(&b), Some((codec::PCMU, &[1u8, 2, 3][..])));
        let h = PacketHeader::parse(&b).unwrap();
        assert_eq!((h.channel, h.total, h.header_size), (CHANNEL_AUDIO, 1, 36));
    }
}
