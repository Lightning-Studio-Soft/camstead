//! The "Sofia hash" a DVRIP login sends instead of the password: MD5 of
//! the password, each pair of bytes summed and taken modulo 62 into
//! `0-9A-Za-z`, eight characters. Ported from python-dvr's `sofia_hash`
//! (OpenIPC, MIT License, see `NOTICE`); go2rtc's `SofiaHash` is the same.
//!
//! It isn't a secret: eight characters of a fast hash, sent in the clear.
//! It's treated like the password anyway (never logged).

use md5::{Digest, Md5};

const CHARS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

pub fn hash(password: &str) -> String {
    let md5 = Md5::digest(password.as_bytes());
    md5.as_chunks::<2>()
        .0
        .iter()
        .map(|[a, b]| char::from(CHARS[(usize::from(*a) + usize::from(*b)) % 62]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hashes() {
        // Python-dvr's sofia_hash gives the same (computed 2026-10-19); the
        // empty password's is the one Xiongmai's factory login sends.
        assert_eq!(hash(""), "tlJwpbo6");
        assert_eq!(hash("tluafed"), "OxhlwSG8");
        assert_eq!(hash("admin"), "6QNMIQGe");
        assert_eq!(hash("123456"), "nTBCS19C");
        assert_eq!(hash("pässwörd"), "QhKmIY1m", "UTF-8 bytes");
    }
}
