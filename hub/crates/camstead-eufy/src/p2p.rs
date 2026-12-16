//! eufy's P2P framing (ThroughTek PPCS as eufy uses it), ported from
//! eufy-sdk's `transport/p2p/codec.ts` (Apache-2.0; see `NOTICE`).
//!
//! Every UDP packet is `[0xf1, type][payload length: 2 BE][payload]`. A
//! DATA packet's payload is `[0xd1, data type][sequence: 2 BE]` and then
//! frames back to back, each `"XZYH" [command: 2 LE] [length: 4 LE] [magic:
//! 2] [channel] [sign code] [type] [0]` and its body. The station acks each
//! DATA packet by data type and sequence.

use crate::crypto;

/// Packet types (the first byte is always 0xf1).
pub mod msg {
    pub const LOCAL_LOOKUP: u8 = 0x30;
    /// The station's answer to a local lookup; also CHECK_CAM from us.
    pub const LOOKUP_RESP: u8 = 0x41;
    pub const CHECK_CAM: u8 = 0x41;
    pub const CAM_ID: u8 = 0x42;
    pub const CAM_ADDR: u8 = 0x43;
    pub const DATA: u8 = 0xd0;
    pub const ACK: u8 = 0xd1;
    pub const PING: u8 = 0xe0;
    pub const PONG: u8 = 0xe1;
    pub const END: u8 = 0xf0;
}

/// Data types: the second byte of a DATA packet's header.
pub mod data_type {
    pub const DATA: u8 = 0;
    pub const VIDEO: u8 = 1;
    pub const CONTROL: u8 = 2;
    pub const BINARY: u8 = 3;
}

/// Commands this driver sends or reads.
pub mod cmd {
    /// Sent on connect; the station answers with its cipher id and the
    /// level-2 session key, ECIES-wrapped.
    pub const GATEWAYINFO: u16 = 1100;
    /// A HomeBase camera's media start (inside a 1350 envelope).
    pub const START_REALTIME_MEDIA: u16 = 1003;
    pub const STOP_REALTIME_MEDIA: u16 = 1004;
    /// The level-2 media envelope (`CMD_SET_PAYLOAD`).
    pub const SET_PAYLOAD: u16 = 1350;
    /// A camera on its own session: the JSON control wrapper.
    pub const CONTROL_PAYLOAD: u16 = 1700;
    /// Inside 1700: start live.
    pub const START_LIVE: u16 = 1000;
    /// Holds an own-session camera's stream open.
    pub const STREAM_KEEPALIVE: u16 = 1139;
    pub const VIDEO_FRAME: u16 = 1300;
    pub const AUDIO_FRAME: u16 = 1301;
}

pub const MAGIC: &[u8; 4] = b"XZYH";
pub const FRAME_HEADER: usize = 16;
/// The station's own channel.
pub const STATION_CHANNEL: u8 = 255;

/// A packet: `[0xf1, kind][length BE][payload]`.
pub fn packet(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(payload.len() + 4);
    p.push(0xf1);
    p.push(kind);
    p.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    p.extend_from_slice(payload);
    p
}

/// A packet's type, when it's one of eufy's (`0xf1 …`, at least 4 bytes).
pub fn kind(packet: &[u8]) -> Option<u8> {
    (packet.len() >= 4 && packet[0] == 0xf1).then_some(packet[1])
}

/// A P2P id (`ABCDEFG-012345-ABCDE`) as the 20 bytes lookups carry: the
/// prefix in 8 bytes, the number in 4 (big-endian), the suffix in 8.
pub fn did_bytes(did: &str) -> Option<[u8; 20]> {
    let mut parts = did.split('-');
    let (prefix, number, suffix) = (parts.next()?, parts.next()?, parts.next()?);
    let number: u32 = number.parse().ok()?;
    let mut out = [0u8; 20];
    let p = prefix.as_bytes();
    out[..p.len().min(8)].copy_from_slice(&p[..p.len().min(8)]);
    out[8..12].copy_from_slice(&number.to_be_bytes());
    let s = suffix.as_bytes();
    out[12..12 + s.len().min(8)].copy_from_slice(&s[..s.len().min(8)]);
    Some(out)
}

/// The level-1 key: the station serial's last 7 characters, then 9 of
/// the P2P id from its first dash (`0000001` + `-000001-F`).
pub fn level1_key(station_sn: &str, did: &str) -> Option<[u8; 16]> {
    let sn = station_sn.as_bytes();
    let tail = &sn[sn.len().saturating_sub(7)..];
    let dash = did.find('-')?;
    let mid = did.as_bytes().get(dash..dash + 9)?;
    let mut key = [0u8; 16];
    if tail.len() + mid.len() != 16 {
        return None;
    }
    key[..tail.len()].copy_from_slice(tail);
    key[tail.len()..].copy_from_slice(mid);
    Some(key)
}

/// `CHECK_CAM`'s payload: the P2P id and three zeros.
pub fn check_cam_payload(did: &[u8; 20]) -> Vec<u8> {
    let mut p = did.to_vec();
    p.extend_from_slice(&[0, 0, 0]);
    p
}

/// A DATA packet's payload: `[0xd1, data type][sequence BE]"XZYH"[command
/// LE]` then the command body.
pub fn command(seq: u16, command: u16, data_type: u8, body: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(body.len() + 10);
    p.extend_from_slice(&[0xd1, data_type]);
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(MAGIC);
    p.extend_from_slice(&command.to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// A command body: `[length: 2 LE][0 0][magic: 2][channel][sign code]
/// [stream id][0]` and the data.
pub fn body(data: &[u8], channel: u8, sign_code: u8, magic: [u8; 2], stream_id: u8) -> Vec<u8> {
    let mut b = Vec::with_capacity(data.len() + 10);
    b.extend_from_slice(&(data.len() as u16).to_le_bytes());
    b.extend_from_slice(&[0, 0]);
    b.extend_from_slice(&magic);
    b.extend_from_slice(&[channel, sign_code, stream_id, 0]);
    b.extend_from_slice(data);
    b
}

/// An empty command body for `channel` (GATEWAYINFO, the keepalive).
pub fn void_body(channel: u8) -> Vec<u8> {
    vec![0, 0, 0, 0, 1, 0, channel, 0, 0, 0]
}

/// An ACK's payload for one DATA packet.
pub fn ack_payload(data_type: u8, seq: u16) -> Vec<u8> {
    let mut p = vec![0xd1, data_type, 0, 1];
    p.extend_from_slice(&seq.to_be_bytes());
    p
}

/// The sequences an ACK takes back, and their data type.
pub fn parse_ack(packet: &[u8]) -> Option<(u8, Vec<u16>)> {
    if packet.len() < 8 || packet[4] != 0xd1 {
        return None;
    }
    let count = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let seqs = (0..count)
        .map_while(|i| packet.get(8 + 2 * i..10 + 2 * i))
        .map(|s| u16::from_be_bytes([s[0], s[1]]))
        .collect();
    Some((packet[5], seqs))
}

/// A frame's 16-byte header (from `"XZYH"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub command: u16,
    pub length: u32,
    pub channel: u8,
    pub sign_code: u8,
    pub kind: u8,
}

impl FrameHeader {
    pub fn parse(frame: &[u8]) -> Option<Self> {
        if frame.len() < FRAME_HEADER || &frame[..4] != MAGIC {
            return None;
        }
        Some(Self {
            command: u16::from_le_bytes([frame[4], frame[5]]),
            length: u32::from_le_bytes([frame[6], frame[7], frame[8], frame[9]]),
            channel: frame[12],
            sign_code: frame[13],
            kind: frame[14],
        })
    }
}

/// Zero-padded to whole AES blocks (eufy pads with zeros, not PKCS#7).
pub fn pad16(data: &[u8]) -> Vec<u8> {
    let mut v = data.to_vec();
    let len = data.len().max(1).div_ceil(16) * 16;
    v.resize(len, 0);
    v
}

/// Level 1: AES-128-ECB of the zero-padded data.
pub fn level1_seal(key: &[u8; 16], data: &[u8]) -> Vec<u8> {
    let mut v = pad16(data);
    crypto::ecb_encrypt(key, &mut v).expect("whole blocks");
    v
}

/// Level 1, opened; `None` unless whole blocks.
pub fn level1_open(key: &[u8; 16], data: &[u8]) -> Option<Vec<u8>> {
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return None;
    }
    let mut v = data.to_vec();
    crypto::ecb_decrypt(key, &mut v).ok()?;
    Some(v)
}

/// The level-2 sub-header base: `[seq, 03, 02, 01]` as a u32 LE.
const LEVEL2_SEQ_BASE: u32 = 0x0102_0300;

/// Level 2 for a command (sign code 8): `tag ‖ nonce ‖ [seq,3,2,1] ‖
/// ciphertext`, AES-256-GCM under the session key.
pub fn level2_seal(key: &[u8; 32], seq: u32, plain: &[u8]) -> Vec<u8> {
    let nonce: [u8; 12] = rand::random();
    let (ct, tag) = crypto::gcm_seal(key, &nonce, plain).expect("GCM");
    let mut out = Vec::with_capacity(ct.len() + 32);
    out.extend_from_slice(&tag);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&LEVEL2_SEQ_BASE.wrapping_add(seq).to_le_bytes());
    out.extend_from_slice(&ct);
    out
}

/// Level 2, opened: sign code 8 has the 4-byte sub-header, 2 doesn't.
pub fn level2_open(key: &[u8; 32], sign_code: u8, data: &[u8]) -> Option<Vec<u8>> {
    let at = if sign_code == 8 { 32 } else { 28 };
    if data.len() < at {
        return None;
    }
    let nonce: [u8; 12] = data[16..28].try_into().ok()?;
    crypto::gcm_open(key, &nonce, &data[at..], &data[..16])
}

/// Level 2 for the station's own frames (sign code 2: no sub-header): the fakes.
pub fn level2_seal_station(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let nonce: [u8; 12] = rand::random();
    let (ct, tag) = crypto::gcm_seal(key, &nonce, plain).expect("GCM");
    let mut out = tag.to_vec();
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_keys() {
        let did = did_bytes("ABCDEFG-000001-FAKEX").unwrap();
        assert_eq!(&did[..8], b"ABCDEFG\0");
        assert_eq!(&did[8..12], &[0, 0, 0, 1]);
        assert_eq!(&did[12..17], b"FAKEX");
        assert!(did_bytes("nodashes").is_none());
        assert_eq!(
            &level1_key("T8410FAKE00000001", "ABCDEFG-000001-FAKEX").unwrap(),
            b"0000001-000001-F"
        );
        assert!(level1_key("T8410FAKE00000001", "ABC").is_none());
    }

    #[test]
    fn frames_round_trip() {
        let p = command(7, cmd::GATEWAYINFO, data_type::DATA, &void_body(STATION_CHANNEL));
        let pkt = packet(msg::DATA, &p);
        assert_eq!(&pkt[..4], &[0xf1, 0xd0, 0, 20]);
        assert_eq!(&pkt[4..8], &[0xd1, 0, 0, 7]);
        let h = FrameHeader::parse(&pkt[8..]).unwrap();
        assert_eq!((h.command, h.length, h.channel, h.sign_code), (1100, 0, 255, 0));
        let ack = packet(msg::ACK, &ack_payload(data_type::VIDEO, 513));
        assert_eq!(parse_ack(&ack), Some((data_type::VIDEO, vec![513])));
    }

    #[test]
    fn levels_round_trip() {
        let k1 = *b"0000001-000001-F";
        let sealed = level1_seal(&k1, b"{\"a\":1}");
        assert_eq!(sealed.len(), 16);
        assert_eq!(&level1_open(&k1, &sealed).unwrap()[..7], b"{\"a\":1}");
        let k2 = [9u8; 32];
        let s = level2_seal(&k2, 3, b"start");
        assert_eq!(&s[28..32], &[3, 3, 2, 1]);
        assert_eq!(level2_open(&k2, 8, &s).unwrap(), b"start");
        let s = level2_seal_station(&k2, b"info");
        assert_eq!(level2_open(&k2, 2, &s).unwrap(), b"info");
        assert!(level2_open(&[1u8; 32], 2, &s).is_none());
    }
}
