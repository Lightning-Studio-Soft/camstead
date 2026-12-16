//! TLV8, HAP's type-length-value encoding: a type byte, a length byte, up
//! to 255 bytes of value. A longer value goes as consecutive fragments of
//! the same type (each but the last 255 bytes long); two items of the same
//! type in a row are told apart by a separator (type `0xff`, length 0).
//! Integers are little-endian.
//!
//! Decoding joins a fragment to the one before only when that one was 255
//! bytes long: some accessories list items of one type back to back with
//! no separator (HAP-python's supported video sizes), and those stay
//! separate.

use thiserror::Error;

/// The separator between two items of the same type.
pub const SEPARATOR: u8 = 0xff;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("malformed TLV8: {0}")]
pub struct TlvError(pub &'static str);

/// Decoded items, in their order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tlv {
    items: Vec<(u8, Vec<u8>)>,
}

impl Tlv {
    pub fn decode(data: &[u8]) -> Result<Self, TlvError> {
        let mut items: Vec<(u8, Vec<u8>)> = Vec::new();
        let mut last_full = false;
        let mut i = 0;
        while i < data.len() {
            if i + 2 > data.len() {
                return Err(TlvError("a type without its length"));
            }
            let (t, len) = (data[i], usize::from(data[i + 1]));
            i += 2;
            let value = data.get(i..i + len).ok_or(TlvError("a value past the end"))?;
            i += len;
            match items.last_mut() {
                Some((lt, lv)) if *lt == t && last_full => lv.extend_from_slice(value),
                _ => items.push((t, value.to_vec())),
            }
            last_full = len == 255;
        }
        items.retain(|(t, _)| *t != SEPARATOR);
        Ok(Self { items })
    }

    /// The first value of type `t`.
    pub fn get(&self, t: u8) -> Option<&[u8]> {
        self.items.iter().find(|(k, _)| *k == t).map(|(_, v)| v.as_slice())
    }

    /// Every value of type `t`, in order.
    pub fn all(&self, t: u8) -> impl Iterator<Item = &[u8]> {
        self.items.iter().filter(move |(k, _)| *k == t).map(|(_, v)| v.as_slice())
    }

    pub fn items(&self) -> &[(u8, Vec<u8>)] {
        &self.items
    }

    /// `t` as an unsigned little-endian integer of 1 to 8 bytes.
    pub fn uint(&self, t: u8) -> Option<u64> {
        self.get(t).and_then(uint)
    }

    pub fn u8(&self, t: u8) -> Option<u8> {
        self.get(t).and_then(|v| v.first().copied())
    }

    /// A nested TLV8 value.
    pub fn nested(&self, t: u8) -> Option<Tlv> {
        self.get(t).and_then(|v| Tlv::decode(v).ok())
    }
}

/// An unsigned little-endian integer of 1 to 8 bytes.
pub fn uint(v: &[u8]) -> Option<u64> {
    if v.is_empty() || v.len() > 8 {
        return None;
    }
    Some(v.iter().rev().fold(0u64, |acc, b| (acc << 8) | u64::from(*b)))
}

/// Builds a TLV8 value item by item.
#[derive(Debug, Clone, Default)]
pub struct TlvBuf {
    out: Vec<u8>,
}

impl TlvBuf {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `value` as type `t`, in fragments when it's over 255 bytes.
    pub fn put(mut self, t: u8, value: &[u8]) -> Self {
        if value.is_empty() {
            self.out.extend_from_slice(&[t, 0]);
        }
        for chunk in value.chunks(255) {
            self.out.push(t);
            self.out.push(chunk.len() as u8);
            self.out.extend_from_slice(chunk);
        }
        self
    }

    pub fn u8(self, t: u8, v: u8) -> Self {
        self.put(t, &[v])
    }

    pub fn u16(self, t: u8, v: u16) -> Self {
        self.put(t, &v.to_le_bytes())
    }

    pub fn u32(self, t: u8, v: u32) -> Self {
        self.put(t, &v.to_le_bytes())
    }

    pub fn f32(self, t: u8, v: f32) -> Self {
        self.put(t, &v.to_le_bytes())
    }

    /// A separator, between two items of the same type.
    pub fn sep(mut self) -> Self {
        self.out.extend_from_slice(&[SEPARATOR, 0]);
        self
    }

    pub fn build(self) -> Vec<u8> {
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_with_fragments_and_separators() {
        let long = vec![7u8; 600];
        let b = TlvBuf::new()
            .u8(6, 1)
            .put(3, &long)
            .put(1, b"a")
            .sep()
            .put(1, b"b")
            .put(9, &[])
            .build();
        // 600 bytes: 255 + 255 + 90, each with its header.
        assert_eq!(b.len(), 3 + 606 + 3 + 2 + 3 + 2);
        let t = Tlv::decode(&b).unwrap();
        assert_eq!(t.u8(6), Some(1));
        assert_eq!(t.get(3).unwrap(), long.as_slice());
        assert_eq!(t.all(1).collect::<Vec<_>>(), vec![b"a".as_slice(), b"b".as_slice()]);
        assert_eq!(t.get(9), Some(&[][..]));
    }

    #[test]
    fn short_items_of_one_type_stay_apart_without_a_separator() {
        // HAP-python lists video sizes as type-3 items back to back.
        let b = TlvBuf::new().put(3, &[1, 2]).put(3, &[3, 4]).build();
        let t = Tlv::decode(&b).unwrap();
        assert_eq!(t.all(3).count(), 2);
    }

    #[test]
    fn integers_are_little_endian_of_any_width() {
        let b = TlvBuf::new().u16(1, 0x1234).u32(2, 0xdead_beef).put(3, &[0x1e, 0]).build();
        let t = Tlv::decode(&b).unwrap();
        assert_eq!(t.uint(1), Some(0x1234));
        assert_eq!(t.uint(2), Some(0xdead_beef));
        assert_eq!(t.uint(3), Some(30), "a frame rate sent in two bytes");
        assert_eq!(uint(&[]), None);
    }

    #[test]
    fn truncated_input_is_an_error() {
        assert!(Tlv::decode(&[1]).is_err());
        assert!(Tlv::decode(&[1, 5, 0, 0]).is_err());
        assert_eq!(Tlv::decode(&[]).unwrap().items().len(), 0);
    }
}
