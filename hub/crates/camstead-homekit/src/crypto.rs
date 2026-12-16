//! HAP's primitives, all from aws-lc-rs: HKDF-SHA512, ChaCha20-Poly1305
//! with HAP's nonces, Ed25519 long-term keys, X25519 session keys.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, PrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::hkdf::{HKDF_SHA512, KeyType, Salt};
use aws_lc_rs::signature::{self, ED25519, Ed25519KeyPair, KeyPair};

/// Fresh random bytes.
pub fn random(buf: &mut [u8]) {
    aws_lc_rs::rand::fill(buf).expect("the system's random source");
}

struct Len(usize);

impl KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

/// 32 bytes of HKDF-SHA512 (`salt`, `info` as HAP names them).
pub fn hkdf(key: &[u8], salt: &str, info: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    Salt::new(HKDF_SHA512, salt.as_bytes())
        .extract(key)
        .expand(&[info.as_bytes()], Len(32))
        .and_then(|okm| okm.fill(&mut out))
        .expect("32 bytes of HKDF-SHA512");
    out
}

/// A nonce of the pairing messages: four zero bytes, then the message's
/// 8-byte name (`PS-Msg05`).
pub fn named_nonce(name: &str) -> [u8; 12] {
    let mut n = [0u8; 12];
    let b = name.as_bytes();
    n[12 - b.len().min(8)..].copy_from_slice(&b[..b.len().min(8)]);
    n
}

/// A session frame's nonce: four zero bytes, the frame count little-endian.
pub fn counter_nonce(count: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&count.to_le_bytes());
    n
}

fn key(k: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, k).expect("a 32-byte key"))
}

/// ChaCha20-Poly1305: `plain` sealed with its tag appended.
pub fn seal(k: &[u8; 32], nonce: [u8; 12], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let mut out = plain.to_vec();
    key(k)
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(aad), &mut out)
        .expect("sealing never fails");
    out
}

/// Opens what [`seal`] made; `None` when the tag doesn't check out.
pub fn open(k: &[u8; 32], nonce: [u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let mut buf = sealed.to_vec();
    let plain = key(k)
        .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(aad), &mut buf)
        .ok()?
        .len();
    buf.truncate(plain);
    Some(buf)
}

/// An Ed25519 long-term key, from its 32-byte seed.
pub struct LongTermKey {
    pair: Ed25519KeyPair,
}

impl LongTermKey {
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self {
            pair: Ed25519KeyPair::from_seed_unchecked(seed).expect("any 32 bytes are a seed"),
        }
    }

    /// A new seed.
    pub fn new_seed() -> [u8; 32] {
        let mut s = [0u8; 32];
        random(&mut s);
        s
    }

    pub fn public(&self) -> [u8; 32] {
        let mut p = [0u8; 32];
        p.copy_from_slice(self.pair.public_key().as_ref());
        p
    }

    pub fn sign(&self, msg: &[u8]) -> Vec<u8> {
        self.pair.sign(msg).as_ref().to_vec()
    }
}

/// Whether `sig` is `public`'s signature of `msg`.
pub fn verify(public: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    signature::UnparsedPublicKey::new(&ED25519, public).verify(msg, sig).is_ok()
}

/// One side of an X25519 exchange.
pub struct Ephemeral {
    key: PrivateKey,
    public: [u8; 32],
}

impl Ephemeral {
    pub fn new() -> Self {
        let key = PrivateKey::generate(&X25519).expect("an X25519 key");
        let mut public = [0u8; 32];
        public.copy_from_slice(key.compute_public_key().expect("its public key").as_ref());
        Self { key, public }
    }

    pub fn public(&self) -> [u8; 32] {
        self.public
    }

    /// The shared secret with `peer`'s public key; `None` for a bad key.
    pub fn agree(&self, peer: &[u8]) -> Option<[u8; 32]> {
        agreement::agree(&self.key, UnparsedPublicKey::new(&X25519, peer), (), |s| {
            let mut out = [0u8; 32];
            out.copy_from_slice(s);
            Ok(out)
        })
        .ok()
    }
}

impl Default for Ephemeral {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonces_are_hap_shaped() {
        assert_eq!(&named_nonce("PS-Msg05"), b"\0\0\0\0PS-Msg05");
        assert_eq!(counter_nonce(1), [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn sealing_round_trips_and_a_bad_tag_fails() {
        let k = hkdf(b"shared", "Control-Salt", "Control-Write-Encryption-Key");
        assert_ne!(k, hkdf(b"shared", "Control-Salt", "Control-Read-Encryption-Key"));
        let sealed = seal(&k, counter_nonce(0), &[5, 0], b"hello");
        assert_eq!(sealed.len(), 5 + 16);
        assert_eq!(open(&k, counter_nonce(0), &[5, 0], &sealed).unwrap(), b"hello");
        assert!(open(&k, counter_nonce(1), &[5, 0], &sealed).is_none());
        assert!(open(&k, counter_nonce(0), &[6, 0], &sealed).is_none());
    }

    #[test]
    fn signatures_and_agreement() {
        let seed = LongTermKey::new_seed();
        let ltk = LongTermKey::from_seed(&seed);
        assert_eq!(LongTermKey::from_seed(&seed).public(), ltk.public());
        let sig = ltk.sign(b"msg");
        assert!(verify(&ltk.public(), b"msg", &sig));
        assert!(!verify(&ltk.public(), b"msh", &sig));
        let (a, b) = (Ephemeral::new(), Ephemeral::new());
        assert_eq!(a.agree(&b.public()), b.agree(&a.public()));
        assert!(a.agree(&[0u8; 3]).is_none());
    }
}
