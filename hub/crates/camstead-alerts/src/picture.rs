//! Pictures in alerts (`contracts/push.md` → Pictures). A push is too small
//! for a camera picture (a 128×72 JPEG of a real frame is already 1.5 KB),
//! so the hub seals the event's snapshot with a fresh key and leaves it with
//! its helper for an hour. The key and the picture's id travel only inside
//! the push, which is end-to-end encrypted to each phone: the helper holds
//! bytes it can't read.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::push::PushError;

/// How long a helper keeps a picture.
pub const TTL_SECS: i64 = 3600;

/// The largest sealed picture a helper takes (a sub-stream snapshot is
/// 40–80 KB).
pub const MAX_SEALED: usize = 256 * 1024;

const AAD: &str = "camstead-picture-v1:";

/// Where a picture is and how to open it: in the push plaintext.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// 16 random bytes, base64url: names it at the helper.
    pub id: String,
    /// 32 random bytes, base64url: never leaves the push.
    pub key: String,
}

impl Picture {
    pub fn new() -> Result<Self, PushError> {
        let rng = SystemRandom::new();
        let (mut id, mut key) = ([0u8; 16], [0u8; 32]);
        rng.fill(&mut id).map_err(|_| PushError::Crypto("rng"))?;
        rng.fill(&mut key).map_err(|_| PushError::Crypto("rng"))?;
        Ok(Self {
            id: URL_SAFE_NO_PAD.encode(id),
            key: URL_SAFE_NO_PAD.encode(key),
        })
    }

    /// `nonce(12) || ChaCha20-Poly1305(key, nonce, jpeg)`, bound to the id.
    pub fn seal(&self, jpeg: &[u8]) -> Result<Vec<u8>, PushError> {
        let key = self.aead()?;
        let mut nonce = [0u8; 12];
        SystemRandom::new().fill(&mut nonce).map_err(|_| PushError::Crypto("rng"))?;
        let mut buf = jpeg.to_vec();
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), self.aad(), &mut buf)
            .map_err(|_| PushError::Crypto("seal"))?;
        let mut out = Vec::with_capacity(12 + buf.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&buf);
        Ok(out)
    }

    /// As the phone opens it (tests, tools).
    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, PushError> {
        if sealed.len() < 12 + 16 {
            return Err(PushError::Ciphertext);
        }
        let (nonce, ct) = sealed.split_at(12);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| PushError::Ciphertext)?;
        let mut buf = ct.to_vec();
        let plain = self
            .aead()?
            .open_in_place(nonce, self.aad(), &mut buf)
            .map_err(|_| PushError::Ciphertext)?;
        Ok(plain.to_vec())
    }

    fn aead(&self) -> Result<LessSafeKey, PushError> {
        let key = URL_SAFE_NO_PAD
            .decode(&self.key)
            .ok()
            .filter(|k| k.len() == 32)
            .ok_or(PushError::Ciphertext)?;
        Ok(LessSafeKey::new(
            UnboundKey::new(&CHACHA20_POLY1305, &key).map_err(|_| PushError::Crypto("key"))?,
        ))
    }

    fn aad(&self) -> Aad<Vec<u8>> {
        Aad::from(format!("{AAD}{}", self.id).into_bytes())
    }
}

/// A picture id as [`Picture::new`] makes them (helpers refuse others).
pub fn valid_id(id: &str) -> bool {
    id.len() == 22 && URL_SAFE_NO_PAD.decode(id).is_ok_and(|b| b.len() == 16)
}

/// What a hub signs to leave a picture at its helper (like a push, with the
/// id so a signature can't be moved to another one).
pub fn signing_input(timestamp: &str, id: &str, body: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("camstead-picture:{timestamp}:{id}:{}", hex::encode(Sha256::digest(body)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn a_sealed_picture_opens_only_with_its_key_and_id() {
        let p = Picture::new().unwrap();
        assert!(valid_id(&p.id));
        let sealed = p.seal(b"\xff\xd8 a jpeg").unwrap();
        assert_eq!(p.open(&sealed).unwrap(), b"\xff\xd8 a jpeg");
        let other = Picture::new().unwrap();
        assert!(other.open(&sealed).is_err(), "another key");
        let moved = Picture {
            id: other.id.clone(),
            key: p.key.clone(),
        };
        assert!(moved.open(&sealed).is_err(), "the id is bound in");
        assert_ne!(p.seal(b"x").unwrap(), p.seal(b"x").unwrap(), "a fresh nonce each time");
        assert!(p.open(&sealed[..20]).is_err());
        assert!(!valid_id("short") && !valid_id(&"A".repeat(22).replace('A', "!")));
    }

    /// The vector Dart and Swift check too.
    #[test]
    fn picture_fixture_opens() {
        let f: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/push/picture.json")).unwrap();
        let p: Picture = serde_json::from_value(f["picture"].clone()).unwrap();
        let sealed = URL_SAFE_NO_PAD.decode(f["sealed"].as_str().unwrap()).unwrap();
        let plain = URL_SAFE_NO_PAD.decode(f["plain"].as_str().unwrap()).unwrap();
        assert_eq!(p.open(&sealed).unwrap(), plain);
        assert_eq!(
            signing_input("1760259600", &p.id, b"{}"),
            f["signingInput"].as_str().unwrap(),
            "{}",
            f["signingInput"]
        );
    }
}
