//! Checks a hub's frames before they go anywhere: base64 JPEGs, at most
//! [`MAX_FRAMES`], [`MAX_FRAME_BYTES`] each, the long edge at most
//! [`MAX_FRAME_EDGE`] (so one frame costs at most
//! ⌈1280/28⌉ × ⌈720/28⌉ = 1,196 visual tokens at 16:9).

use base64::Engine;
use camstead_domain::ai::{MAX_FRAME_BYTES, MAX_FRAME_EDGE, MAX_FRAMES};

/// Width and height from a JPEG's start-of-frame marker.
pub fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if len < 2 {
            return None;
        }
        let sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if sof {
            if i + 9 > b.len() {
                return None;
            }
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return (w > 0 && h > 0).then_some((w, h));
        }
        i += 2 + len;
    }
    None
}

/// The decoded frames, or why they're refused.
pub fn decode(frames: &[String]) -> Result<Vec<Vec<u8>>, &'static str> {
    if frames.is_empty() || frames.len() > MAX_FRAMES {
        return Err("Send 1 to 3 frames");
    }
    frames
        .iter()
        .map(|f| {
            if f.len() > MAX_FRAME_BYTES * 4 / 3 + 4 {
                return Err("A frame is too large");
            }
            let b = base64::engine::general_purpose::STANDARD
                .decode(f.trim())
                .map_err(|_| "A frame isn't base64")?;
            if b.len() > MAX_FRAME_BYTES {
                return Err("A frame is too large");
            }
            let (w, h) = jpeg_size(&b).ok_or("A frame isn't a JPEG")?;
            if w.max(h) > MAX_FRAME_EDGE {
                return Err("A frame is too large");
            }
            Ok(b)
        })
        .collect()
}

/// Visual tokens one frame costs: ⌈w/28⌉ × ⌈h/28⌉ (the vision docs).
pub fn visual_tokens(w: u32, h: u32) -> u32 {
    w.div_ceil(28) * h.div_ceil(28)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tiny JPEG header with a baseline SOF of the given size (enough
    /// for the checks; the fake API never decodes it).
    pub fn jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x4A, 0x46];
        b.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&[0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
        b
    }

    fn b64(b: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(b)
    }

    #[test]
    fn reads_the_size() {
        assert_eq!(jpeg_size(&jpeg(640, 360)), Some((640, 360)));
        assert_eq!(jpeg_size(b"not a jpeg"), None);
    }

    #[test]
    fn refuses_what_costs_too_much() {
        assert!(decode(&[]).is_err());
        assert!(decode(&vec![b64(&jpeg(640, 360)); 4]).is_err());
        assert!(decode(&[b64(&jpeg(1920, 1080))]).is_err());
        assert!(decode(&[b64(b"plain text")]).is_err());
        assert!(decode(&["!!".into()]).is_err());
        assert_eq!(decode(&vec![b64(&jpeg(640, 360)); 3]).unwrap().len(), 3);
    }

    #[test]
    fn visual_token_formula() {
        assert_eq!(visual_tokens(640, 360), 23 * 13);
        assert_eq!(visual_tokens(1280, 720), 46 * 26);
    }
}
