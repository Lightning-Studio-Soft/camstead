//! "HL" messages, the commands Wyze's firmware takes inside the AV layer's
//! IOCtrl (go2rtc's `pkg/tutk/helpers.go`, MIT): `HL`, a version byte (5),
//! a reserved byte, the command id and the payload's length (both u16
//! little-endian), eight reserved bytes, then the payload.

pub const HEADER: usize = 16;
pub const VERSION: u8 = 5;

/// An HL message.
pub fn message(cmd: u16, payload: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; HEADER + payload.len()];
    b[..2].copy_from_slice(b"HL");
    b[2] = VERSION;
    b[4..6].copy_from_slice(&cmd.to_le_bytes());
    b[6..8].copy_from_slice(&(payload.len() as u16).to_le_bytes());
    b[HEADER..].copy_from_slice(payload);
    b
}

/// An HL message's command and payload (cut to its stated length when
/// longer bytes follow).
pub fn parse(data: &[u8]) -> Option<(u16, &[u8])> {
    if data.len() < HEADER || &data[..2] != b"HL" {
        return None;
    }
    let cmd = u16::from_le_bytes([data[4], data[5]]);
    let len = usize::from(u16::from_le_bytes([data[6], data[7]]));
    let end = (HEADER + len).min(data.len());
    Some((cmd, &data[HEADER..end]))
}

/// The first HL message at or after `offset` (go2rtc's `FindHL`).
pub fn find(data: &[u8], offset: usize) -> Option<&[u8]> {
    let mut i = offset;
    while i + HEADER <= data.len() {
        if &data[i..i + 2] == b"HL" {
            return Some(&data[i..]);
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_search() {
        let m = message(10000, br#"{"a":1}"#);
        assert_eq!(&m[..3], b"HL\x05");
        assert_eq!(parse(&m), Some((10000, &br#"{"a":1}"#[..])));
        let mut wrapped = vec![0u8; 40];
        wrapped.extend_from_slice(&m);
        assert_eq!(find(&wrapped, 32).and_then(parse), Some((10000, &br#"{"a":1}"#[..])));
        assert_eq!(find(&wrapped[..45], 32), None);
        assert_eq!(parse(b"XL\x05\0\0\0\0\0\0\0\0\0\0\0\0\0"), None);
    }
}
