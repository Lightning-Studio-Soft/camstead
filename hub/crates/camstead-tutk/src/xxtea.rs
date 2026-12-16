//! XXTEA as TUTK devices use it (ported from go2rtc's `pkg/tutk/crypto.go`,
//! MIT): Wyze's challenge and response after the AV login (K10001 and
//! K10002), and the older Xiaofang login.
//!
//! - [`decrypt16`]: go2rtc's `XXTEADecrypt`, one 16-byte block.
//! - [`decrypt`]: go2rtc's `XXTEADecryptVar`, the standard variable-length
//!   XXTEA decryption (at least 8 bytes, a 16-byte key).

const DELTA: u32 = 0x9e37_79b9;

fn words(b: &[u8]) -> Vec<u32> {
    b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

/// One 16-byte block decrypted with a 16-byte key (go2rtc's
/// `XXTEADecrypt`).
pub fn decrypt16(block: &[u8; 16], key: &[u8; 16]) -> [u8; 16] {
    let mut w: [u32; 4] = words(block).try_into().expect("4 words");
    let k: [u32; 4] = words(key).try_into().expect("4 words");
    let mut rounds = 52 / 4 + 6;
    let mut sum = (rounds as u32).wrapping_mul(DELTA);
    while rounds > 0 {
        let mut w0 = w[0];
        let i2 = ((sum >> 2) & 3) as usize;
        for i in (0..4usize).rev() {
            let wi = w[(i + 3) & 3];
            let ki = k[i ^ i2];
            let t1 = (w0 ^ sum).wrapping_add(wi ^ ki);
            let t2 = (wi >> 5) ^ (w0 << 2);
            let t3 = (w0 >> 3) ^ (wi << 4);
            w[i] = w[i].wrapping_sub(t1 ^ t2.wrapping_add(t3));
            w0 = w[i];
        }
        sum = sum.wrapping_sub(DELTA);
        rounds -= 1;
    }
    let mut out = [0u8; 16];
    for (i, x) in w.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_le_bytes());
    }
    out
}

fn mx(sum: u32, y: u32, z: u32, p: usize, e: u32, k: &[u32; 4]) -> u32 {
    ((z >> 5 ^ y << 2).wrapping_add(y >> 3 ^ z << 4)) ^ ((sum ^ y).wrapping_add(k[(p & 3) ^ e as usize] ^ z))
}

/// XXTEA decryption of `data` (at least 8 bytes; a tail that isn't a whole
/// word is left zero, as go2rtc does) with the first 16 bytes of `key`.
/// `None` for shorter input.
pub fn decrypt(data: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 8 || key.len() < 16 {
        return None;
    }
    let k: [u32; 4] = words(&key[..16]).try_into().expect("4 words");
    let n = (data.len() / 4).max(2);
    let mut v = vec![0u32; n];
    for (i, w) in words(&data[..data.len() / 4 * 4]).into_iter().enumerate() {
        v[i] = w;
    }
    let mut rounds = 6 + 52 / n;
    let mut sum = (rounds as u32).wrapping_mul(DELTA);
    let mut y = v[0];
    while rounds > 0 {
        let e = (sum >> 2) & 3;
        for p in (1..n).rev() {
            let z = v[p - 1];
            v[p] = v[p].wrapping_sub(mx(sum, y, z, p, e, &k));
            y = v[p];
        }
        let z = v[n - 1];
        v[0] = v[0].wrapping_sub(mx(sum, y, z, 0, e, &k));
        y = v[0];
        sum = sum.wrapping_sub(DELTA);
        rounds -= 1;
    }
    let mut out = Vec::with_capacity(n * 4);
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(data.len());
    Some(out)
}

/// XXTEA encryption (the inverse of [`decrypt`], for the fakes' cameras
/// and the tests).
pub fn encrypt(data: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 8 || key.len() < 16 || !data.len().is_multiple_of(4) {
        return None;
    }
    let k: [u32; 4] = words(&key[..16]).try_into().expect("4 words");
    let mut v = words(data);
    let n = v.len();
    let mut rounds = 6 + 52 / n;
    let mut sum = 0u32;
    let mut z = v[n - 1];
    while rounds > 0 {
        sum = sum.wrapping_add(DELTA);
        let e = (sum >> 2) & 3;
        for p in 0..n - 1 {
            let y = v[p + 1];
            v[p] = v[p].wrapping_add(mx(sum, y, z, p, e, &k));
            z = v[p];
        }
        let y = v[0];
        v[n - 1] = v[n - 1].wrapping_add(mx(sum, y, z, n - 1, e, &k));
        z = v[n - 1];
        rounds -= 1;
    }
    let mut out = Vec::with_capacity(n * 4);
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("../tests/vectors/xxtea.rs");

    #[test]
    fn go2rtcs_own_test_vector() {
        // pkg/tutk/crypto_test.go
        let (data, key, want) = FIXED16;
        let got = decrypt16(data.as_bytes().try_into().unwrap(), key.as_bytes().try_into().unwrap());
        assert_eq!(hex::encode(got), want);
        assert_eq!(want, "c4a62ca1106417a5da02e162a5f06271");
    }

    #[test]
    fn variable_length_matches_go2rtc_and_round_trips() {
        for (data, key, want) in VAR {
            let d = hex::decode(data).unwrap();
            let got = decrypt(&d, key.as_bytes()).unwrap();
            assert_eq!(hex::encode(&got), *want, "{data} / {key}");
            assert_eq!(encrypt(&got, key.as_bytes()).unwrap(), d);
        }
        assert_eq!(decrypt(&[0; 7], b"FFFFFFFFFFFFFFFF"), None);
        assert_eq!(decrypt(&[0; 16], b"short"), None);
    }

    #[test]
    fn the_16_byte_forms_agree() {
        // XXTEADecrypt is XXTEA on four words: the same as the variable form.
        let block = *b"WERhJxb87WF3zgPa";
        let key = *b"GAgDiwVPg2E4GMke";
        assert_eq!(decrypt16(&block, &key).to_vec(), decrypt(&block, &key).unwrap());
    }
}
