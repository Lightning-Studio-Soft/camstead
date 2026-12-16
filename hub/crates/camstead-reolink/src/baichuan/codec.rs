//! Baichuan framing: 20/24-byte headers, message classes, frame splitting.
//!
//! Ported from reolink_aio (MIT, see NOTICE): `baichuan/baichuan.py::send`
//! and `baichuan/base_protocol.py::parse_bc_data`.

use bytes::{Buf, Bytes, BytesMut};

pub const MAGIC: [u8; 4] = [0xf0, 0xde, 0xbc, 0x0a];

/// Channel id byte meaning "the host itself".
pub const CH_HOST: u8 = 250;
/// Channel id byte used for the event subscription.
pub const CH_PUSH: u8 = 251;

const CLASS_MODERN_24: [u8; 2] = [0x14, 0x64];
const CLASS_LEGACY_20: [u8; 2] = [0x14, 0x65];
const CLASS_MODERN_20: [u8; 2] = [0x14, 0x66];
const CLASS_ZERO_24: [u8; 2] = [0x00, 0x00];

/// How an outgoing message is framed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// 24-byte header with status and payload offset (everything after login).
    Modern,
    /// 20-byte legacy header; only used to ask for the login nonce.
    Legacy,
}

/// `full_mess_id` as it appears on the wire: channel byte + 24-bit counter.
pub fn full_mess_id(ch_id: u8, counter: u32) -> u32 {
    u32::from(ch_id) | ((counter & 0x00ff_ffff) << 8)
}

/// Build an outgoing message. `ext` and `body` are already encrypted.
pub fn encode(cmd_id: u32, ch_id: u8, counter: u32, class: Class, ext: &[u8], body: &[u8]) -> Vec<u8> {
    let len = (ext.len() + body.len()) as u32;
    let mut out = Vec::with_capacity(24 + len as usize);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&cmd_id.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&full_mess_id(ch_id, counter).to_le_bytes());
    match class {
        Class::Modern => {
            out.extend_from_slice(&[0x00, 0x00]); // status
            out.extend_from_slice(&CLASS_MODERN_24);
            out.extend_from_slice(&(ext.len() as u32).to_le_bytes()); // payload offset
        }
        Class::Legacy => {
            out.extend_from_slice(&[0x12, 0xdc]);
            out.extend_from_slice(&CLASS_LEGACY_20);
        }
    }
    out.extend_from_slice(ext);
    out.extend_from_slice(body);
    out
}

/// One received message.
#[derive(Debug, Clone)]
pub struct Frame {
    pub cmd_id: u32,
    pub mess_id: u32,
    pub header_len: usize,
    /// Bytes 16..18: the status code (24-byte header) or encryption marker (20-byte header).
    pub marker: [u8; 2],
    /// The (encrypted) XML part.
    pub body: Bytes,
    /// Binary payload after the XML part (e.g. snapshots), still as received.
    pub payload: Bytes,
}

impl Frame {
    pub fn ch_id(&self) -> u8 {
        (self.mess_id & 0xff) as u8
    }

    /// HTTP-like status code of a 24-byte-header reply (200 = OK).
    pub fn status(&self) -> Option<u16> {
        (self.header_len == 24).then(|| u16::from_le_bytes(self.marker))
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CodecError {
    #[error("legacy message class from cmd {0}; not supported")]
    Legacy(u32),
    #[error("unknown message class {0:02x?}")]
    UnknownClass([u8; 2]),
}

/// Take one complete frame off the front of `buf`, if there is one.
/// Garbage before a magic header is dropped.
pub fn try_parse(buf: &mut BytesMut) -> Result<Option<Frame>, CodecError> {
    resync(buf);
    if buf.len() < 20 {
        return Ok(None);
    }
    let cmd_id = u32::from_le_bytes(buf[4..8].try_into().unwrap());
    let len_body = u32::from_le_bytes(buf[8..12].try_into().unwrap()) as usize;
    let mess_id = u32::from_le_bytes(buf[12..16].try_into().unwrap());
    let marker = [buf[16], buf[17]];
    let class = [buf[18], buf[19]];

    let (header_len, mut payload_offset) = match class {
        CLASS_MODERN_20 => (20, 0),
        CLASS_MODERN_24 | CLASS_ZERO_24 => {
            if buf.len() < 24 {
                return Ok(None);
            }
            (24, u32::from_le_bytes(buf[20..24].try_into().unwrap()) as usize)
        }
        CLASS_LEGACY_20 => {
            if buf.len() >= 20 + len_body {
                buf.advance(20 + len_body);
            }
            return Err(CodecError::Legacy(cmd_id));
        }
        other => {
            buf.advance(4); // skip this magic and look for the next frame
            return Err(CodecError::UnknownClass(other));
        }
    };

    if buf.len() < header_len + len_body {
        return Ok(None);
    }
    if payload_offset == 0 || payload_offset > len_body {
        payload_offset = len_body;
    }
    let mut frame = buf.split_to(header_len + len_body).freeze();
    frame.advance(header_len);
    let body = frame.split_to(payload_offset);
    Ok(Some(Frame {
        cmd_id,
        mess_id,
        header_len,
        marker,
        body,
        payload: frame,
    }))
}

fn resync(buf: &mut BytesMut) {
    if buf.len() < 4 || buf[..4] == MAGIC {
        return;
    }
    match buf.windows(4).position(|w| w == MAGIC) {
        Some(pos) => buf.advance(pos),
        None => {
            // Keep a possible partial magic at the end.
            let keep = (1..4)
                .rev()
                .find(|&n| buf.len() >= n && MAGIC.starts_with(&buf[buf.len() - n..]))
                .unwrap_or(0);
            let drop = buf.len() - keep;
            buf.advance(drop);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_modern_header_like_reference() {
        let msg = encode(1, CH_HOST, 1, Class::Modern, b"", b"abc");
        assert_eq!(&msg[..4], &MAGIC);
        assert_eq!(u32::from_le_bytes(msg[4..8].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(msg[8..12].try_into().unwrap()), 3);
        assert_eq!(msg[12], CH_HOST);
        assert_eq!(&msg[13..16], &[1, 0, 0]);
        assert_eq!(&msg[16..20], &[0x00, 0x00, 0x14, 0x64]);
        assert_eq!(u32::from_le_bytes(msg[20..24].try_into().unwrap()), 0);
        assert_eq!(&msg[24..], b"abc");
    }

    #[test]
    fn encodes_legacy_nonce_request() {
        let msg = encode(1, CH_HOST, 7, Class::Legacy, b"", b"");
        assert_eq!(msg.len(), 20);
        assert_eq!(&msg[16..20], &[0x12, 0xdc, 0x14, 0x65]);
    }

    fn reply(cmd: u32, mess_id: u32, status: u16, xml: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&cmd.to_le_bytes());
        out.extend_from_slice(&((xml.len() + payload.len()) as u32).to_le_bytes());
        out.extend_from_slice(&mess_id.to_le_bytes());
        out.extend_from_slice(&status.to_le_bytes());
        out.extend_from_slice(&CLASS_MODERN_24);
        let offset = if payload.is_empty() { 0 } else { xml.len() as u32 };
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(xml);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn parses_split_and_back_to_back_frames() {
        let a = reply(37, full_mess_id(250, 5), 200, b"<xml a/>", b"");
        let b = reply(33, full_mess_id(251, 0), 200, b"<xml b/>", b"\x01\x02");
        let mut all = a.clone();
        all.extend_from_slice(&b);

        // Arrives in three pieces.
        let mut buf = BytesMut::new();
        buf.extend_from_slice(&all[..10]);
        assert!(try_parse(&mut buf).unwrap().is_none());
        buf.extend_from_slice(&all[10..30]);
        assert!(try_parse(&mut buf).unwrap().is_none());
        buf.extend_from_slice(&all[30..]);

        let f1 = try_parse(&mut buf).unwrap().unwrap();
        assert_eq!((f1.cmd_id, f1.ch_id(), f1.status()), (37, 250, Some(200)));
        assert_eq!(&f1.body[..], b"<xml a/>");
        let f2 = try_parse(&mut buf).unwrap().unwrap();
        assert_eq!((f2.cmd_id, f2.ch_id()), (33, 251));
        assert_eq!(&f2.body[..], b"<xml b/>");
        assert_eq!(&f2.payload[..], b"\x01\x02");
        assert!(buf.is_empty());
    }

    #[test]
    fn drops_garbage_before_magic() {
        let mut buf = BytesMut::from(&b"junkjunk"[..]);
        buf.extend_from_slice(&reply(93, full_mess_id(250, 1), 200, b"", b""));
        let f = try_parse(&mut buf).unwrap().unwrap();
        assert_eq!(f.cmd_id, 93);
    }

    #[test]
    fn mess_id_counter_wraps_at_24_bits() {
        assert_eq!(full_mess_id(1, 0x0100_0002), 1 | (2 << 8));
    }
}
