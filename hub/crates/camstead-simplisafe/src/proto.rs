//! Protocol Buffers' wire format, as much as LiveKit's signalling needs
//! ([`crate::livekit`]): varints, strings, nested messages. Written from
//! Google's encoding documentation; the fields are LiveKit's
//! (`livekit_rtc.proto`, Apache-2.0).

#[derive(Debug, Default, Clone)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    fn varint(&mut self, mut v: u64) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                self.0.push(b);
                return;
            }
            self.0.push(b | 0x80);
        }
    }

    fn tag(&mut self, field: u32, wire: u8) {
        self.varint((u64::from(field) << 3) | u64::from(wire));
    }

    pub fn uint(&mut self, field: u32, v: u64) -> &mut Self {
        self.tag(field, 0);
        self.varint(v);
        self
    }

    pub fn int64(&mut self, field: u32, v: i64) -> &mut Self {
        self.uint(field, v as u64)
    }

    pub fn bool(&mut self, field: u32, v: bool) -> &mut Self {
        self.uint(field, u64::from(v))
    }

    pub fn bytes(&mut self, field: u32, b: &[u8]) -> &mut Self {
        self.tag(field, 2);
        self.varint(b.len() as u64);
        self.0.extend_from_slice(b);
        self
    }

    pub fn string(&mut self, field: u32, s: &str) -> &mut Self {
        self.bytes(field, s.as_bytes())
    }

    pub fn message(&mut self, field: u32, m: &Writer) -> &mut Self {
        self.bytes(field, &m.0)
    }

    pub fn finish(&self) -> Vec<u8> {
        self.0.clone()
    }
}

/// One field read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed64(u64),
    Fixed32(u32),
}

impl<'a> Value<'a> {
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Varint(v) | Value::Fixed64(v) => Some(*v),
            Value::Fixed32(v) => Some(u64::from(*v)),
            Value::Bytes(_) => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&'a [u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&'a str> {
        std::str::from_utf8(self.as_bytes()?).ok()
    }
}

fn read_varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at)?;
        *at += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Every field of a message, in order; `None` if it doesn't read.
pub fn fields(b: &[u8]) -> Option<Vec<(u32, Value<'_>)>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let key = read_varint(b, &mut at)?;
        let field = u32::try_from(key >> 3).ok()?;
        let v = match key & 7 {
            0 => Value::Varint(read_varint(b, &mut at)?),
            1 => {
                let s = b.get(at..at + 8)?;
                at += 8;
                Value::Fixed64(u64::from_le_bytes(s.try_into().ok()?))
            }
            2 => {
                let len = usize::try_from(read_varint(b, &mut at)?).ok()?;
                let end = at.checked_add(len)?;
                let s = b.get(at..end)?;
                at = end;
                Value::Bytes(s)
            }
            5 => {
                let s = b.get(at..at + 4)?;
                at += 4;
                Value::Fixed32(u32::from_le_bytes(s.try_into().ok()?))
            }
            _ => return None,
        };
        out.push((field, v));
    }
    Some(out)
}

/// The first value of `field`.
pub fn get<'a>(fs: &[(u32, Value<'a>)], field: u32) -> Option<Value<'a>> {
    fs.iter().find(|(f, _)| *f == field).map(|(_, v)| v.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut inner = Writer::new();
        inner.string(1, "answer").string(2, "v=0").uint(3, 7);
        let mut w = Writer::new();
        w.message(2, &inner).int64(14, -1).bool(6, true).uint(11, 300);
        let fs = fields(&w.0).unwrap();
        let sd = fields(get(&fs, 2).unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(get(&sd, 1).unwrap().as_str(), Some("answer"));
        assert_eq!(get(&sd, 3).unwrap().as_u64(), Some(7));
        assert_eq!(get(&fs, 14).unwrap().as_u64(), Some(u64::MAX));
        assert_eq!(get(&fs, 11).unwrap().as_u64(), Some(300));
        // 150 as Google's documentation writes it.
        let mut x = Writer::new();
        x.uint(1, 150);
        assert_eq!(x.0, [0x08, 0x96, 0x01]);
        assert!(fields(&[0x0a, 0x05, 1]).is_none(), "cut short");
    }
}
