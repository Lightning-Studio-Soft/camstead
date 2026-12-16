//! Snapshots (`snapshot.cgi`), repaired where Dahua's JPEGs are malformed.
//!
//! Ported from rroller/dahua (`client.py`: `strip_dahua_snapshot_trailer`,
//! `repair_dahua_snapshot_header`; https://github.com/rroller/dahua), MIT
//! License, Copyright (c) 2020 Joakim Sørensen. Both quirks were measured
//! there: a VTO doorbell ends every JPEG eight bytes past its end-of-image
//! marker with `dhav` and four bytes, and a DH-IPC-HFW2449TL-S-PRO sent a
//! comment segment whose declared length was 608 bytes short. Strict
//! decoders refuse both; lenient ones hide them.

const SOI: [u8; 2] = [0xff, 0xd8];
const EOI: [u8; 2] = [0xff, 0xd9];
const TRAILER: &[u8] = b"dhav";
const SOS: u8 = 0xda;
const COM: u8 = 0xfe;
const APP0: u8 = 0xe0;
const APP15: u8 = 0xef;

/// Header markers that carry a two-byte length.
fn has_length(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf | 0xda..=0xdf | 0xfe) || (APP0..=APP15).contains(&marker)
}

/// Drops a `dhav` block after the end-of-image marker; anything else is
/// left alone (cutting an image on a guess is worse than a trailer).
pub fn strip_trailer(data: &[u8]) -> &[u8] {
    if !data.starts_with(&SOI) || data.ends_with(&EOI) {
        return data;
    }
    let Some(end) = data.windows(2).rposition(|w| w == EOI) else {
        return data;
    };
    if !data[end + 2..].starts_with(TRAILER) {
        return data;
    }
    &data[..end + 2]
}

fn segment_length(data: &[u8], at: usize) -> Option<usize> {
    let hi = *data.get(at + 2)?;
    let lo = *data.get(at + 3)?;
    Some(usize::from(hi) << 8 | usize::from(lo))
}

/// Every header segment's length lands on the next marker, up to the scan.
fn consistent(data: &[u8]) -> bool {
    let mut i = 2;
    while i + 3 < data.len() {
        if data[i] != 0xff {
            return false;
        }
        let marker = data[i + 1];
        if marker == 0xff {
            i += 1;
            continue;
        }
        if marker == SOS {
            return true;
        }
        if !has_length(marker) {
            return false;
        }
        match segment_length(data, i) {
            Some(len) if len >= 2 => i += 2 + len,
            _ => return false,
        }
    }
    false
}

/// Drops a comment or application segment that declares the wrong length,
/// when what's left is consistent; otherwise the image as it came.
pub fn repair_header(data: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    use std::borrow::Cow;
    if !data.starts_with(&SOI) || consistent(data) {
        return Cow::Borrowed(data);
    }
    let mut i = 2;
    while i + 3 < data.len() {
        if data[i] != 0xff {
            return Cow::Borrowed(data);
        }
        let marker = data[i + 1];
        if marker == 0xff {
            i += 1;
            continue;
        }
        if marker == SOS || !has_length(marker) {
            return Cow::Borrowed(data);
        }
        let Some(len) = segment_length(data, i).filter(|l| *l >= 2) else {
            return Cow::Borrowed(data);
        };
        let end = i + 2 + len;
        if end + 1 < data.len() && data[end] == 0xff {
            i = end;
            continue;
        }
        // This segment doesn't end where it says. Only an ignorable one
        // (a comment, application data) may go.
        if marker != COM && !(APP0..=APP15).contains(&marker) {
            return Cow::Borrowed(data);
        }
        let Some(resume) = (i + 4..data.len().saturating_sub(1)).find(|&j| data[j] == 0xff && has_length(data[j + 1])) else {
            return Cow::Borrowed(data);
        };
        let mut repaired = Vec::with_capacity(data.len());
        repaired.extend_from_slice(&data[..i]);
        repaired.extend_from_slice(&data[resume..]);
        return if consistent(&repaired) {
            Cow::Owned(repaired)
        } else {
            Cow::Borrowed(data)
        };
    }
    Cow::Borrowed(data)
}

/// The camera's JPEG as a decoder can read it.
pub fn repaired(data: bytes::Bytes) -> bytes::Bytes {
    let stripped = strip_trailer(&data);
    match repair_header(stripped) {
        std::borrow::Cow::Owned(v) => bytes::Bytes::from(v),
        std::borrow::Cow::Borrowed(b) if b.len() == data.len() => data,
        std::borrow::Cow::Borrowed(b) => data.slice(..b.len()),
    }
}

/// A small, well-formed JPEG shape for tests (it isn't a picture): SOI,
/// JFIF, a comment, a quantisation table, a frame header, a scan, EOI.
pub fn test_jpeg(comment: &[u8]) -> Vec<u8> {
    let mut v = vec![0xff, 0xd8];
    v.extend_from_slice(&[0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0]);
    let len = u16::try_from(comment.len() + 2).unwrap_or(u16::MAX);
    v.extend_from_slice(&[0xff, 0xfe]);
    v.extend_from_slice(&len.to_be_bytes());
    v.extend_from_slice(comment);
    v.extend_from_slice(&[0xff, 0xdb, 0x00, 0x43, 0x00]);
    v.extend(std::iter::repeat_n(1u8, 64));
    v.extend_from_slice(&[0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00]);
    v.extend_from_slice(&[0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00]);
    v.extend_from_slice(&[0x12, 0x34, 0x56]);
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doorbells_trailer_is_cut_off() {
        let jpeg = test_jpeg(b"ok");
        let mut vto = jpeg.clone();
        vto.extend_from_slice(b"dhav\x01\x02\x03\x04");
        assert_eq!(strip_trailer(&vto), &jpeg[..]);
        assert_eq!(strip_trailer(&jpeg), &jpeg[..], "a whole JPEG is left alone");
        let mut other = jpeg.clone();
        other.extend_from_slice(b"junk");
        assert_eq!(strip_trailer(&other), &other[..], "only Dahua's trailer goes");
    }

    #[test]
    fn a_comment_that_lies_about_its_length_is_dropped() {
        let good = test_jpeg(b"0123456789");
        assert!(consistent(&good));
        assert!(matches!(repair_header(&good), std::borrow::Cow::Borrowed(_)));
        // The comment says 6 bytes and holds 12 (rroller/dahua #575's shape).
        let mut bad = good.clone();
        let com = bad.windows(2).position(|w| w == [0xff, 0xfe]).unwrap();
        bad[com + 2] = 0;
        bad[com + 3] = 6;
        assert!(!consistent(&bad));
        let fixed = repair_header(&bad).into_owned();
        assert!(consistent(&fixed));
        assert!(!fixed.windows(2).any(|w| w == [0xff, 0xfe]), "the comment went");
        assert_eq!(fixed.len(), good.len() - (2 + 2 + 10));
        // A quantisation table that lies is the image: left as it came.
        let mut table = good.clone();
        let dqt = table.windows(2).position(|w| w == [0xff, 0xdb]).unwrap();
        table[dqt + 3] = 0x10;
        assert_eq!(repair_header(&table).as_ref(), &table[..]);
    }

    #[test]
    fn repaired_keeps_what_needs_no_repair() {
        let good = bytes::Bytes::from(test_jpeg(b"x"));
        assert_eq!(repaired(good.clone()), good);
        let mut vto = test_jpeg(b"x");
        vto.extend_from_slice(b"dhavABCD");
        assert_eq!(repaired(bytes::Bytes::from(vto)), good);
    }
}
