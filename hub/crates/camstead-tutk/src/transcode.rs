//! TUTK's "TransCode": the fixed obfuscation every IOTC datagram goes
//! through on the wire (ported from go2rtc's `pkg/tutk/crypto.go`, MIT).
//! It isn't encryption: the key is a constant string, so anyone on the
//! network can undo it. The DTLS session inside is what keeps a stream
//! private.
//!
//! Each 16-byte block: four little-endian words rotated, the bytes
//! shuffled by a fixed permutation, XORed with the constant, rotated again.
//! A tail shorter than 16 bytes is shuffled (2, 4 and 8 bytes have their
//! own permutations) and XORed.
//!
//! - [`encode`] / [`decode`]: a whole datagram, as the older sessions send
//!   it (go2rtc's `TransCodePartial`, `ReverseTransCodePartial`).
//! - [`encode_blob`] / [`decode_blob`]: the IOTC packets of the DTLS
//!   cameras (`TransCodeBlob`): the 16-byte header, then either the rest
//!   (from offset 16), or only its next 48 bytes when the header's byte 3
//!   has bit 0 set.

/// The constant TransCode XORs with (go2rtc: "I'd like to say hello to
/// Charlie").
const KEY: &[u8; 32] = b"Charlie is the designer of P2P!!";

/// The permutation of a 16-byte block (its own inverse).
const P16: [usize; 16] = [11, 9, 8, 15, 13, 10, 12, 14, 2, 1, 5, 0, 6, 4, 7, 3];
const P8: [usize; 8] = [7, 4, 3, 2, 1, 6, 5, 0];
const P4: [usize; 4] = [2, 3, 0, 1];
const P2: [usize; 2] = [1, 0];

/// `dst[k] = src[P[k]]` for the lengths with a permutation, else a copy.
fn shuffle(dst: &mut [u8], src: &[u8]) {
    let n = src.len();
    let table: &[usize] = match n {
        2 => &P2,
        4 => &P4,
        8 => &P8,
        16 => &P16,
        _ => {
            dst[..n].copy_from_slice(src);
            return;
        }
    };
    for (k, &i) in table.iter().enumerate() {
        dst[k] = src[i];
    }
}

fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Undoes TransCode on a whole message.
pub fn decode(src: &[u8]) -> Vec<u8> {
    let mut dst = vec![0u8; src.len()];
    let mut tmp = [0u8; 16];
    let blocks = src.len() / 16;
    for b in 0..blocks {
        let s = &src[b * 16..b * 16 + 16];
        let d = &mut dst[b * 16..b * 16 + 16];
        for i in (0..16).step_by(4) {
            tmp[i..i + 4].copy_from_slice(&word(s, i).rotate_left(i as u32 + 3).to_le_bytes());
        }
        shuffle(d, &tmp);
        for i in 0..16 {
            tmp[i] = d[i] ^ KEY[i];
        }
        for i in (0..16).step_by(4) {
            d[i..i + 4].copy_from_slice(&word(&tmp, i).rotate_left(i as u32 + 1).to_le_bytes());
        }
    }
    let rest = &src[blocks * 16..];
    let n = rest.len();
    let mut t = [0u8; 16];
    shuffle(&mut t, rest);
    for i in 0..n {
        dst[blocks * 16 + i] = t[i] ^ KEY[i];
    }
    dst
}

/// TransCode on a whole message.
pub fn encode(src: &[u8]) -> Vec<u8> {
    let mut dst = vec![0u8; src.len()];
    let mut tmp = [0u8; 16];
    let mut mixed = [0u8; 16];
    let blocks = src.len() / 16;
    for b in 0..blocks {
        let s = &src[b * 16..b * 16 + 16];
        for i in (0..16).step_by(4) {
            tmp[i..i + 4].copy_from_slice(&word(s, i).rotate_right(i as u32 + 1).to_le_bytes());
        }
        for i in 0..16 {
            mixed[i] = tmp[i] ^ KEY[i];
        }
        shuffle(&mut tmp, &mixed);
        let d = &mut dst[b * 16..b * 16 + 16];
        for i in (0..16).step_by(4) {
            d[i..i + 4].copy_from_slice(&word(&tmp, i).rotate_right(i as u32 + 3).to_le_bytes());
        }
    }
    let rest = &src[blocks * 16..];
    let n = rest.len();
    let mut t = [0u8; 16];
    for i in 0..n {
        t[i] = rest[i] ^ KEY[i];
    }
    shuffle(&mut dst[blocks * 16..], &t[..n]);
    dst
}

/// How much after the 16-byte header a blob's TransCode covers: all of it,
/// or 48 bytes when the (plain) header's byte 3 has bit 0 set.
fn covered(header_byte3: u8, rest: usize) -> usize {
    if header_byte3 & 1 != 0 { rest.min(48) } else { rest }
}

/// TransCode on an IOTC packet of the DTLS cameras.
pub fn encode_blob(src: &[u8]) -> Vec<u8> {
    if src.len() < 16 {
        return encode(src);
    }
    let mut dst = src.to_vec();
    dst[..16].copy_from_slice(&encode(&src[..16]));
    let n = covered(src[3], src.len() - 16);
    if n > 0 {
        dst[16..16 + n].copy_from_slice(&encode(&src[16..16 + n]));
    }
    dst
}

/// Undoes TransCode on an IOTC packet of the DTLS cameras.
pub fn decode_blob(src: &[u8]) -> Vec<u8> {
    if src.len() < 16 {
        return decode(src);
    }
    let mut dst = src.to_vec();
    dst[..16].copy_from_slice(&decode(&src[..16]));
    let n = covered(dst[3], src.len() - 16);
    if n > 0 {
        dst[16..16 + n].copy_from_slice(&decode(&src[16..16 + n]));
    }
    dst
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The inputs `docs/qa/2026-10-23-tutk/interop`'s `vectors` command
    /// fed go2rtc's own functions: byte `i` is `i * 7 + 3`.
    fn input(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + 3) as u8).collect()
    }

    #[test]
    fn the_permutations_undo_themselves() {
        for table in [&P16[..], &P8[..], &P4[..], &P2[..]] {
            for (k, &i) in table.iter().enumerate() {
                assert_eq!(table[i], k);
            }
        }
    }

    #[test]
    fn round_trips_at_every_length() {
        for n in 0..200 {
            let m = input(n);
            assert_eq!(decode(&encode(&m)), m, "{n}");
            assert_eq!(decode_blob(&encode_blob(&m)), m, "{n}");
            let mut partial = m.clone();
            if n > 3 {
                partial[3] |= 1;
                assert_eq!(decode_blob(&encode_blob(&partial)), partial, "{n} partial");
            }
        }
    }

    #[test]
    fn a_partial_blob_leaves_its_tail_plain() {
        let mut m = input(100);
        m[3] = 0x0b;
        let e = encode_blob(&m);
        assert_eq!(&e[64..], &m[64..]);
        assert_ne!(&e[16..64], &m[16..64]);
        m[3] = 0x0a;
        assert_ne!(&encode_blob(&m)[64..], &m[64..]);
    }

    // go2rtc's TransCodePartial and TransCodeBlob on `input(n)` (from the
    // interop tool, `vectors`).
    include!("../tests/vectors/transcode.rs");

    #[test]
    fn matches_go2rtc() {
        for (n, want) in PARTIAL {
            assert_eq!(hex::encode(encode(&input(*n))), *want, "TransCodePartial({n})");
            assert_eq!(decode(&hex::decode(want).unwrap()), input(*n), "ReverseTransCodePartial({n})");
        }
        for (n, byte3, want) in BLOB {
            let mut m = input(*n);
            m[3] = *byte3;
            assert_eq!(hex::encode(encode_blob(&m)), *want, "TransCodeBlob({n}, {byte3:#x})");
            assert_eq!(decode_blob(&hex::decode(want).unwrap()), m, "ReverseTransCodeBlob({n})");
        }
    }
}
