//! Baichuan encryption: the XOR scheme used for login and the AES-128-CFB
//! scheme used after it.
//!
//! Ported from reolink_aio (MIT, see NOTICE): `baichuan/util.py`
//! (`encrypt_baichuan`, `decrypt_baichuan`, `md5_str_modern`) and
//! `baichuan/baichuan.py` (`_aes_encrypt`, `_aes_decrypt`, `_get_nonce`).

use aes::Aes128;
use aes::cipher::KeyIvInit;
use md5::{Digest, Md5};

const XML_KEY: [u8; 8] = [0x1F, 0x2D, 0x3C, 0x4B, 0x5A, 0x69, 0x78, 0xFF];
const AES_IV: [u8; 16] = *b"0123456789abcdef";

type CfbEnc = cfb_mode::Encryptor<Aes128>;
type CfbDec = cfb_mode::Decryptor<Aes128>;

/// The XOR "BC" scheme. It's its own inverse; `offset` is the channel id byte.
pub fn bc_xor(data: &[u8], offset: u8) -> Vec<u8> {
    data.iter()
        .enumerate()
        .map(|(i, b)| b ^ XML_KEY[(offset as usize + i) % XML_KEY.len()] ^ offset)
        .collect()
}

/// MD5 as upper-case hex, truncated to 31 characters (Baichuan's quirk).
pub fn md5_modern(s: &str) -> String {
    let digest = Md5::digest(s.as_bytes());
    let mut hex = hex::encode_upper(digest);
    hex.truncate(31);
    hex
}

/// The session AES key derived from the login nonce and the password.
#[derive(Clone)]
pub struct AesKey([u8; 16]);

impl AesKey {
    pub fn derive(nonce: &str, password: &str) -> Self {
        let hex = md5_modern(&format!("{nonce}-{password}"));
        let mut key = [0u8; 16];
        key.copy_from_slice(&hex.as_bytes()[..16]);
        AesKey(key)
    }

    /// Encrypt one field (extension or body). Every field starts a fresh CFB
    /// stream from the fixed IV.
    pub fn encrypt(&self, plain: &[u8]) -> Vec<u8> {
        let mut buf = plain.to_vec();
        CfbEnc::new(&self.0.into(), &AES_IV.into()).encrypt(&mut buf);
        buf
    }

    pub fn decrypt(&self, cipher: &[u8]) -> Vec<u8> {
        let mut buf = cipher.to_vec();
        CfbDec::new(&self.0.into(), &AES_IV.into()).decrypt(&mut buf);
        buf
    }
}

impl std::fmt::Debug for AesKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AesKey(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bc_xor_round_trips_and_matches_reference() {
        let xml = b"<?xml version=\"1.0\" encoding=\"UTF-8\" ?>";
        let enc = bc_xor(xml, 250);
        assert_ne!(enc.as_slice(), xml.as_slice());
        assert_eq!(bc_xor(&enc, 250), xml);
        // First byte by hand: '<' (0x3C) ^ XML_KEY[(250 + 0) % 8 = 2] (0x3C) ^ 250 (0xFA) = 0xFA.
        assert_eq!(enc[0], 0xFA);
    }

    #[test]
    fn md5_modern_is_upper_hex_31_chars() {
        // md5("admin") = 21232f297a57a5a743894a0e4a801fc3
        assert_eq!(md5_modern("admin"), "21232F297A57A5A743894A0E4A801FC");
    }

    #[test]
    fn aes_round_trips_any_length() {
        let key = AesKey::derive("0-AhnEZyUg6eKrJFIWgXPF", "secret");
        for len in [0usize, 1, 15, 16, 17, 100] {
            let plain: Vec<u8> = (0..len).map(|i| i as u8).collect();
            assert_eq!(key.decrypt(&key.encrypt(&plain)), plain, "len {len}");
        }
    }

    #[test]
    fn aes_key_is_first_16_hex_chars() {
        let key = AesKey::derive("nonce", "pw");
        let expect = &md5_modern("nonce-pw")[..16];
        assert_eq!(&key.0, expect.as_bytes());
    }
}
