//! `OPSNAP`'s answer: a JPEG of the channel, in one frame or several. Two
//! shapes, as python-dvr's `reassemble_bin_payload` reads them (MIT): the
//! JPEG itself (it starts `FF D8`), or a media packet of type `0x1FE`
//! (`00 00 01 FE`, then fps, size, time and the JPEG's length in a 16-byte
//! head) whose bytes go on in the next frames. A device without it
//! answers JSON with a `Ret`.

use bytes::Bytes;

use crate::client::Error;
use crate::frame::{Frame, parse_json, ret, ret_of};

/// The most a picture may take.
const MAX: usize = 8 << 20;
const MEDIA_JPEG: [u8; 4] = [0, 0, 1, 0xFE];

fn joined(frames: &[Frame]) -> Vec<u8> {
    frames.iter().flat_map(|f| f.payload.iter().copied()).collect()
}

fn ends_jpeg(b: &[u8]) -> bool {
    let end = b.iter().rposition(|x| *x != 0).map_or(0, |i| i + 1);
    b[..end].ends_with(&[0xFF, 0xD9])
}

/// The media packet's JPEG length, from its head.
fn media_len(first: &[u8]) -> Option<usize> {
    let b: [u8; 4] = first.get(12..16)?.try_into().ok()?;
    usize::try_from(u32::from_le_bytes(b)).ok()
}

/// Whether the frames so far are the whole answer.
pub fn complete(frames: &[Frame]) -> bool {
    let Some(first) = frames.first() else {
        return false;
    };
    let size: usize = frames.iter().map(|f| f.payload.len()).sum();
    if size > MAX {
        return true;
    }
    if first.total > 1 {
        return frames.len() >= usize::from(first.total);
    }
    let p = &first.payload;
    if p.starts_with(&[0xFF, 0xD8]) {
        return ends_jpeg(&joined(frames));
    }
    if p.starts_with(&MEDIA_JPEG) {
        return media_len(p).is_none_or(|len| size.saturating_sub(16) >= len);
    }
    // JSON (a refusal), or something else: one frame.
    true
}

/// The JPEG in a complete answer.
pub fn assemble(frames: &[Frame]) -> Result<Bytes, Error> {
    let all = joined(frames);
    if all.len() > MAX {
        return Err(Error::Bad("a snapshot over 8 MiB".into()));
    }
    let jpeg = if all.starts_with(&MEDIA_JPEG) {
        let len = media_len(&all).unwrap_or(0);
        let body = all.get(16..).unwrap_or_default();
        body[..len.min(body.len())].to_vec()
    } else if all.starts_with(&[0xFF, 0xD8]) {
        all
    } else if let Some(v) = parse_json(&all) {
        return Err(match ret_of(&v) {
            Some(c) if ret::forbidden(c) => Error::Forbidden,
            Some(c) if ret::missing(c) => Error::Missing(c),
            Some(c) if ret::logged_out(c) => Error::Expired,
            Some(c) => Error::Declined(c),
            None => Error::Bad("the snapshot's answer has no picture".into()),
        });
    } else {
        return Err(Error::Bad("the snapshot isn't a JPEG".into()));
    };
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return Err(Error::Bad("the snapshot isn't a JPEG".into()));
    }
    Ok(Bytes::from(jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn frame(payload: Vec<u8>, total: u8, index: u8) -> Frame {
        Frame {
            version: 0,
            session: 1,
            seq: 0,
            total,
            index,
            msg: 1561,
            payload,
        }
    }

    fn jpeg() -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0];
        j.extend(std::iter::repeat_n(7u8, 100));
        j.extend_from_slice(&[0xFF, 0xD9]);
        j
    }

    #[test]
    fn a_jpeg_in_one_frame_or_several() {
        let j = jpeg();
        let one = [frame(j.clone(), 1, 0)];
        assert!(complete(&one));
        assert_eq!(assemble(&one).unwrap(), j);
        // Cut in three, the packet count said.
        let parts: Vec<Frame> = j
            .chunks(40)
            .enumerate()
            .map(|(i, c)| frame(c.to_vec(), 3, u8::try_from(i).unwrap()))
            .collect();
        assert!(!complete(&parts[..2]));
        assert!(complete(&parts));
        assert_eq!(assemble(&parts).unwrap(), j);
        // Cut with no count: its end marker says.
        let unsaid: Vec<Frame> = j.chunks(40).map(|c| frame(c.to_vec(), 0, 0)).collect();
        assert!(!complete(&unsaid[..1]));
        assert!(complete(&unsaid));
    }

    #[test]
    fn a_media_packet_of_a_jpeg() {
        let j = jpeg();
        let mut head = MEDIA_JPEG.to_vec();
        head.extend_from_slice(&[0, 0, 80, 45, 0, 0, 0, 0]);
        head.extend_from_slice(&u32::try_from(j.len()).unwrap().to_le_bytes());
        let mut first = head.clone();
        first.extend_from_slice(&j[..50]);
        let frames = [frame(first, 0, 0), frame(j[50..].to_vec(), 0, 0)];
        assert!(!complete(&frames[..1]));
        assert!(complete(&frames));
        assert_eq!(assemble(&frames).unwrap(), j);
    }

    #[test]
    fn a_device_without_snapshots_says_so() {
        let mut no = json!({ "Name": "OPSNAP", "Ret": 605, "SessionID": "0x00000001" })
            .to_string()
            .into_bytes();
        no.extend_from_slice(b"\n\0");
        let frames = [frame(no, 0, 0)];
        assert!(complete(&frames));
        assert_eq!(assemble(&frames), Err(Error::Missing(605)));
    }
}
