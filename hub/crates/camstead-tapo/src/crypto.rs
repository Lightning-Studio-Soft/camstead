//! The hashes and ciphers of Tapo's local API and stream. The cloud password
//! itself is never sent: the camera keeps a hash of it (MD5, or SHA-256 on
//! newer firmware, both as upper-case hex) and both sides prove they have it.
//!
//! - The stream (TCP 8800): HTTP Digest with the hash as the password, then
//!   AES-128-CBC per part, key MD5(nonce ":" hash), IV MD5(user ":" nonce)
//!   (go2rtc `pkg/tapo`, pytapo `media_stream`; MIT).
//! - The local API's secure login (`encrypt_type` 3): the camera's
//!   `device_confirm` shows it knows the hash before the hub sends anything
//!   made from it; then `digest_passwd`, and AES-128-CBC with keys from both
//!   nonces for every request, each tagged (pytapo; MIT).

use aes::Aes128;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
use md5::Md5;
use sha2::{Digest, Sha256};

/// Which hash of the cloud password a camera keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hash {
    Md5,
    Sha256,
}

impl Hash {
    pub fn as_str(self) -> &'static str {
        match self {
            Hash::Md5 => "md5",
            Hash::Sha256 => "sha256",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "md5" => Some(Hash::Md5),
            "sha256" => Some(Hash::Sha256),
            _ => None,
        }
    }

    /// The password as the camera keeps it: upper-case hex.
    pub fn of(self, password: &str) -> String {
        match self {
            Hash::Md5 => md5_upper(password.as_bytes()),
            Hash::Sha256 => sha256_upper(password.as_bytes()),
        }
    }
}

pub fn md5_hex(data: &[u8]) -> String {
    hex::encode(Md5::digest(data))
}

pub fn md5_upper(data: &[u8]) -> String {
    md5_hex(data).to_ascii_uppercase()
}

pub fn sha256_upper(data: &[u8]) -> String {
    hex::encode_upper(Sha256::digest(data))
}

fn md5(data: &[u8]) -> [u8; 16] {
    Md5::digest(data).into()
}

type Encryptor = cbc::Encryptor<Aes128>;
type Decryptor = cbc::Decryptor<Aes128>;

/// AES-128-CBC with PKCS#7 padding and the same IV for every message.
#[derive(Clone)]
pub struct Cbc {
    key: [u8; 16],
    iv: [u8; 16],
}

impl std::fmt::Debug for Cbc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cbc(<redacted>)")
    }
}

impl Cbc {
    pub fn new(key: [u8; 16], iv: [u8; 16]) -> Self {
        Self { key, iv }
    }

    /// The stream's cipher from its key exchange (`username`, `nonce`) and
    /// the password's hash (go2rtc, pytapo).
    pub fn stream(username: &str, nonce: &str, hashed_password: &str) -> Self {
        Self {
            key: md5(format!("{nonce}:{hashed_password}").as_bytes()),
            iv: md5(format!("{username}:{nonce}").as_bytes()),
        }
    }

    pub fn encrypt(&self, plain: &[u8]) -> Vec<u8> {
        Encryptor::new(&self.key.into(), &self.iv.into()).encrypt_padded_vec::<Pkcs7>(plain)
    }

    /// `None` when the padding is wrong: the wrong key (a wrong password),
    /// or a damaged message.
    pub fn decrypt(&self, data: &[u8]) -> Option<Vec<u8>> {
        if data.is_empty() || !data.len().is_multiple_of(16) {
            return None;
        }
        Decryptor::new(&self.key.into(), &self.iv.into())
            .decrypt_padded_vec::<Pkcs7>(data)
            .ok()
    }
}

/// The secure login's sums (`encrypt_type` 3, pytapo's `_refreshStok`).
pub mod secure {
    use super::*;

    /// What the camera answers to the first login step when it knows
    /// `hashed` (the password's hash for its `Hash`).
    pub fn device_confirm(cnonce: &str, nonce: &str, hashed: &str) -> String {
        format!("{}{nonce}{cnonce}", sha256_upper(format!("{cnonce}{hashed}{nonce}").as_bytes()))
    }

    /// Which hash the camera keeps, from its `device_confirm` (`None`: the
    /// password is wrong).
    pub fn which_hash(cnonce: &str, nonce: &str, confirm: &str, password: &str) -> Option<Hash> {
        [Hash::Sha256, Hash::Md5]
            .into_iter()
            .find(|h| device_confirm(cnonce, nonce, &h.of(password)) == confirm)
    }

    /// The second step's proof.
    pub fn digest_passwd(hashed: &str, cnonce: &str, nonce: &str) -> String {
        format!("{}{cnonce}{nonce}", sha256_upper(format!("{hashed}{cnonce}{nonce}").as_bytes()))
    }

    /// The session's key (`lsk`) or IV (`ivb`).
    pub fn token(kind: &str, cnonce: &str, nonce: &str, hashed: &str) -> [u8; 16] {
        let inner = sha256_upper(format!("{cnonce}{hashed}{nonce}").as_bytes());
        let full = Sha256::digest(format!("{kind}{cnonce}{nonce}{inner}").as_bytes());
        let mut out = [0u8; 16];
        out.copy_from_slice(&full[..16]);
        out
    }

    /// The `Tapo_tag` header of a request: its body and sequence number,
    /// signed with the hash and the client's nonce.
    pub fn tag(hashed: &str, cnonce: &str, body: &str, seq: i64) -> String {
        let first = sha256_upper(format!("{hashed}{cnonce}").as_bytes());
        sha256_upper(format!("{first}{body}{seq}").as_bytes())
    }
}

/// A random hex nonce of `bytes` bytes, upper case.
pub fn nonce(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::fill(&mut b[..]);
    hex::encode_upper(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_upper_case_hex() {
        assert_eq!(Hash::Md5.of("password"), "5F4DCC3B5AA765D61D8327DEB882CF99");
        assert_eq!(
            Hash::Sha256.of("password"),
            "5E884898DA28047151D0E56F8DC6292773603D0D6AABBDD62A11EF721D1542D8"
        );
        assert_eq!(Hash::parse(Hash::Sha256.as_str()), Some(Hash::Sha256));
    }

    #[test]
    fn the_stream_cipher_round_trips_and_a_wrong_key_fails() {
        let c = Cbc::stream("admin", "0123ABCD", &Hash::Md5.of("cloud"));
        let plain = vec![0x47u8; 188 * 3];
        let sealed = c.encrypt(&plain);
        assert_eq!(sealed.len(), 188 * 3 + 12);
        assert_eq!(c.decrypt(&sealed).as_deref(), Some(&plain[..]));
        let wrong = Cbc::stream("admin", "0123ABCD", &Hash::Md5.of("not it"));
        assert_ne!(wrong.decrypt(&sealed).as_deref(), Some(&plain[..]));
        assert_eq!(c.decrypt(&[1, 2, 3]), None);
    }

    #[test]
    fn the_secure_login_tells_the_hash_and_a_wrong_password() {
        let (cnonce, nonce) = ("A1B2C3D4E5F60718", "99887766554433221100");
        let confirm = secure::device_confirm(cnonce, nonce, &Hash::Sha256.of("right one"));
        assert_eq!(secure::which_hash(cnonce, nonce, &confirm, "right one"), Some(Hash::Sha256));
        assert_eq!(secure::which_hash(cnonce, nonce, &confirm, "wrong one"), None);
        let md5 = secure::device_confirm(cnonce, nonce, &Hash::Md5.of("right one"));
        assert_eq!(secure::which_hash(cnonce, nonce, &md5, "right one"), Some(Hash::Md5));
        assert!(confirm.ends_with(&format!("{nonce}{cnonce}")));
        assert_ne!(secure::token("lsk", cnonce, nonce, "H"), secure::token("ivb", cnonce, nonce, "H"));
        assert_eq!(secure::tag("H", cnonce, "{}", 1).len(), 64);
    }
}
